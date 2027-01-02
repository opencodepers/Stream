//! Houdini geometry files: `.bgeo` (binary JSON, Houdini 13 and later) and a
//! gzip-compressed `.bgeo.sc` wrapper.
//!
//! The reader and writer work on Houdini's binary JSON layout (magic
//! `0x7f NSJb`, little-endian): a flat key/value tree whose strings and keys
//! use typed tokens. Polygon geometry is written as a `Polygon_run` with
//! `nvertices_rle` corner runs, so mixed triangles, quads and n-gons keep
//! their vertex lists. Point, vertex, primitive and detail attributes
//! (float, int, vector3, colour and string) and point/primitive groups are
//! carried in their native scopes.
//!
//! Stream's `.bgeo.sc` is the `.bgeo` tree inside a standard gzip stream
//! (RFC 1952). Houdini 13+ itself compresses `.bgeo.sc` with Blosc (`scf1`),
//! not gzip; plain `.bgeo` files written here open in Houdini 13+, and the
//! gzip wrapper follows this project's documented `.bgeo.sc` convention.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use glam::Vec3;

use crate::attributes::Attributes;
use crate::geometry::{Geometry, MAX_POINTS, Topology, TopologyPrim};

/// Version string written into the `fileversion` field, matching the
/// Houdini 16.5 layout the writer emits.
pub const FILE_VERSION: &str = "16.5.268";
/// Little-endian binary JSON magic.
pub const MAGIC: [u8; 5] = [0x7f, b'N', b'S', b'J', b'b'];
/// Limit for a decompressed `.bgeo.sc` payload.
const MAX_DECOMPRESSED_BYTES: usize = 512 * 1024 * 1024;
/// Limit for primitive and vertex counts read from the file.
const MAX_PRIMITIVES: usize = 4_000_000;
const MAX_VERTICES: usize = 16_000_000;

/// Header counts read from a `.bgeo` tree, without loading polygon data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub file_version: String,
    pub point_count: usize,
    pub vertex_count: usize,
    pub primitive_count: usize,
    /// True when the input bytes were a gzip stream.
    pub compressed: bool,
}

// ---- binary JSON value model ------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum BValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Array(Vec<BValue>),
    Object(Vec<(String, BValue)>),
}

fn flat(pairs: Vec<(&str, BValue)>) -> BValue {
    let mut out = Vec::with_capacity(pairs.len() * 2);
    for (key, value) in pairs {
        out.push(BValue::Str(key.to_string()));
        out.push(value);
    }
    BValue::Array(out)
}

fn fields(value: &BValue) -> Vec<(&str, &BValue)> {
    match value {
        BValue::Array(items) => items
            .chunks_exact(2)
            .filter_map(|pair| match (&pair[0], &pair[1]) {
                (BValue::Str(key), value) => Some((key.as_str(), value)),
                _ => None,
            })
            .collect(),
        BValue::Object(items) => items
            .iter()
            .map(|(key, value)| (key.as_str(), value))
            .collect(),
        _ => Vec::new(),
    }
}

fn field<'a>(list: &[(&'a str, &'a BValue)], key: &str) -> Option<&'a BValue> {
    list.iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| *value)
}

fn str_field<'a>(list: &[(&'a str, &'a BValue)], key: &str) -> &'a str {
    match field(list, key) {
        Some(BValue::Str(text)) => text.as_str(),
        _ => "",
    }
}

fn i64_value(value: &BValue) -> Option<i64> {
    match value {
        BValue::Int(number) => Some(*number),
        BValue::Float(number) if number.is_finite() => Some(number.round() as i64),
        BValue::Bool(flag) => Some(i64::from(*flag)),
        _ => None,
    }
}

fn i64_field(list: &[(&str, &BValue)], key: &str) -> Option<i64> {
    field(list, key).and_then(i64_value)
}

// ---- binary JSON writer -----------------------------------------------------

struct BinWriter {
    out: Vec<u8>,
    tokens: HashMap<String, u64>,
    next_token: u64,
}

impl BinWriter {
    fn new() -> Self {
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        Self {
            out,
            tokens: HashMap::new(),
            next_token: 0,
        }
    }

    fn length(&mut self, length: usize) {
        if length < 0xf1 {
            self.out.push(length as u8);
        } else if length <= 0xffff {
            self.out.push(0xf2);
            self.out.extend_from_slice(&(length as u16).to_le_bytes());
        } else {
            self.out.push(0xf4);
            self.out.extend_from_slice(&(length as u32).to_le_bytes());
        }
    }

    fn text(&mut self, text: &str) {
        self.length(text.len());
        self.out.extend_from_slice(text.as_bytes());
    }

    /// Define a token once and immediately reference it; later uses only
    /// write the reference. Keys and repeated value strings use tokens.
    fn token(&mut self, word: &str) {
        if let Some(id) = self.tokens.get(word).copied() {
            self.out.push(0x26);
            self.length(id as usize);
            return;
        }
        let id = self.next_token;
        self.next_token += 1;
        self.tokens.insert(word.to_string(), id);
        self.out.push(0x2b);
        self.length(id as usize);
        self.text(word);
        self.out.push(0x26);
        self.length(id as usize);
    }

    fn uniform_ints(&mut self, items: &[BValue]) {
        self.out.push(0x40);
        self.out.push(0x13);
        self.length(items.len());
        for item in items {
            let value = match item {
                BValue::Int(number) => *number as i32,
                BValue::Float(number) => *number as i32,
                _ => 0,
            };
            self.out.extend_from_slice(&value.to_le_bytes());
        }
    }

    fn uniform_floats(&mut self, items: &[BValue]) {
        self.out.push(0x40);
        self.out.push(0x19);
        self.length(items.len());
        for item in items {
            let value = match item {
                BValue::Int(number) => *number as f32,
                BValue::Float(number) => *number as f32,
                _ => 0.0,
            };
            self.out.extend_from_slice(&value.to_le_bytes());
        }
    }

    fn uniform_bools(&mut self, items: &[BValue]) {
        self.out.push(0x40);
        self.out.push(0x10);
        self.length(items.len());
        let mut index = 0;
        while index < items.len() {
            let mut word = 0u32;
            for bit in 0..32 {
                if index + bit >= items.len() {
                    break;
                }
                if matches!(items[index + bit], BValue::Bool(true)) {
                    word |= 1 << bit;
                }
            }
            self.out.extend_from_slice(&word.to_le_bytes());
            index += 32;
        }
    }

    fn value(&mut self, value: &BValue) {
        match value {
            BValue::Null => self.out.push(0x00),
            BValue::Bool(false) => self.out.push(0x30),
            BValue::Bool(true) => self.out.push(0x31),
            BValue::Int(number) => {
                self.out.push(0x13);
                let value =
                    i32::try_from(*number).unwrap_or(if *number < 0 { i32::MIN } else { i32::MAX });
                self.out.extend_from_slice(&value.to_le_bytes());
            }
            BValue::Float(number) => {
                self.out.push(0x19);
                self.out.extend_from_slice(&(*number as f32).to_le_bytes());
            }
            BValue::Str(text) => {
                self.out.push(0x27);
                self.text(text);
            }
            BValue::Array(items) => {
                let all_numbers = items.len() >= 3
                    && items
                        .iter()
                        .all(|item| matches!(item, BValue::Int(_) | BValue::Float(_)));
                if all_numbers {
                    if items.iter().all(|item| matches!(item, BValue::Int(_))) {
                        self.uniform_ints(items);
                    } else {
                        self.uniform_floats(items);
                    }
                } else if items.len() >= 3
                    && items.iter().all(|item| matches!(item, BValue::Bool(_)))
                {
                    self.uniform_bools(items);
                } else {
                    self.out.push(0x5b);
                    for (index, item) in items.iter().enumerate() {
                        if let BValue::Str(text) = item
                            && index % 2 == 0
                        {
                            self.token(text);
                        } else {
                            self.value(item);
                        }
                    }
                    self.out.push(0x5d);
                }
            }
            BValue::Object(items) => {
                self.out.push(0x7b);
                for (key, item) in items {
                    self.token(key);
                    self.value(item);
                }
                self.out.push(0x7d);
            }
        }
    }
}

fn encode_tree(root: &BValue) -> Vec<u8> {
    let mut writer = BinWriter::new();
    writer.value(root);
    writer.out
}

// ---- binary JSON reader -----------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum Typed {
    Int(i64),
    Float(f64),
}

enum Elem {
    Value(BValue),
    CloseArray,
    CloseMap,
    Separator,
}

struct BinReader<'a> {
    bytes: &'a [u8],
    pos: usize,
    little: bool,
    tokens: HashMap<u64, String>,
}

impl<'a> BinReader<'a> {
    fn new(bytes: &'a [u8], little: bool) -> Self {
        Self {
            bytes,
            pos: 5,
            little,
            tokens: HashMap::new(),
        }
    }

    fn byte(&mut self) -> Result<u8, String> {
        let byte = *self
            .bytes
            .get(self.pos)
            .ok_or_else(|| "the bgeo file ends too soon".to_string())?;
        self.pos += 1;
        Ok(byte)
    }

    fn slice(&mut self, length: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(length)
            .ok_or_else(|| "the bgeo file has an overflowing length".to_string())?;
        if end > self.bytes.len() {
            return Err("the bgeo file ends too soon".to_string());
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u16(&mut self) -> Result<u16, String> {
        let bytes = self.slice(2)?;
        let bytes: [u8; 2] = bytes.try_into().unwrap_or([0; 2]);
        Ok(if self.little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    }

    fn u32(&mut self) -> Result<u32, String> {
        let bytes = self.slice(4)?;
        let bytes: [u8; 4] = bytes.try_into().unwrap_or([0; 4]);
        Ok(if self.little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    }

    fn u64(&mut self) -> Result<u64, String> {
        let bytes = self.slice(8)?;
        let bytes: [u8; 8] = bytes.try_into().unwrap_or([0; 8]);
        Ok(if self.little {
            u64::from_le_bytes(bytes)
        } else {
            u64::from_be_bytes(bytes)
        })
    }

    fn length(&mut self) -> Result<usize, String> {
        let code = self.byte()?;
        let value = match code {
            0xf1 => return Err("the bgeo file uses an unknown length code 0xf1".to_string()),
            0xf2 => self.u16()? as u64,
            0xf4 => self.u32()? as u64,
            0xf8 => self.u64()?,
            other => other as u64,
        };
        usize::try_from(value)
            .map_err(|_| "the bgeo file has a length that is too large".to_string())
    }

    fn text(&mut self) -> Result<String, String> {
        let length = self.length()?;
        let bytes = self.slice(length)?;
        std::str::from_utf8(bytes)
            .map(str::to_string)
            .map_err(|_| "the bgeo file has a string that is not UTF-8".to_string())
    }

    fn typed(&mut self, code: u8) -> Result<Typed, String> {
        let value = match code {
            0x11 => Typed::Int(self.slice(1)?[0] as i8 as i64),
            0x21 => Typed::Int(self.slice(1)?[0] as i64),
            0x12 => {
                let bytes: [u8; 2] = self.slice(2)?.try_into().unwrap_or([0; 2]);
                Typed::Int(if self.little {
                    i16::from_le_bytes(bytes) as i64
                } else {
                    i16::from_be_bytes(bytes) as i64
                })
            }
            0x22 => Typed::Int(self.u16()? as i64),
            0x13 => Typed::Int(self.u32()? as i32 as i64),
            0x14 => {
                let bytes: [u8; 8] = self.slice(8)?.try_into().unwrap_or([0; 8]);
                Typed::Int(if self.little {
                    i64::from_le_bytes(bytes)
                } else {
                    i64::from_be_bytes(bytes)
                })
            }
            0x18 => Typed::Float(half_to_f64(self.u16()?)),
            0x19 => {
                let bytes: [u8; 4] = self.slice(4)?.try_into().unwrap_or([0; 4]);
                Typed::Float(if self.little {
                    f32::from_le_bytes(bytes) as f64
                } else {
                    f32::from_be_bytes(bytes) as f64
                })
            }
            0x1a => {
                let bytes: [u8; 8] = self.slice(8)?.try_into().unwrap_or([0; 8]);
                Typed::Float(if self.little {
                    f64::from_le_bytes(bytes)
                } else {
                    f64::from_be_bytes(bytes)
                })
            }
            other => {
                return Err(format!(
                    "the bgeo file has an unknown number type 0x{other:02x}"
                ));
            }
        };
        Ok(value)
    }

    fn uniform_array(&mut self) -> Result<BValue, String> {
        let element_type = self.byte()?;
        let count = self.length()?;
        let mut out = Vec::new();
        match element_type {
            0x27 => {
                if count > self.bytes.len().saturating_sub(self.pos) {
                    return Err("the bgeo string array ends too soon".to_string());
                }
                for _ in 0..count {
                    out.push(BValue::Str(self.text()?));
                }
            }
            0x10 => {
                if count > MAX_VERTICES.saturating_mul(4) {
                    return Err("the bgeo boolean array is too large".to_string());
                }
                let mut index = 0usize;
                while index < count {
                    let word = self.u32()?;
                    for bit in 0..32 {
                        if index >= count {
                            break;
                        }
                        out.push(BValue::Bool((word >> bit) & 1 != 0));
                        index += 1;
                    }
                }
            }
            _ => {
                let width = match element_type {
                    0x11 | 0x21 => 1,
                    0x12 | 0x22 | 0x18 => 2,
                    0x13 | 0x19 => 4,
                    0x14 | 0x1a => 8,
                    other => {
                        return Err(format!(
                            "the bgeo uniform array has an unknown element type 0x{other:02x}"
                        ));
                    }
                };
                let needed = count
                    .checked_mul(width)
                    .ok_or_else(|| "the bgeo uniform array is too large".to_string())?;
                if needed > self.bytes.len().saturating_sub(self.pos) {
                    return Err("the bgeo uniform array ends too soon".to_string());
                }
                for _ in 0..count {
                    out.push(match self.typed(element_type)? {
                        Typed::Int(number) => BValue::Int(number),
                        Typed::Float(number) => BValue::Float(number),
                    });
                }
            }
        }
        Ok(BValue::Array(out))
    }

    fn element(&mut self, depth: usize) -> Result<Elem, String> {
        if depth > 96 {
            return Err("the bgeo tree is nested too deeply".to_string());
        }
        loop {
            let code = self.byte()?;
            match code {
                0x2b => {
                    let id = self.length()? as u64;
                    let word = self.text()?;
                    let word = match word.as_str() {
                        "s_v" => "startvertex".to_string(),
                        "n_p" => "nprimitives".to_string(),
                        "n_v" => "nvertices".to_string(),
                        "r_v" => "nvertices_rle".to_string(),
                        "p_r" => "Polygon_run".to_string(),
                        _ => word,
                    };
                    self.tokens.insert(id, word);
                }
                0x2d => {
                    let id = self.length()? as u64;
                    self.tokens.remove(&id);
                }
                _ => return self.element_from(code, depth),
            }
        }
    }

    fn element_from(&mut self, code: u8, depth: usize) -> Result<Elem, String> {
        Ok(match code {
            0x00 => Elem::Value(BValue::Null),
            0x10 => Elem::Value(BValue::Bool(self.byte()? != 0)),
            0x30 => Elem::Value(BValue::Bool(false)),
            0x31 => Elem::Value(BValue::Bool(true)),
            0x11 | 0x12 | 0x13 | 0x14 | 0x18 | 0x19 | 0x1a | 0x21 | 0x22 => {
                Elem::Value(match self.typed(code)? {
                    Typed::Int(number) => BValue::Int(number),
                    Typed::Float(number) => BValue::Float(number),
                })
            }
            0x26 => {
                let id = self.length()? as u64;
                let text = self.tokens.get(&id).cloned().ok_or_else(|| {
                    format!("the bgeo file refers to token {id} before it is defined")
                })?;
                Elem::Value(BValue::Str(text))
            }
            0x27 => Elem::Value(BValue::Str(self.text()?)),
            0x40 => Elem::Value(self.uniform_array()?),
            0x5b => {
                let mut items = Vec::new();
                loop {
                    match self.element(depth + 1)? {
                        Elem::Value(value) => items.push(value),
                        Elem::CloseArray => break,
                        Elem::CloseMap => {
                            return Err("the bgeo file closes an array as a map".to_string());
                        }
                        Elem::Separator => {}
                    }
                }
                Elem::Value(BValue::Array(items))
            }
            0x5d => Elem::CloseArray,
            0x7b => {
                let mut items = Vec::new();
                loop {
                    match self.element(depth + 1)? {
                        Elem::CloseMap => break,
                        Elem::Separator => continue,
                        Elem::CloseArray => {
                            return Err("the bgeo file closes a map as an array".to_string());
                        }
                        Elem::Value(BValue::Str(key)) => {
                            let value = match self.element(depth + 1)? {
                                Elem::Value(value) => value,
                                Elem::Separator => continue,
                                Elem::CloseMap | Elem::CloseArray => {
                                    return Err(
                                        "the bgeo file closes a map before a value".to_string()
                                    );
                                }
                            };
                            items.push((key, value));
                        }
                        Elem::Value(_) => {
                            return Err("the bgeo file has a map key that is not text".to_string());
                        }
                    }
                }
                Elem::Value(BValue::Object(items))
            }
            0x7d => Elem::CloseMap,
            0x2c | 0x3a => Elem::Separator,
            other => {
                return Err(format!(
                    "the bgeo file has an unknown binary JSON token 0x{other:02x}"
                ));
            }
        })
    }

    fn top(mut self) -> Result<BValue, String> {
        match self.element(0)? {
            Elem::Value(value) => {
                if self.pos != self.bytes.len() {
                    return Err("the bgeo file has data after its geometry tree".to_string());
                }
                Ok(value)
            }
            Elem::CloseArray | Elem::CloseMap | Elem::Separator => {
                Err("the bgeo file has no top-level value".to_string())
            }
        }
    }
}

fn half_to_f64(half: u16) -> f64 {
    let sign = if half & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = ((half >> 10) & 0x1f) as i32;
    let fraction = (half & 0x3ff) as f64;
    if exponent == 0 {
        sign * fraction * 2f64.powi(-24)
    } else if exponent == 0x1f {
        if fraction != 0.0 {
            f64::NAN
        } else {
            sign * f64::INFINITY
        }
    } else {
        sign * (1.0 + fraction / 1024.0) * 2f64.powi(exponent - 15)
    }
}

// ---- gzip wrapper -----------------------------------------------------------

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Compress bytes as a gzip stream (header, raw DEFLATE, CRC32 and size).
pub fn gzip_compress(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    // ID1, ID2, CM=deflate, FLG=0, MTIME=0, XFL=0, OS=unknown (255)
    out.extend_from_slice(&[0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0xff]);
    out.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(bytes, 6));
    out.extend_from_slice(&crc32(bytes).to_le_bytes());
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out
}

/// Inflate a gzip stream written by `gzip_compress` or another gzip tool.
pub fn gzip_decompress(bytes: &[u8], limit: usize) -> Result<Vec<u8>, String> {
    if bytes.len() < 18 || bytes[0] != 0x1f || bytes[1] != 0x8b {
        return Err("not a gzip stream (missing 1f 8b header)".to_string());
    }
    if bytes[2] != 0x08 {
        return Err(format!(
            "gzip compression method {} is not DEFLATE",
            bytes[2]
        ));
    }
    let flags = bytes[3];
    let mut pos = 10usize;
    if flags & 0x01 != 0 {
        let extra = bytes
            .get(pos..pos + 2)
            .map(|value| u16::from_le_bytes(value.try_into().unwrap_or([0; 2])) as usize)
            .ok_or_else(|| "the gzip header is truncated".to_string())?;
        pos += 2 + extra;
    }
    for flag in [0x04u8, 0x08u8] {
        if flags & flag != 0 {
            while bytes
                .get(pos)
                .copied()
                .ok_or_else(|| "the gzip header is truncated".to_string())?
                != 0
            {
                pos += 1;
            }
            pos += 1;
        }
    }
    if flags & 0x02 != 0 {
        // FHCRC: two header CRC bytes after the optional name and comment.
        pos += 2;
    }
    if pos + 8 > bytes.len() {
        return Err("the gzip stream is truncated".to_string());
    }
    let trailer = &bytes[bytes.len() - 8..];
    let expected_crc = u32::from_le_bytes(trailer[0..4].try_into().unwrap_or([0; 4]));
    let expected_size = u32::from_le_bytes(trailer[4..8].try_into().unwrap_or([0; 4]));
    let result =
        miniz_oxide::inflate::decompress_to_vec_with_limit(&bytes[pos..bytes.len() - 8], limit)
            .map_err(|error| format!("could not decompress the gzip stream: {error:?}"))?;
    let actual_crc = crc32(&result);
    if actual_crc != expected_crc {
        return Err(format!(
            "gzip CRC32 mismatch (expected {expected_crc:08x}, got {actual_crc:08x})"
        ));
    }
    if result.len() as u32 != expected_size {
        return Err(format!(
            "gzip size mismatch (expected {expected_size}, got {})",
            result.len()
        ));
    }
    Ok(result)
}

// ---- public entry points ----------------------------------------------------

/// Return a pointer to the uncompressed binary JSON payload. `.bgeo.sc`
/// (`expect_gzip`) must carry the gzip magic; plain `.bgeo` may still be a
/// gzip stream, which is inflated transparently.
fn payload<'a>(bytes: &'a [u8], expect_gzip: bool) -> Result<(Cow<'a, [u8]>, bool), String> {
    if bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        let inflated = gzip_decompress(bytes, MAX_DECOMPRESSED_BYTES)?;
        Ok((Cow::Owned(inflated), true))
    } else if expect_gzip {
        Err("the .bgeo.sc file is not gzip-compressed (missing 1f 8b header)".to_string())
    } else {
        Ok((Cow::Borrowed(bytes), false))
    }
}

fn parse_root(data: &[u8]) -> Result<BValue, String> {
    if data.len() >= 5 && data[0] == 0x7f {
        let little = match &data[1..5] {
            b"NSJb" => true,
            b"bJSN" => false,
            _ => {
                return Err(
                    "the file starts with 0x7f but not the bgeo binary JSON magic (NSJb or bJSN)"
                        .to_string(),
                );
            }
        };
        return BinReader::new(data, little).top();
    }
    let head = &data[..data.len().min(12)];
    if head.starts_with(b"PGEOMETRY") || head.starts_with(b"Bgeo") {
        return Err(
            "classic Houdini PGEOMETRY/Bgeo files (Houdini 12 and older) are not supported · open the file in Houdini 13 or later and save it as .bgeo"
                .to_string(),
        );
    }
    Err("not a Houdini .bgeo file: missing the 0x7f NSJb binary JSON magic".to_string())
}

/// Read the header counts from a plain `.bgeo` or gzip `.bgeo.sc` payload.
pub fn header(bytes: &[u8]) -> Result<Header, String> {
    let (data, compressed) = payload(bytes, false)?;
    let root = parse_root(&data)?;
    ReadGeometry::header_from(&root, compressed)
}

/// Encode geometry as binary JSON; `compress` wraps the tree in gzip for
/// `.bgeo.sc`.
pub fn encode(geometry: &Geometry, compress: bool) -> Result<Vec<u8>, String> {
    let tree = geometry_tree(geometry)?;
    let mut bytes = encode_tree(&tree);
    if compress {
        bytes = gzip_compress(&bytes);
    }
    Ok(bytes)
}

/// Decode plain `.bgeo` or gzip `.bgeo.sc` bytes. Set `expect_gzip` for a
/// `.bgeo.sc` file so a missing gzip header is reported clearly.
pub fn decode(bytes: &[u8], expect_gzip: bool) -> Result<Geometry, String> {
    let (data, _) = payload(bytes, expect_gzip)?;
    let root = parse_root(&data)?;
    ReadGeometry::from_tree(&root)
}

/// True when the path ends in `.bgeo.sc` (case-insensitive).
pub fn path_is_compressed(path: &Path) -> bool {
    path.to_string_lossy()
        .to_ascii_lowercase()
        .ends_with(".bgeo.sc")
}

/// Write geometry to a `.bgeo` (plain) or `.bgeo.sc` (gzip) path. The
/// extension chooses the container.
pub fn write_path(path: &Path, geometry: &Geometry) -> Result<usize, String> {
    let bytes = encode(geometry, path_is_compressed(path))?;
    std::fs::write(path, &bytes)
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    Ok(bytes.len())
}

// ---- geometry -> binary JSON tree -------------------------------------------

fn is_point_builtin(name: &str) -> bool {
    matches!(name, "P" | "N" | "Cd" | "pscale")
}

fn tuple_f32(values: &[f32]) -> BValue {
    BValue::Array(
        values
            .iter()
            .map(|value| BValue::Float(*value as f64))
            .collect(),
    )
}

fn tuple_i32(values: &[i32]) -> BValue {
    BValue::Array(
        values
            .iter()
            .map(|value| BValue::Int(*value as i64))
            .collect(),
    )
}

fn tuple_vec3(value: Vec3) -> BValue {
    BValue::Array(vec![
        BValue::Float(value.x as f64),
        BValue::Float(value.y as f64),
        BValue::Float(value.z as f64),
    ])
}

fn numeric_attr(name: &str, storage: &str, size: usize, tuples: Vec<BValue>) -> BValue {
    let mut meta_pairs = vec![
        ("scope", BValue::Str("public".to_string())),
        ("type", BValue::Str("numeric".to_string())),
        ("name", BValue::Str(name.to_string())),
    ];
    let options = if name == "Cd" {
        BValue::Object(vec![(
            "type".to_string(),
            BValue::Object(vec![
                ("type".to_string(), BValue::Str("string".to_string())),
                ("value".to_string(), BValue::Str("color".to_string())),
            ]),
        )])
    } else {
        BValue::Object(Vec::new())
    };
    meta_pairs.push(("options", options));
    let meta = flat(meta_pairs);
    let values = flat(vec![
        ("size", BValue::Int(size as i64)),
        ("storage", BValue::Str(storage.to_string())),
        ("tuples", BValue::Array(tuples)),
    ]);
    let body = flat(vec![
        ("size", BValue::Int(size as i64)),
        ("storage", BValue::Str(storage.to_string())),
        ("values", values),
    ]);
    BValue::Array(vec![meta, body])
}

fn float_attr(name: &str, values: &[f32]) -> BValue {
    let tuples = values.iter().map(|value| tuple_f32(&[*value])).collect();
    numeric_attr(name, "fpreal32", 1, tuples)
}

fn int_attr(name: &str, values: &[i32]) -> BValue {
    let tuples = values.iter().map(|value| tuple_i32(&[*value])).collect();
    numeric_attr(name, "int32", 1, tuples)
}

fn vector_attr(name: &str, values: &[Vec3]) -> BValue {
    let tuples = values.iter().map(|value| tuple_vec3(*value)).collect();
    numeric_attr(name, "fpreal32", 3, tuples)
}

fn string_attr(name: &str, values: &[String]) -> BValue {
    let mut table: Vec<String> = Vec::new();
    let mut lookup: HashMap<String, usize> = HashMap::new();
    let mut indices = Vec::with_capacity(values.len());
    for value in values {
        let index = match lookup.get(value).copied() {
            Some(index) => index,
            None => {
                let index = table.len();
                table.push(value.clone());
                lookup.insert(value.clone(), index);
                index
            }
        };
        indices.push(index as i64);
    }
    let meta = flat(vec![
        ("scope", BValue::Str("public".to_string())),
        ("type", BValue::Str("string".to_string())),
        ("name", BValue::Str(name.to_string())),
        ("options", BValue::Object(Vec::new())),
    ]);
    let index_data = flat(vec![
        ("size", BValue::Int(1)),
        ("storage", BValue::Str("int32".to_string())),
        (
            "arrays",
            BValue::Array(indices.into_iter().map(BValue::Int).collect()),
        ),
    ]);
    let body = flat(vec![
        ("size", BValue::Int(1)),
        ("storage", BValue::Str("int32".to_string())),
        (
            "strings",
            BValue::Array(table.into_iter().map(BValue::Str).collect()),
        ),
        ("indices", index_data),
    ]);
    BValue::Array(vec![meta, body])
}

fn all_attribute_names(attrs: &Attributes) -> Vec<String> {
    let mut names: Vec<String> = attrs.floats.keys().cloned().collect();
    names.extend(attrs.ints.keys().cloned());
    names.extend(attrs.vectors.keys().cloned());
    names.extend(attrs.strings.keys().cloned());
    names
}

fn logical_vertex_corner(geometry: &Geometry, vertex: usize) -> usize {
    if geometry.active_topology().is_some() {
        geometry.logical_vertex_corner(vertex).unwrap_or(0)
    } else {
        vertex
    }
}

fn prim_column_row(
    geometry: &Geometry,
    prim: usize,
    column_len: usize,
    prim_count: usize,
) -> usize {
    if column_len == prim_count {
        return prim;
    }
    if let Some(topology) = geometry.active_topology() {
        let total_triangles: usize = topology
            .prims
            .iter()
            .map(TopologyPrim::triangle_count)
            .sum();
        let mut triangle_start = 0usize;
        let mut placeholders = 0usize;
        for (index, record) in topology.prims.iter().enumerate() {
            let count = record.triangle_count();
            if index == prim {
                let row = if count > 0 {
                    triangle_start
                } else {
                    total_triangles + placeholders
                };
                if row < column_len {
                    return row;
                }
                break;
            }
            triangle_start += count;
            if count == 0 {
                placeholders += 1;
            }
        }
    }
    if prim < column_len { prim } else { 0 }
}

/// The point rings written to the file: one per logical polygon, or one
/// triangle per render triangle when the geometry has no topology sidecar.
fn export_polygons(geometry: &Geometry) -> Result<Vec<Vec<u32>>, String> {
    let mut polygons = Vec::new();
    if let Some(topology) = geometry.active_topology() {
        for record in &topology.prims {
            if record.kind != "polygon" {
                return Err(format!(
                    "only polygon geometry can be written to .bgeo (found a {} primitive)",
                    record.kind
                ));
            }
            if record.points.len() < 3 {
                return Err("a polygon has fewer than 3 corners".to_string());
            }
            polygons.push(record.points.clone());
        }
    } else {
        for triangle in geometry.indices.chunks_exact(3) {
            polygons.push(triangle.to_vec());
        }
    }
    if polygons.is_empty() {
        return Err("the geometry has no polygons to write".to_string());
    }
    for (index, polygon) in polygons.iter().enumerate() {
        for &point in polygon {
            if point as usize >= geometry.point_count() {
                return Err(format!(
                    "polygon {index} refers to point {point}, but the geometry has {} points",
                    geometry.point_count()
                ));
            }
        }
    }
    Ok(polygons)
}

fn rle_corner_counts(polygons: &[Vec<u32>]) -> Vec<i64> {
    let mut runs = Vec::new();
    let mut index = 0;
    while index < polygons.len() {
        let corners = polygons[index].len() as i64;
        let mut repeat = 1i64;
        while index + (repeat as usize) < polygons.len()
            && polygons[index + (repeat as usize)].len() as i64 == corners
        {
            repeat += 1;
        }
        runs.push(corners);
        runs.push(repeat);
        index += repeat as usize;
    }
    runs
}

fn encode_groups(groups: &BTreeMap<String, Vec<u32>>, count: usize) -> BValue {
    let mut list = Vec::new();
    for (name, members) in groups {
        let mut flags = vec![0i64; count];
        for &member in members {
            if (member as usize) < count {
                flags[member as usize] = 1;
            }
        }
        let meta = flat(vec![("name", BValue::Str(name.clone()))]);
        let selection = flat(vec![(
            "selection",
            flat(vec![(
                "unordered",
                flat(vec![(
                    "i8",
                    BValue::Array(flags.into_iter().map(BValue::Int).collect()),
                )]),
            )]),
        )]);
        list.push(BValue::Array(vec![meta, selection]));
    }
    BValue::Array(list)
}

fn geometry_tree(geometry: &Geometry) -> Result<BValue, String> {
    let polygons = export_polygons(geometry)?;
    let point_count = geometry.point_count();
    let primitive_count = polygons.len();
    let vertex_count: usize = polygons.iter().map(Vec::len).sum();
    if vertex_count > MAX_VERTICES {
        return Err(format!(
            "the geometry has {vertex_count} polygon corners · the .bgeo limit is {MAX_VERTICES}"
        ));
    }

    // ---- point attributes ----
    let mut point_entries = Vec::new();
    point_entries.push(numeric_attr(
        "P",
        "fpreal32",
        3,
        geometry
            .positions
            .iter()
            .map(|value| tuple_vec3(*value))
            .collect(),
    ));
    if geometry.normals.len() == point_count
        && geometry.normals.iter().any(|normal| *normal != Vec3::ZERO)
    {
        point_entries.push(numeric_attr(
            "N",
            "fpreal32",
            3,
            geometry
                .normals
                .iter()
                .map(|value| tuple_vec3(*value))
                .collect(),
        ));
    }
    if geometry.colors.len() == point_count
        && geometry.colors.iter().any(|color| *color != Vec3::ONE)
    {
        point_entries.push(vector_attr("Cd", &geometry.colors));
    }
    if geometry.pscale.len() == point_count
        && geometry
            .pscale
            .iter()
            .any(|scale| (*scale - 1.0).abs() > 1e-6)
    {
        point_entries.push(float_attr("pscale", &geometry.pscale));
    }
    let point_names = all_attribute_names(&geometry.attributes);
    for name in point_names {
        if is_point_builtin(&name) {
            continue;
        }
        if let Some(values) = geometry.attributes.floats.get(&name) {
            let column: Vec<f32> = (0..point_count)
                .map(|index| values.get(index).copied().unwrap_or(0.0))
                .collect();
            point_entries.push(float_attr(&name, &column));
        }
        if let Some(values) = geometry.attributes.ints.get(&name) {
            let column: Vec<i32> = (0..point_count)
                .map(|index| values.get(index).copied().unwrap_or(0))
                .collect();
            point_entries.push(int_attr(&name, &column));
        }
        if let Some(values) = geometry.attributes.vectors.get(&name) {
            let column: Vec<Vec3> = (0..point_count)
                .map(|index| values.get(index).copied().unwrap_or(Vec3::ZERO))
                .collect();
            point_entries.push(vector_attr(&name, &column));
        }
        if let Some(values) = geometry.attributes.strings.get(&name) {
            let column: Vec<String> = (0..point_count)
                .map(|index| values.get(index).cloned().unwrap_or_default())
                .collect();
            point_entries.push(string_attr(&name, &column));
        }
    }

    // ---- vertex attributes (logical polygon corners) ----
    let logical_vertices = if geometry.active_topology().is_some() {
        geometry.logical_vertex_count()
    } else {
        geometry.indices.len()
    };
    let mut vertex_entries = Vec::new();
    let vertex_names = all_attribute_names(&geometry.vertex_attributes);
    for name in vertex_names {
        if let Some(values) = geometry.vertex_attributes.floats.get(&name) {
            let column: Vec<f32> = (0..logical_vertices)
                .map(|vertex| {
                    let corner = logical_vertex_corner(geometry, vertex);
                    values.get(corner).copied().unwrap_or(0.0)
                })
                .collect();
            vertex_entries.push(float_attr(&name, &column));
        }
        if let Some(values) = geometry.vertex_attributes.ints.get(&name) {
            let column: Vec<i32> = (0..logical_vertices)
                .map(|vertex| {
                    let corner = logical_vertex_corner(geometry, vertex);
                    values.get(corner).copied().unwrap_or(0)
                })
                .collect();
            vertex_entries.push(int_attr(&name, &column));
        }
        if let Some(values) = geometry.vertex_attributes.vectors.get(&name) {
            let column: Vec<Vec3> = (0..logical_vertices)
                .map(|vertex| {
                    let corner = logical_vertex_corner(geometry, vertex);
                    values.get(corner).copied().unwrap_or(Vec3::ZERO)
                })
                .collect();
            vertex_entries.push(vector_attr(&name, &column));
        }
        if let Some(values) = geometry.vertex_attributes.strings.get(&name) {
            let column: Vec<String> = (0..logical_vertices)
                .map(|vertex| {
                    let corner = logical_vertex_corner(geometry, vertex);
                    values.get(corner).cloned().unwrap_or_default()
                })
                .collect();
            vertex_entries.push(string_attr(&name, &column));
        }
    }

    // ---- primitive attributes (one per logical polygon) ----
    let mut prim_entries = Vec::new();
    let prim_names = all_attribute_names(&geometry.prim_attributes);
    for name in prim_names {
        if let Some(values) = geometry.prim_attributes.floats.get(&name) {
            let column: Vec<f32> = (0..primitive_count)
                .map(|prim| {
                    let row = prim_column_row(geometry, prim, values.len(), primitive_count);
                    values.get(row).copied().unwrap_or(0.0)
                })
                .collect();
            prim_entries.push(float_attr(&name, &column));
        }
        if let Some(values) = geometry.prim_attributes.ints.get(&name) {
            let column: Vec<i32> = (0..primitive_count)
                .map(|prim| {
                    let row = prim_column_row(geometry, prim, values.len(), primitive_count);
                    values.get(row).copied().unwrap_or(0)
                })
                .collect();
            prim_entries.push(int_attr(&name, &column));
        }
        if let Some(values) = geometry.prim_attributes.vectors.get(&name) {
            let column: Vec<Vec3> = (0..primitive_count)
                .map(|prim| {
                    let row = prim_column_row(geometry, prim, values.len(), primitive_count);
                    values.get(row).copied().unwrap_or(Vec3::ZERO)
                })
                .collect();
            prim_entries.push(vector_attr(&name, &column));
        }
        if let Some(values) = geometry.prim_attributes.strings.get(&name) {
            let column: Vec<String> = (0..primitive_count)
                .map(|prim| {
                    let row = prim_column_row(geometry, prim, values.len(), primitive_count);
                    values.get(row).cloned().unwrap_or_default()
                })
                .collect();
            prim_entries.push(string_attr(&name, &column));
        }
    }

    // ---- detail attributes (one row) ----
    let mut detail_entries = Vec::new();
    let detail_names = all_attribute_names(&geometry.detail_attributes);
    for name in detail_names {
        if let Some(values) = geometry.detail_attributes.floats.get(&name) {
            let value = values.first().copied().unwrap_or(0.0);
            detail_entries.push(float_attr(&name, &[value]));
        }
        if let Some(values) = geometry.detail_attributes.ints.get(&name) {
            let value = values.first().copied().unwrap_or(0);
            detail_entries.push(int_attr(&name, &[value]));
        }
        if let Some(values) = geometry.detail_attributes.vectors.get(&name) {
            let value = values.first().copied().unwrap_or(Vec3::ZERO);
            detail_entries.push(vector_attr(&name, &[value]));
        }
        if let Some(values) = geometry.detail_attributes.strings.get(&name) {
            let value = values.first().cloned().unwrap_or_default();
            detail_entries.push(string_attr(&name, &[value]));
        }
    }

    let mut attribute_list = vec![
        BValue::Str("pointattributes".to_string()),
        BValue::Array(point_entries),
    ];
    if !vertex_entries.is_empty() {
        attribute_list.push(BValue::Str("vertexattributes".to_string()));
        attribute_list.push(BValue::Array(vertex_entries));
    }
    if !prim_entries.is_empty() {
        attribute_list.push(BValue::Str("primitiveattributes".to_string()));
        attribute_list.push(BValue::Array(prim_entries));
    }
    if !detail_entries.is_empty() {
        attribute_list.push(BValue::Str("detailattributes".to_string()));
        attribute_list.push(BValue::Array(detail_entries));
    }

    // ---- topology and polygons ----
    let point_refs: Vec<BValue> = polygons
        .iter()
        .flat_map(|polygon| polygon.iter().map(|point| BValue::Int(*point as i64)))
        .collect();
    let topology = flat(vec![(
        "pointref",
        flat(vec![("indices", BValue::Array(point_refs))]),
    )]);
    let run_body = flat(vec![
        ("startvertex", BValue::Int(0)),
        ("nprimitives", BValue::Int(primitive_count as i64)),
        (
            "nvertices_rle",
            BValue::Array(
                rle_corner_counts(&polygons)
                    .into_iter()
                    .map(BValue::Int)
                    .collect(),
            ),
        ),
    ]);
    let primitives = BValue::Array(vec![BValue::Array(vec![
        flat(vec![("type", BValue::Str("Polygon_run".to_string()))]),
        run_body,
    ])]);

    let mut root_pairs = vec![
        ("fileversion", BValue::Str(FILE_VERSION.to_string())),
        ("hasindex", BValue::Bool(false)),
        ("pointcount", BValue::Int(point_count as i64)),
        ("vertexcount", BValue::Int(vertex_count as i64)),
        ("primitivecount", BValue::Int(primitive_count as i64)),
        ("topology", topology),
        ("attributes", BValue::Array(attribute_list)),
        ("primitives", primitives),
    ];
    if !geometry.groups.points.is_empty() {
        root_pairs.push((
            "pointgroups",
            encode_groups(&geometry.groups.points, point_count),
        ));
    }
    if !geometry.prim_groups.is_empty() {
        root_pairs.push((
            "primitivegroups",
            encode_groups(&geometry.prim_groups, primitive_count),
        ));
    }
    // Vertex groups: Stream keys them by render corner, bgeo stores them by
    // linear vertex index over the polygon rings.
    if !geometry.vertex_groups.corners.is_empty() {
        let mapping = render_to_logical_vertex(geometry);
        let mut logical_groups: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for (name, corners) in &geometry.vertex_groups.corners {
            let mut members: Vec<u32> = corners
                .iter()
                .filter_map(|corner| mapping.get(*corner as usize).copied())
                .filter(|logical| *logical < vertex_count)
                .map(|logical| logical as u32)
                .collect();
            members.sort_unstable();
            members.dedup();
            logical_groups.insert(name.clone(), members);
        }
        root_pairs.push((
            "vertexgroups",
            encode_groups(&logical_groups, vertex_count),
        ));
    }
    Ok(flat(root_pairs))
}

// ---- binary JSON tree -> geometry -------------------------------------------

struct ReadGeometry;

#[derive(Clone, Debug)]
enum Column {
    F32(Vec<f32>),
    I32(Vec<i32>),
    Str(Vec<String>),
}

#[derive(Clone, Debug)]
struct ReadAttr {
    name: String,
    size: usize,
    column: Column,
}

fn flatten_numbers(value: &BValue, out: &mut Vec<f64>, all_int: &mut bool) -> Result<(), String> {
    match value {
        BValue::Int(number) => out.push(*number as f64),
        BValue::Float(number) => {
            out.push(*number);
            if !number.is_finite() || number.fract() != 0.0 {
                *all_int = false;
            }
        }
        BValue::Bool(flag) => out.push(if *flag { 1.0 } else { 0.0 }),
        BValue::Null => {}
        BValue::Array(items) => {
            for item in items {
                flatten_numbers(item, out, all_int)?;
            }
        }
        BValue::Str(_) | BValue::Object(_) => {
            return Err("a bgeo attribute value is not a list of numbers".to_string());
        }
    }
    Ok(())
}

fn int_list(value: &BValue, what: &str) -> Result<Vec<i64>, String> {
    let mut numbers = Vec::new();
    let mut all_int = true;
    flatten_numbers(value, &mut numbers, &mut all_int)
        .map_err(|_| format!("{what} is not a list of integers"))?;
    if !all_int || numbers.iter().any(|number| !number.is_finite()) {
        return Err(format!("{what} is not a list of integers"));
    }
    Ok(numbers
        .into_iter()
        .map(|number| number.round() as i64)
        .collect())
}

fn storage_is_int(storage: &str) -> bool {
    storage.starts_with("int") || storage.starts_with("uint")
}

fn numeric_values(
    numeric: Option<&BValue>,
    body: &[(&str, &BValue)],
    count: usize,
    name: &str,
) -> Result<(usize, bool, Vec<f64>), String> {
    let inner_fields = numeric.map(fields).unwrap_or_default();
    let lookup =
        |key: &str| -> Option<&BValue> { field(&inner_fields, key).or_else(|| field(body, key)) };
    let size = i64_field(&inner_fields, "size")
        .or_else(|| i64_field(body, "size"))
        .unwrap_or(1);
    if !(1..=64).contains(&size) {
        return Err(format!(
            "attribute \"{name}\" has an unsupported size {size}"
        ));
    }
    let size = size as usize;
    let storage = match lookup("storage") {
        Some(BValue::Str(text)) => text.as_str(),
        _ => "",
    };
    let storage_hint = if storage.is_empty() {
        None
    } else {
        Some(storage_is_int(storage))
    };

    if let Some(raw) = lookup("rawpagedata") {
        let mut raw_numbers = Vec::new();
        let mut all_int = true;
        flatten_numbers(raw, &mut raw_numbers, &mut all_int)?;
        let page_size = i64_field(&inner_fields, "pagesize")
            .or_else(|| i64_field(body, "pagesize"))
            .unwrap_or(count.max(1) as i64)
            .max(1) as usize;
        let packing: Vec<usize> = match lookup("packing") {
            Some(value) => {
                let numbers = int_list(value, &format!("the packing of \"{name}\""))?;
                if numbers.iter().any(|number| *number < 0) {
                    return Err(format!("attribute \"{name}\" has a negative packing width"));
                }
                numbers.into_iter().map(|number| number as usize).collect()
            }
            None => vec![size],
        };
        if packing.iter().sum::<usize>() != size {
            return Err(format!(
                "attribute \"{name}\" packs {} components into {size}",
                packing.iter().sum::<usize>()
            ));
        }
        let pages = if count == 0 {
            0
        } else {
            count.div_ceil(page_size)
        };
        let mut constant_flags = vec![false; packing.len() * pages];
        if let Some(flags_value) = lookup("constantpageflags")
            && let BValue::Array(lists) = flags_value
        {
            if lists
                .first()
                .is_some_and(|first| matches!(first, BValue::Array(_)))
            {
                for (pack, list) in lists.iter().enumerate() {
                    if let BValue::Array(entries) = list {
                        for (page, entry) in entries.iter().enumerate() {
                            if pack < packing.len()
                                && page < pages
                                && i64_value(entry).is_some_and(|value| value != 0)
                            {
                                constant_flags[pack * pages + page] = true;
                            }
                        }
                    }
                }
            } else {
                for (index, entry) in lists.iter().enumerate() {
                    if index < constant_flags.len()
                        && i64_value(entry).is_some_and(|value| value != 0)
                    {
                        constant_flags[index] = true;
                    }
                }
            }
        }
        let mut data = vec![0.0f64; count.saturating_mul(size)];
        let mut cursor = 0usize;
        for page in 0..pages {
            let base = page * page_size;
            let elements = page_size.min(count - base);
            let mut component = 0usize;
            for (pack, width) in packing.iter().copied().enumerate() {
                let constant = constant_flags[pack * pages + page];
                if constant {
                    for c in 0..width {
                        let value = *raw_numbers.get(cursor).ok_or_else(|| {
                            format!("the pages of attribute \"{name}\" end too soon")
                        })?;
                        cursor += 1;
                        for element in 0..elements {
                            data[(base + element) * size + component + c] = value;
                        }
                    }
                } else {
                    for element in 0..elements {
                        for c in 0..width {
                            let value = *raw_numbers.get(cursor).ok_or_else(|| {
                                format!("the pages of attribute \"{name}\" end too soon")
                            })?;
                            cursor += 1;
                            data[(base + element) * size + component + c] = value;
                        }
                    }
                }
                component += width;
            }
        }
        if cursor != raw_numbers.len() {
            return Err(format!(
                "the pages of attribute \"{name}\" hold {} numbers, {cursor} were used",
                raw_numbers.len()
            ));
        }
        let is_int = storage_hint.unwrap_or(all_int);
        return Ok((size, is_int, data));
    }

    let source = field(&inner_fields, "tuples")
        .or_else(|| field(&inner_fields, "arrays"))
        .or_else(|| lookup("tuples"))
        .or_else(|| lookup("arrays"));
    let mut data = Vec::new();
    let mut all_int = true;
    if let Some(value) = source {
        flatten_numbers(value, &mut data, &mut all_int)?;
    }
    let is_int = storage_hint.unwrap_or(all_int);
    if data.len() != count.saturating_mul(size) {
        return Err(format!(
            "attribute \"{name}\" holds {} numbers, not {count} x {size}",
            data.len()
        ));
    }
    Ok((size, is_int, data))
}

fn parse_attr_entry(entry: &BValue, count: usize, scope: &str) -> Result<Option<ReadAttr>, String> {
    let parts = match entry {
        BValue::Array(parts) if parts.len() >= 2 => parts,
        _ => return Err(format!("the {scope} attribute list is damaged")),
    };
    let meta = fields(&parts[0]);
    let body = fields(&parts[1]);
    let name = str_field(&meta, "name").to_string();
    if name.is_empty() {
        return Ok(None);
    }
    let kind = str_field(&meta, "type");
    match kind {
        "numeric" => {
            let numeric = field(&body, "values").or_else(|| field(&body, "indices"));
            let (size, is_int, data) = numeric_values(numeric, &body, count, &name)?;
            let column = if is_int {
                Column::I32(
                    data.into_iter()
                        .map(|value| {
                            if value.is_finite() {
                                value.round() as i32
                            } else {
                                0
                            }
                        })
                        .collect(),
                )
            } else {
                Column::F32(data.into_iter().map(|value| value as f32).collect())
            };
            Ok(Some(ReadAttr { name, size, column }))
        }
        "string" => {
            let table: Vec<String> = match field(&body, "strings") {
                Some(BValue::Array(items)) => items
                    .iter()
                    .map(|item| match item {
                        BValue::Str(text) => text.clone(),
                        _ => String::new(),
                    })
                    .collect(),
                _ => Vec::new(),
            };
            let index_fields = field(&body, "indices");
            let (_, is_int, indices) = numeric_values(index_fields, &body, count, &name)?;
            let mut values = Vec::with_capacity(count);
            for index in 0..count {
                let raw = indices.get(index).copied().unwrap_or(-1.0);
                let slot = if is_int {
                    raw.round() as isize
                } else {
                    raw as isize
                };
                let text = if slot >= 0 {
                    table.get(slot as usize).cloned().unwrap_or_default()
                } else {
                    String::new()
                };
                values.push(text);
            }
            Ok(Some(ReadAttr {
                name,
                size: 1,
                column: Column::Str(values),
            }))
        }
        // Array and dictionary attributes are outside the numeric scope this
        // importer carries; skip them instead of failing the whole file.
        _ => Ok(None),
    }
}

#[derive(Default)]
struct ScopeAttributes {
    point: Vec<ReadAttr>,
    vertex: Vec<ReadAttr>,
    prim: Vec<ReadAttr>,
    detail: Vec<ReadAttr>,
}

fn parse_attributes(
    top: &[(&str, &BValue)],
    point_count: usize,
    vertex_count: usize,
    primitive_count: usize,
) -> Result<ScopeAttributes, String> {
    let mut out = ScopeAttributes::default();
    let Some(attributes) = field(top, "attributes") else {
        return Ok(out);
    };
    let list = fields(attributes);
    let scopes: [(&str, usize, fn(&mut ScopeAttributes) -> &mut Vec<ReadAttr>); 4] = [
        ("pointattributes", point_count, |out| &mut out.point),
        ("vertexattributes", vertex_count, |out| &mut out.vertex),
        ("primitiveattributes", primitive_count, |out| &mut out.prim),
        ("detailattributes", 1, |out| &mut out.detail),
    ];
    for (key, count, select) in scopes {
        let Some(BValue::Array(entries)) = field(&list, key) else {
            continue;
        };
        let target = select(&mut out);
        for entry in entries {
            if let Some(attr) = parse_attr_entry(entry, count, key)? {
                target.push(attr);
            }
        }
    }
    Ok(out)
}

fn parse_groups(
    top: &[(&str, &BValue)],
    key: &str,
    count: usize,
) -> Result<BTreeMap<String, Vec<u32>>, String> {
    let mut out = BTreeMap::new();
    let Some(BValue::Array(list)) = field(top, key) else {
        return Ok(out);
    };
    for entry in list {
        let parts = match entry {
            BValue::Array(parts) if parts.len() >= 2 => parts,
            _ => continue,
        };
        let meta = fields(&parts[0]);
        let name = str_field(&meta, "name").trim().to_string();
        if name.is_empty() {
            continue;
        }
        let body = fields(&parts[1]);
        let Some(selection) = field(&body, "selection") else {
            continue;
        };
        let selection = fields(selection);
        let mut members: Vec<u32> = Vec::new();
        if let Some(ordered) = field(&selection, "ordered") {
            for index in int_list(ordered, &format!("the ordered group \"{name}\""))? {
                if index >= 0 && (index as usize) < count {
                    members.push(index as u32);
                }
            }
        } else if let Some(unordered) = field(&selection, "unordered") {
            let unordered = fields(unordered);
            if let Some(flags_value) = field(&unordered, "i8") {
                let flags = int_list(flags_value, &format!("the group \"{name}\""))?;
                for (index, flag) in flags.into_iter().enumerate() {
                    if flag != 0 && index < count {
                        members.push(index as u32);
                    }
                }
            } else if let Some(rle_value) = field(&unordered, "boolRLE") {
                let runs = match rle_value {
                    BValue::Array(items) => items.clone(),
                    _ => Vec::new(),
                };
                let mut at = 0usize;
                let mut index = 0;
                while index + 1 < runs.len() {
                    let length = i64_value(&runs[index]).unwrap_or(0).max(0) as usize;
                    let on = match &runs[index + 1] {
                        BValue::Bool(flag) => *flag,
                        other => i64_value(other).is_some_and(|value| value != 0),
                    };
                    if on {
                        let end = at.saturating_add(length).min(count);
                        for member in at..end {
                            members.push(member as u32);
                        }
                    }
                    at = at.saturating_add(length);
                    index += 2;
                }
            }
        }
        members.sort_unstable();
        members.dedup();
        members.retain(|member| (*member as usize) < count);
        out.insert(name, members);
    }
    Ok(out)
}

fn install_direct(target: &mut Attributes, attr: &ReadAttr, count: usize) -> Result<(), String> {
    let name = &attr.name;
    match &attr.column {
        Column::F32(data) => {
            if attr.size == 1 {
                if data.len() != count {
                    return Err(format!(
                        "attribute \"{name}\" has {} values, expected {count}",
                        data.len()
                    ));
                }
                target.floats.insert(name.clone(), data.clone());
            } else if attr.size == 3 {
                if data.len() != count.saturating_mul(3) {
                    return Err(format!(
                        "attribute \"{name}\" has {} values, expected {}",
                        data.len(),
                        count * 3
                    ));
                }
                let mut vectors = Vec::with_capacity(count);
                for chunk in data.chunks_exact(3) {
                    vectors.push(Vec3::new(chunk[0], chunk[1], chunk[2]));
                }
                target.vectors.insert(name.clone(), vectors);
            }
        }
        Column::I32(data) => {
            if attr.size == 1 {
                if data.len() != count {
                    return Err(format!(
                        "attribute \"{name}\" has {} values, expected {count}",
                        data.len()
                    ));
                }
                target.ints.insert(name.clone(), data.clone());
            }
        }
        Column::Str(data) => {
            if data.len() != count {
                return Err(format!(
                    "attribute \"{name}\" has {} strings, expected {count}",
                    data.len()
                ));
            }
            target.strings.insert(name.clone(), data.clone());
        }
    }
    Ok(())
}

fn render_to_logical_vertex(geometry: &Geometry) -> Vec<usize> {
    let mut mapping = vec![0usize; geometry.indices.len()];
    let Some(topology) = geometry.active_topology() else {
        for (slot, value) in mapping.iter_mut().enumerate() {
            *value = slot;
        }
        return mapping;
    };
    let mut logical_base = 0usize;
    let mut triangle_base = 0usize;
    for record in &topology.prims {
        let triangles = record.render_triangles();
        for (offset, triangle) in triangles.iter().enumerate() {
            for slot in 0..3 {
                let point = triangle[slot];
                let local = record
                    .points
                    .iter()
                    .position(|candidate| *candidate == point)
                    .unwrap_or(0);
                let corner = (triangle_base + offset) * 3 + slot;
                if corner < mapping.len() {
                    mapping[corner] = logical_base + local;
                }
            }
        }
        logical_base += record.points.len();
        triangle_base += triangles.len();
    }
    mapping
}

fn install_vertex_attr(
    target: &mut Attributes,
    attr: &ReadAttr,
    vertex_count: usize,
    mapping: &[usize],
) -> Result<(), String> {
    let name = &attr.name;
    match &attr.column {
        Column::F32(data) => {
            if attr.size == 1 {
                if data.len() != vertex_count {
                    return Err(format!(
                        "vertex attribute \"{name}\" has {} values, expected {vertex_count}",
                        data.len()
                    ));
                }
                target.floats.insert(
                    name.clone(),
                    mapping
                        .iter()
                        .map(|logical| data.get(*logical).copied().unwrap_or(0.0))
                        .collect(),
                );
            } else if attr.size == 3 {
                if data.len() != vertex_count.saturating_mul(3) {
                    return Err(format!(
                        "vertex attribute \"{name}\" has {} values, expected {}",
                        data.len(),
                        vertex_count * 3
                    ));
                }
                target.vectors.insert(
                    name.clone(),
                    mapping
                        .iter()
                        .map(|logical| {
                            let base = *logical * 3;
                            Vec3::new(
                                data.get(base).copied().unwrap_or(0.0),
                                data.get(base + 1).copied().unwrap_or(0.0),
                                data.get(base + 2).copied().unwrap_or(0.0),
                            )
                        })
                        .collect(),
                );
            }
        }
        Column::I32(data) => {
            if attr.size == 1 {
                if data.len() != vertex_count {
                    return Err(format!(
                        "vertex attribute \"{name}\" has {} values, expected {vertex_count}",
                        data.len()
                    ));
                }
                target.ints.insert(
                    name.clone(),
                    mapping
                        .iter()
                        .map(|logical| data.get(*logical).copied().unwrap_or(0))
                        .collect(),
                );
            }
        }
        Column::Str(data) => {
            if data.len() != vertex_count {
                return Err(format!(
                    "vertex attribute \"{name}\" has {} strings, expected {vertex_count}",
                    data.len()
                ));
            }
            target.strings.insert(
                name.clone(),
                mapping
                    .iter()
                    .map(|logical| data.get(*logical).cloned().unwrap_or_default())
                    .collect(),
            );
        }
    }
    Ok(())
}

#[derive(Default)]
struct PrimitiveBuilder {
    polygons: Vec<Vec<u32>>,
}

impl PrimitiveBuilder {
    fn push(
        &mut self,
        vertices: &[i64],
        point_refs: &[u32],
        point_count: usize,
    ) -> Result<(), String> {
        if vertices.len() < 3 {
            return Err(format!(
                "polygon {} has {} corners · .bgeo polygons need at least 3",
                self.polygons.len(),
                vertices.len()
            ));
        }
        let mut points = Vec::with_capacity(vertices.len());
        for &vertex in vertices {
            if vertex < 0 || vertex as usize >= point_refs.len() {
                return Err(format!(
                    "polygon {} refers to vertex {vertex}, but the topology has {} vertices",
                    self.polygons.len(),
                    point_refs.len()
                ));
            }
            let point = point_refs[vertex as usize];
            if point as usize >= point_count {
                return Err(format!(
                    "a polygon refers to point {point}, but the file has {point_count} points"
                ));
            }
            points.push(point);
        }
        self.polygons.push(points);
        Ok(())
    }
}

fn read_tree_geometry(root: &BValue) -> Result<Geometry, String> {
    let top = fields(root);
    let file_version = str_field(&top, "fileversion");
    if file_version.is_empty() {
        return Err("the bgeo tree has no fileversion field".to_string());
    }
    let point_count = i64_field(&top, "pointcount")
        .ok_or_else(|| "the bgeo tree has no pointcount".to_string())?;
    let vertex_count = i64_field(&top, "vertexcount")
        .ok_or_else(|| "the bgeo tree has no vertexcount".to_string())?;
    let primitive_count = i64_field(&top, "primitivecount")
        .ok_or_else(|| "the bgeo tree has no primitivecount".to_string())?;
    if point_count < 0
        || vertex_count < 0
        || primitive_count < 0
        || point_count as usize > MAX_POINTS
        || vertex_count as usize > MAX_VERTICES
        || primitive_count as usize > MAX_PRIMITIVES
    {
        return Err(format!(
            "the bgeo counts ({point_count} points, {vertex_count} vertices, {primitive_count} primitives) are outside the supported limits"
        ));
    }
    let point_count = point_count as usize;
    let vertex_count = vertex_count as usize;
    let primitive_count = primitive_count as usize;

    // Topology: one point number per polygon corner.
    let mut point_refs: Vec<u32> = Vec::new();
    if let Some(topology) = field(&top, "topology") {
        let topology = fields(topology);
        if let Some(pointref) = field(&topology, "pointref") {
            let pointref = fields(pointref);
            if let Some(indices) = field(&pointref, "indices") {
                let numbers = int_list(indices, "the topology pointref indices")?;
                if numbers.len() < vertex_count {
                    return Err(format!(
                        "the bgeo file lists {vertex_count} vertices but its topology has {} point references",
                        numbers.len()
                    ));
                }
                point_refs = numbers[..vertex_count]
                    .iter()
                    .map(|number| {
                        if *number < 0 || (*number as usize) >= point_count {
                            Err(format!(
                                "a topology vertex refers to point {number}, but the file has {point_count} points"
                            ))
                        } else {
                            Ok(*number as u32)
                        }
                    })
                    .collect::<Result<Vec<u32>, String>>()?;
            }
        }
    }
    if vertex_count > 0 && point_refs.len() < vertex_count {
        return Err(format!(
            "the bgeo file lists {vertex_count} vertices but has no topology pointref indices"
        ));
    }

    // Primitives: Polygon_run, Poly and Poly runs.
    let mut builder = PrimitiveBuilder::default();
    if let Some(BValue::Array(primitives)) = field(&top, "primitives") {
        for entry in primitives {
            let parts = match entry {
                BValue::Array(parts) if parts.len() >= 2 => parts,
                _ => return Err("a primitive in the bgeo file is damaged".to_string()),
            };
            let head = fields(&parts[0]);
            let kind = str_field(&head, "type");
            match kind {
                "Polygon_run" => {
                    let body = fields(&parts[1]);
                    let start = i64_field(&body, "startvertex").unwrap_or(0);
                    let nprimitives = i64_field(&body, "nprimitives").unwrap_or(0);
                    if start < 0 || nprimitives < 0 {
                        return Err("a Polygon_run has a negative start or count".to_string());
                    }
                    let mut cursor = start as usize;
                    let mut produced = 0usize;
                    if let Some(rle) = field(&body, "nvertices_rle") {
                        let runs = int_list(rle, "nvertices_rle")?;
                        if runs.len() % 2 != 0 {
                            return Err("nvertices_rle has an odd number of values".to_string());
                        }
                        for pair in runs.chunks_exact(2) {
                            let corners = pair[0];
                            let repeat = pair[1];
                            if corners < 0 || repeat < 0 {
                                return Err("nvertices_rle has a negative corner count or repeat"
                                    .to_string());
                            }
                            for _ in 0..repeat {
                                let vertices: Vec<i64> = (0..corners)
                                    .map(|offset| (cursor + offset as usize) as i64)
                                    .collect();
                                builder.push(&vertices, &point_refs, point_count)?;
                                cursor = cursor.saturating_add(corners as usize);
                                produced += 1;
                            }
                        }
                    } else if let Some(nvertices) = field(&body, "nvertices") {
                        let corners_list = int_list(nvertices, "nvertices")?;
                        for corners in corners_list {
                            if corners < 0 {
                                return Err("nvertices has a negative corner count".to_string());
                            }
                            let vertices: Vec<i64> = (0..corners)
                                .map(|offset| (cursor + offset as usize) as i64)
                                .collect();
                            builder.push(&vertices, &point_refs, point_count)?;
                            cursor = cursor.saturating_add(corners as usize);
                            produced += 1;
                        }
                    } else {
                        return Err(
                            "a Polygon_run has neither nvertices_rle nor nvertices".to_string()
                        );
                    }
                    if produced != nprimitives as usize {
                        return Err(format!(
                            "a Polygon_run declares {nprimitives} primitives but lists {produced}"
                        ));
                    }
                }
                "Poly" => {
                    let body = fields(&parts[1]);
                    if matches!(field(&body, "closed"), Some(BValue::Bool(false))) {
                        return Err(
                            "open polygon primitives (curves) are not supported by the bgeo importer"
                                .to_string(),
                        );
                    }
                    let Some(vertex_value) = field(&body, "vertex") else {
                        return Err("a Poly primitive has no vertex list".to_string());
                    };
                    let vertices = int_list(vertex_value, "a Poly vertex list")?;
                    builder.push(&vertices, &point_refs, point_count)?;
                }
                "run" => {
                    let run_type = str_field(&head, "runtype");
                    if !run_type.is_empty() && run_type != "Poly" {
                        return Err(format!(
                            "the bgeo primitive run type \"{run_type}\" is not supported; the importer reads polygon geometry only"
                        ));
                    }
                    let uniform = field(&head, "uniformfields")
                        .map(fields)
                        .unwrap_or_default();
                    if matches!(field(&uniform, "closed"), Some(BValue::Bool(false))) {
                        return Err(
                            "open polygon primitives (curves) are not supported by the bgeo importer"
                                .to_string(),
                        );
                    }
                    let BValue::Array(items) = &parts[1] else {
                        return Err("a Poly run has no item list".to_string());
                    };
                    for item in items {
                        let item = fields(item);
                        let Some(vertex_value) = field(&item, "vertex") else {
                            return Err("a Poly run item has no vertex list".to_string());
                        };
                        let vertices = int_list(vertex_value, "a Poly run vertex list")?;
                        builder.push(&vertices, &point_refs, point_count)?;
                    }
                }
                other => {
                    return Err(format!(
                        "bgeo primitive type \"{}\" is not supported; the importer reads polygon geometry only",
                        if other.is_empty() { "(unnamed)" } else { other }
                    ));
                }
            }
        }
    }
    if builder.polygons.len() != primitive_count {
        return Err(format!(
            "the bgeo file declares {primitive_count} primitives but holds {} polygons",
            builder.polygons.len()
        ));
    }

    let scopes = parse_attributes(&top, point_count, vertex_count, primitive_count)?;
    let find_point = |name: &str| scopes.point.iter().find(|attr| attr.name == name);

    // P is required: a bgeo file without positions is not geometry.
    let (positions, _) = {
        let positions_attr = find_point("P")
            .ok_or_else(|| "the bgeo file has no point positions (P)".to_string())?;
        match &positions_attr.column {
            Column::F32(data) if positions_attr.size >= 3 => {
                let mut positions = Vec::with_capacity(point_count);
                for index in 0..point_count {
                    let base = index * positions_attr.size;
                    let position = Vec3::new(data[base], data[base + 1], data[base + 2]);
                    if !position.is_finite() {
                        return Err(
                            "the bgeo point positions contain non-finite values".to_string()
                        );
                    }
                    positions.push(position);
                }
                (positions, positions_attr.size)
            }
            _ => {
                return Err("the bgeo P attribute is not a 3-component float attribute".to_string());
            }
        }
    };

    let mut normals = vec![Vec3::ZERO; point_count];
    let mut has_normals = false;
    if let Some(attr) = find_point("N")
        && attr.size >= 3
        && let Column::F32(data) = &attr.column
    {
        for index in 0..point_count {
            let base = index * attr.size;
            normals[index] = Vec3::new(data[base], data[base + 1], data[base + 2]);
        }
        has_normals = normals.iter().any(|normal| normal.length_squared() > 0.0);
    }
    let mut colors = vec![Vec3::ONE; point_count];
    if let Some(attr) = find_point("Cd")
        && attr.size >= 3
        && let Column::F32(data) = &attr.column
    {
        for index in 0..point_count {
            let base = index * attr.size;
            colors[index] = Vec3::new(data[base], data[base + 1], data[base + 2]);
        }
    }
    let mut pscale = vec![1.0f32; point_count];
    if let Some(attr) = find_point("pscale")
        && attr.size == 1
        && let Column::F32(data) = &attr.column
        && data.len() == point_count
    {
        pscale.copy_from_slice(data);
    }

    let mut geometry = Geometry::with_capacity(point_count, 0);
    geometry.colors.clear();
    geometry.pscale.clear();
    for index in 0..point_count {
        geometry
            .positions
            .push(positions.get(index).copied().unwrap_or(Vec3::ZERO));
        geometry
            .normals
            .push(normals.get(index).copied().unwrap_or(Vec3::ZERO));
        geometry
            .colors
            .push(colors.get(index).copied().unwrap_or(Vec3::ONE));
        geometry
            .pscale
            .push(pscale.get(index).copied().unwrap_or(1.0));
    }

    let mut indices = Vec::new();
    let mut topology_prims = Vec::with_capacity(builder.polygons.len());
    for polygon in &builder.polygons {
        for corner in 1..polygon.len() - 1 {
            indices.push(polygon[0]);
            indices.push(polygon[corner]);
            indices.push(polygon[corner + 1]);
        }
        topology_prims.push(TopologyPrim {
            kind: "polygon".to_string(),
            points: polygon.clone(),
            triangles: Vec::new(),
        });
    }
    geometry.indices = indices;
    geometry.topology = Some(Topology {
        prims: topology_prims,
    });
    if !has_normals {
        geometry.compute_normals();
    }

    // Point attributes other than the built-ins.
    for attr in &scopes.point {
        if is_point_builtin(&attr.name) {
            continue;
        }
        install_direct(&mut geometry.attributes, attr, point_count)?;
    }
    // Vertex attributes expand from polygon corners to Stream's render corners.
    let mapping = render_to_logical_vertex(&geometry);
    for attr in &scopes.vertex {
        install_vertex_attr(
            &mut geometry.vertex_attributes,
            attr,
            vertex_count,
            &mapping,
        )?;
    }
    // Primitive attributes are one value per logical polygon.
    for attr in &scopes.prim {
        install_direct(&mut geometry.prim_attributes, attr, primitive_count)?;
    }
    // Detail attributes are one value for the whole detail.
    for attr in &scopes.detail {
        install_direct(&mut geometry.detail_attributes, attr, 1)?;
    }
    geometry.groups.points = parse_groups(&top, "pointgroups", point_count)?;
    geometry.prim_groups = parse_groups(&top, "primitivegroups", primitive_count)?;
    let logical_groups = parse_groups(&top, "vertexgroups", vertex_count)?;
    if !logical_groups.is_empty() {
        let mapping = render_to_logical_vertex(&geometry);
        for (name, members) in logical_groups {
            let mut corners: Vec<u32> = Vec::new();
            for (corner, logical) in mapping.iter().enumerate() {
                if members.contains(&(*logical as u32)) {
                    corners.push(corner as u32);
                }
            }
            corners.sort_unstable();
            corners.dedup();
            geometry.vertex_groups.corners.insert(name, corners);
        }
    }
    Ok(geometry)
}

impl ReadGeometry {
    fn header_from(root: &BValue, compressed: bool) -> Result<Header, String> {
        let top = fields(root);
        let file_version = str_field(&top, "fileversion");
        if file_version.is_empty() {
            return Err("the bgeo tree has no fileversion field".to_string());
        }
        let count = |key: &str| -> Result<usize, String> {
            let value =
                i64_field(&top, key).ok_or_else(|| format!("the bgeo tree has no {key} field"))?;
            if value < 0 {
                return Err(format!("the bgeo {key} is negative"));
            }
            usize::try_from(value).map_err(|_| format!("the bgeo {key} is too large"))
        };
        Ok(Header {
            file_version: file_version.to_string(),
            point_count: count("pointcount")?,
            vertex_count: count("vertexcount")?,
            primitive_count: count("primitivecount")?,
            compressed,
        })
    }

    fn from_tree(root: &BValue) -> Result<Geometry, String> {
        read_tree_geometry(root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_geometry() -> Geometry {
        let mut geometry = Geometry::with_capacity(6, 3);
        let positions = [
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(-1.0, 1.0, 0.0),
            Vec3::new(2.0, 0.5, 0.0),
            Vec3::new(2.0, 1.5, 0.0),
        ];
        let colors = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.5, 0.25, 0.75),
            Vec3::new(0.0, 0.0, 0.0),
        ];
        for (index, position) in positions.iter().enumerate() {
            geometry.add_point(
                *position,
                Vec3::new(0.0, 0.0, 1.0),
                colors[index],
                1.0 + index as f32 * 0.25,
            );
        }
        // A quad followed by a triangle: mixed polygon sizes.
        geometry.add_polygon(&[0, 1, 2, 3]);
        geometry.add_polygon(&[0, 4, 5]);
        // Logical vertex values for the quad (4) and triangle (3), expanded
        // to Stream's render triangle corners in the same way the reader does.
        geometry.vertex_attributes.floats.insert(
            "weight".to_string(),
            vec![10.0, 11.0, 12.0, 10.0, 12.0, 13.0, 20.0, 21.0, 22.0],
        );
        geometry
            .vertex_attributes
            .ints
            .insert("vid".to_string(), vec![1, 2, 3, 1, 3, 4, 5, 6, 7]);
        geometry.vertex_attributes.vectors.insert(
            "vdir".to_string(),
            vec![
                Vec3::X,
                Vec3::Y,
                Vec3::Z,
                Vec3::X,
                Vec3::Z,
                Vec3::NEG_X,
                Vec3::NEG_Y,
                Vec3::NEG_Z,
                Vec3::new(0.5, 0.5, 0.0),
            ],
        );
        geometry
            .attributes
            .floats
            .insert("density".to_string(), vec![0.5, 1.0, 1.5, 2.0, 2.5, 3.0]);
        geometry
            .attributes
            .ints
            .insert("id".to_string(), vec![7, 8, 9, 10, 11, 12]);
        geometry.attributes.vectors.insert(
            "v".to_string(),
            vec![
                Vec3::X,
                Vec3::Y,
                Vec3::Z,
                Vec3::new(1.0, 2.0, 3.0),
                Vec3::new(-1.0, -2.0, -3.0),
                Vec3::ZERO,
            ],
        );
        geometry.attributes.strings.insert(
            "tag".to_string(),
            vec![
                "a".to_string(),
                "b".to_string(),
                "a".to_string(),
                "b".to_string(),
                "c".to_string(),
                "a".to_string(),
            ],
        );
        geometry
            .prim_attributes
            .floats
            .insert("area".to_string(), vec![4.0, 0.5]);
        geometry
            .prim_attributes
            .ints
            .insert("prim_id".to_string(), vec![100, 200]);
        geometry
            .prim_attributes
            .vectors
            .insert("n".to_string(), vec![Vec3::Z, Vec3::NEG_Z]);
        geometry
            .detail_attributes
            .floats
            .insert("total".to_string(), vec![2.0]);
        geometry
            .detail_attributes
            .ints
            .insert("version".to_string(), vec![5]);
        geometry
            .detail_attributes
            .vectors
            .insert("center".to_string(), vec![Vec3::new(0.25, 0.5, 0.75)]);
        geometry
            .detail_attributes
            .strings
            .insert("label".to_string(), vec!["mixed mesh".to_string()]);
        geometry
            .groups
            .points
            .insert("top".to_string(), vec![2, 3, 5]);
        geometry.prim_groups.insert("faces".to_string(), vec![1]);
        geometry
    }

    #[test]
    fn round_trip_preserves_mixed_polygons_attributes_and_groups() {
        let original = sample_geometry();
        for compress in [false, true] {
            let bytes = encode(&original, compress).expect("encode");
            if compress {
                assert_eq!(&bytes[..2], &[0x1f, 0x8b], "gzip magic");
            } else {
                assert_eq!(&bytes[..5], &MAGIC, "bgeo binary JSON magic");
            }
            let decoded = decode(&bytes, compress).expect("decode");
            assert_eq!(decoded.point_count(), 6);
            assert_eq!(decoded.tri_count(), 3);
            assert_eq!(decoded.logical_prim_count(), 2);
            assert_eq!(decoded.logical_vertex_count(), 7);
            assert_eq!(
                decoded.logical_polygons(),
                vec![vec![0, 1, 2, 3], vec![0, 4, 5]]
            );
            assert_eq!(decoded.indices, original.indices);
            assert_eq!(decoded.positions, original.positions);
            assert_eq!(decoded.colors, original.colors);
            assert_eq!(decoded.normals, original.normals);
            assert_eq!(decoded.pscale, original.pscale);
            assert_eq!(
                decoded.attributes.floats["density"],
                original.attributes.floats["density"]
            );
            assert_eq!(
                decoded.attributes.ints["id"],
                original.attributes.ints["id"]
            );
            assert_eq!(
                decoded.attributes.vectors["v"],
                original.attributes.vectors["v"]
            );
            assert_eq!(
                decoded.attributes.strings["tag"],
                original.attributes.strings["tag"]
            );
            assert_eq!(
                decoded.vertex_attributes.floats["weight"],
                original.vertex_attributes.floats["weight"]
            );
            assert_eq!(
                decoded.vertex_attributes.ints["vid"],
                original.vertex_attributes.ints["vid"]
            );
            assert_eq!(
                decoded.vertex_attributes.vectors["vdir"],
                original.vertex_attributes.vectors["vdir"]
            );
            assert_eq!(
                decoded.prim_attributes.floats["area"],
                original.prim_attributes.floats["area"]
            );
            assert_eq!(
                decoded.prim_attributes.ints["prim_id"],
                original.prim_attributes.ints["prim_id"]
            );
            assert_eq!(
                decoded.prim_attributes.vectors["n"],
                original.prim_attributes.vectors["n"]
            );
            assert_eq!(
                decoded.detail_attributes.floats["total"],
                original.detail_attributes.floats["total"]
            );
            assert_eq!(
                decoded.detail_attributes.ints["version"],
                original.detail_attributes.ints["version"]
            );
            assert_eq!(
                decoded.detail_attributes.vectors["center"],
                original.detail_attributes.vectors["center"]
            );
            assert_eq!(
                decoded.detail_attributes.strings["label"],
                original.detail_attributes.strings["label"]
            );
            assert_eq!(decoded.groups.points["top"], original.groups.points["top"]);
            assert_eq!(decoded.prim_groups["faces"], vec![1]);
        }
    }

    #[test]
    fn header_and_sizes_match_the_documented_layout() {
        let geometry = sample_geometry();
        let plain = encode(&geometry, false).expect("encode plain");
        let info = header(&plain).expect("header");
        assert_eq!(
            info,
            Header {
                file_version: FILE_VERSION.to_string(),
                point_count: 6,
                vertex_count: 7,
                primitive_count: 2,
                compressed: false,
            }
        );
        // Parse the tree directly and check the topology, RLE runs and
        // attribute counts Houdini reads.
        let root = parse_root(&plain).expect("root");
        let top = fields(&root);
        assert_eq!(str_field(&top, "fileversion"), "16.5.268");
        assert_eq!(i64_field(&top, "hasindex"), Some(0));
        let topology = fields(field(&top, "topology").unwrap());
        let pointref = fields(field(&topology, "pointref").unwrap());
        let refs = int_list(field(&pointref, "indices").unwrap(), "refs").unwrap();
        assert_eq!(refs, vec![0, 1, 2, 3, 0, 4, 5]);
        let primitives = match field(&top, "primitives").unwrap() {
            BValue::Array(items) => items,
            _ => panic!("primitives array"),
        };
        let run = match &primitives[0] {
            BValue::Array(parts) => parts,
            _ => panic!("primitive pair"),
        };
        let head = fields(&run[0]);
        assert_eq!(str_field(&head, "type"), "Polygon_run");
        let body = fields(&run[1]);
        assert_eq!(i64_field(&body, "startvertex"), Some(0));
        assert_eq!(i64_field(&body, "nprimitives"), Some(2));
        assert_eq!(
            int_list(field(&body, "nvertices_rle").unwrap(), "rle").unwrap(),
            vec![4, 1, 3, 1]
        );
        let attributes = fields(field(&top, "attributes").unwrap());
        let point_attrs = match field(&attributes, "pointattributes").unwrap() {
            BValue::Array(items) => items,
            _ => panic!("point attributes"),
        };
        let point_names: Vec<String> = point_attrs
            .iter()
            .map(|entry| match entry {
                BValue::Array(parts) => str_field(&fields(&parts[0]), "name").to_string(),
                _ => String::new(),
            })
            .collect();
        for name in ["P", "N", "Cd", "pscale", "density", "id", "v", "tag"] {
            assert!(
                point_names.iter().any(|candidate| candidate == name),
                "{name} missing from {point_names:?}"
            );
        }
        let vertex_attrs = match field(&attributes, "vertexattributes").unwrap() {
            BValue::Array(items) => items,
            _ => panic!("vertex attributes"),
        };
        assert_eq!(vertex_attrs.len(), 3);
        let prim_attrs = match field(&attributes, "primitiveattributes").unwrap() {
            BValue::Array(items) => items,
            _ => panic!("primitive attributes"),
        };
        assert_eq!(prim_attrs.len(), 3);
        let detail_attrs = match field(&attributes, "detailattributes").unwrap() {
            BValue::Array(items) => items,
            _ => panic!("detail attributes"),
        };
        assert_eq!(detail_attrs.len(), 4);

        // gzip trailer ISIZE is the uncompressed tree length and the payload
        // inflates to exactly the plain bytes.
        let compressed = encode(&geometry, true).expect("encode gzip");
        assert_eq!(&compressed[..2], &[0x1f, 0x8b]);
        assert_eq!(compressed[2], 0x08);
        let inflated = gzip_decompress(&compressed, MAX_DECOMPRESSED_BYTES).expect("inflate");
        assert_eq!(inflated, plain);
        let trailer = &compressed[compressed.len() - 8..];
        let crc = u32::from_le_bytes(trailer[0..4].try_into().unwrap());
        let size = u32::from_le_bytes(trailer[4..8].try_into().unwrap());
        assert_eq!(crc, crc32(&plain));
        assert_eq!(size as usize, plain.len());
        let info = header(&compressed).expect("gzip header");
        assert!(info.compressed);
        assert_eq!(info.primitive_count, 2);
    }

    #[test]
    fn rejects_broken_headers_gzip_and_classic_files() {
        let geometry = sample_geometry();
        let plain = encode(&geometry, false).expect("encode");
        assert!(
            decode(b"PGEOMETRY V5\n", false)
                .unwrap_err()
                .contains("classic Houdini")
        );
        assert!(
            decode(b"Bgeo\0\0\0", false)
                .unwrap_err()
                .contains("classic Houdini")
        );
        assert!(
            decode(&plain, true)
                .unwrap_err()
                .contains("not gzip-compressed")
        );
        let mut wrong_magic = plain.clone();
        wrong_magic[2] = b'X';
        assert!(
            decode(&wrong_magic, false)
                .unwrap_err()
                .contains("binary JSON magic")
        );
        assert!(
            decode(&plain[..plain.len() / 2], false)
                .unwrap_err()
                .contains("ends too soon")
        );
        let mut bad_crc = encode(&geometry, true).expect("encode gzip");
        let last = bad_crc.len();
        bad_crc[last - 8] ^= 0xff;
        assert!(
            gzip_decompress(&bad_crc, MAX_DECOMPRESSED_BYTES)
                .unwrap_err()
                .contains("CRC32")
        );
        assert!(header(b"not a bgeo").is_err());
    }

    #[test]
    fn reads_houdini_paged_point_positions() {
        // A minimal tree as Houdini writes .bgeo: P packed in pages of 2 with
        // xyz element-by-element and a constant w on every page.
        let points = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ];
        let mut paged = Vec::new();
        let mut pages = Vec::new();
        for chunk in points.chunks(2) {
            for point in chunk {
                paged.push(BValue::Float(point.x as f64));
                paged.push(BValue::Float(point.y as f64));
                paged.push(BValue::Float(point.z as f64));
            }
            paged.push(BValue::Float(1.0));
            pages.push(BValue::Bool(true));
        }
        // One flag list per packing block: xyz is element-by-element on every
        // page, w is constant on every page.
        let flags = BValue::Array(vec![
            BValue::Array(vec![
                BValue::Bool(false),
                BValue::Bool(false),
                BValue::Bool(false),
            ]),
            BValue::Array(pages),
        ]);
        let p_values = flat(vec![
            ("size", BValue::Int(4)),
            ("storage", BValue::Str("fpreal32".to_string())),
            ("pagesize", BValue::Int(2)),
            (
                "packing",
                BValue::Array(vec![BValue::Int(3), BValue::Int(1)]),
            ),
            ("constantpageflags", flags),
            ("rawpagedata", BValue::Array(paged)),
        ]);
        let p_attr = BValue::Array(vec![
            flat(vec![
                ("scope", BValue::Str("public".to_string())),
                ("type", BValue::Str("numeric".to_string())),
                ("name", BValue::Str("P".to_string())),
                ("options", BValue::Object(Vec::new())),
            ]),
            flat(vec![
                ("size", BValue::Int(4)),
                ("storage", BValue::Str("fpreal32".to_string())),
                ("values", p_values),
            ]),
        ]);
        let root = flat(vec![
            ("fileversion", BValue::Str("16.5.268".to_string())),
            ("hasindex", BValue::Bool(false)),
            ("pointcount", BValue::Int(3)),
            ("vertexcount", BValue::Int(3)),
            ("primitivecount", BValue::Int(1)),
            (
                "topology",
                flat(vec![(
                    "pointref",
                    flat(vec![(
                        "indices",
                        BValue::Array(vec![BValue::Int(0), BValue::Int(1), BValue::Int(2)]),
                    )]),
                )]),
            ),
            (
                "attributes",
                flat(vec![("pointattributes", BValue::Array(vec![p_attr]))]),
            ),
            (
                "primitives",
                BValue::Array(vec![BValue::Array(vec![
                    flat(vec![("type", BValue::Str("Polygon_run".to_string()))]),
                    flat(vec![
                        ("startvertex", BValue::Int(0)),
                        ("nprimitives", BValue::Int(1)),
                        (
                            "nvertices_rle",
                            BValue::Array(vec![BValue::Int(3), BValue::Int(1)]),
                        ),
                    ]),
                ])]),
            ),
        ]);
        let bytes = encode_tree(&root);
        let decoded = decode(&bytes, false).expect("decode paged P");
        assert_eq!(decoded.positions, points.to_vec());
        assert_eq!(decoded.logical_prim_count(), 1);
        assert_eq!(decoded.indices, vec![0, 1, 2]);
    }
}
