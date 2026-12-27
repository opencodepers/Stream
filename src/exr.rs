//! A small pure-Rust OpenEXR scanline writer.
//!
//! The writer emits uncompressed scanline EXR files with arbitrary named
//! channels. Each channel is stored as 16-bit half or 32-bit float. Layer
//! channels use the usual `layer.name` convention. It has no native
//! dependency, so the browser build writes EXR too.

use std::io::Write;
use std::path::Path;

/// One named EXR channel. `data` is row-major top to bottom, left to right.
#[derive(Clone, Debug)]
pub struct ExrChannel {
    pub name: String,
    pub data: Vec<f32>,
}

/// Attributes written to every file we produce.
const MAGIC: u32 = 20000630;
const VERSION: u32 = 2;
const HALF: i32 = 1;
const FLOAT: i32 = 2;

/// Convert an f32 to IEEE-754 binary16 bits with round to nearest even.
pub fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32;
    let mantissa = bits & 0x007f_ffff;
    if exponent == 0xff {
        return sign
            | 0x7c00
            | if mantissa != 0 {
                0x0200 | (mantissa >> 13) as u16
            } else {
                0
            };
    }
    let mut exponent = exponent - 127 + 15;
    if exponent >= 31 {
        return sign | 0x7c00;
    }
    if exponent <= 0 {
        if exponent < -10 {
            return sign;
        }
        let mantissa = mantissa | 0x0080_0000;
        let shift = (14 - exponent) as u32;
        let rounded = (mantissa + (1 << (shift - 1))) >> shift;
        return sign | rounded as u16;
    }
    let mut rounded = mantissa + 0x0000_1000;
    if rounded & 0x0080_0000 != 0 {
        exponent += 1;
        if exponent >= 31 {
            return sign | 0x7c00;
        }
        rounded = 0;
    }
    sign | ((exponent as u16) << 10) | ((rounded >> 13) & 0x03ff) as u16
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn attribute(out: &mut Vec<u8>, name: &str, kind: &str, data: &[u8]) {
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    out.extend_from_slice(kind.as_bytes());
    out.push(0);
    put_i32(out, data.len() as i32);
    out.extend_from_slice(data);
}

/// Encode channels as an uncompressed scanline EXR. Channel names are sorted
/// alphabetically as the format requires. `half` selects 16-bit half pixels;
/// otherwise channels are stored as 32-bit float.
pub fn encode_exr(
    width: u32,
    height: u32,
    channels: &[ExrChannel],
    half: bool,
) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("EXR width and height must be positive".to_string());
    }
    if channels.is_empty() {
        return Err("EXR needs at least one channel".to_string());
    }
    let pixels = width as usize * height as usize;
    let mut sorted: Vec<&ExrChannel> = channels.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    for (index, channel) in sorted.iter().enumerate() {
        if channel.name.is_empty() || channel.name.contains('\0') {
            return Err(format!("invalid EXR channel name '{}'", channel.name));
        }
        if channel.data.len() != pixels {
            return Err(format!(
                "EXR channel '{}' has {} samples, expected {pixels}",
                channel.name,
                channel.data.len()
            ));
        }
        if index > 0 && sorted[index - 1].name == channel.name {
            return Err(format!("duplicate EXR channel '{}'", channel.name));
        }
    }

    let mut out = Vec::new();
    put_u32(&mut out, MAGIC);
    put_u32(&mut out, VERSION);

    // chlist
    let mut channel_list = Vec::new();
    for channel in &sorted {
        channel_list.extend_from_slice(channel.name.as_bytes());
        channel_list.push(0);
        put_i32(&mut channel_list, if half { HALF } else { FLOAT });
        channel_list.push(0); // pLinear
        channel_list.extend_from_slice(&[0, 0, 0]);
        put_i32(&mut channel_list, 1); // xSampling
        put_i32(&mut channel_list, 1); // ySampling
    }
    channel_list.push(0);
    attribute(&mut out, "channels", "chlist", &channel_list);

    let window = {
        let mut bytes = Vec::with_capacity(16);
        put_i32(&mut bytes, 0);
        put_i32(&mut bytes, 0);
        put_i32(&mut bytes, width as i32 - 1);
        put_i32(&mut bytes, height as i32 - 1);
        bytes
    };
    attribute(&mut out, "compression", "compression", &[0]);
    attribute(&mut out, "dataWindow", "box2i", &window);
    attribute(&mut out, "displayWindow", "box2i", &window);
    attribute(&mut out, "lineOrder", "lineOrder", &[0]);
    attribute(&mut out, "pixelAspectRatio", "float", &1.0f32.to_le_bytes());
    attribute(&mut out, "screenWindowCenter", "v2f", &[0u8; 8]);
    attribute(
        &mut out,
        "screenWindowWidth",
        "float",
        &1.0f32.to_le_bytes(),
    );
    out.push(0); // end of header

    let bytes_per_sample = if half { 2usize } else { 4usize };
    let line_bytes = width as usize * sorted.len() * bytes_per_sample;
    let table_start = out.len();
    let data_start = table_start + height as usize * 8;
    for y in 0..height as usize {
        put_u64(&mut out, (data_start + y * (8 + line_bytes)) as u64);
    }
    for y in 0..height as usize {
        put_i32(&mut out, y as i32);
        put_i32(&mut out, line_bytes as i32);
        let row = y * width as usize;
        for channel in &sorted {
            for x in 0..width as usize {
                let value = channel.data[row + x];
                if half {
                    out.extend_from_slice(&f32_to_f16(value).to_le_bytes());
                } else {
                    out.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
    }
    Ok(out)
}

/// Write an uncompressed scanline EXR file.
pub fn write_exr(
    path: &Path,
    width: u32,
    height: u32,
    channels: &[ExrChannel],
    half: bool,
) -> Result<(), String> {
    let bytes = encode_exr(width, height, channels, half)?;
    let mut file =
        std::fs::File::create(path).map_err(|error| format!("could not create: {error}"))?;
    file.write_all(&bytes)
        .map_err(|error| format!("could not write: {error}"))
}

/// Decode binary16 bits back to f32.
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits & 0x8000) as u32) << 16;
    let exponent = ((bits >> 10) & 0x1f) as u32;
    let mantissa = (bits & 0x03ff) as u32;
    let value = match exponent {
        0 => {
            if mantissa == 0 {
                sign
            } else {
                let mut mantissa = mantissa;
                let mut exponent: i32 = 127 - 14;
                while mantissa & 0x0400 == 0 {
                    mantissa <<= 1;
                    exponent -= 1;
                }
                mantissa &= 0x03ff;
                sign | ((exponent as u32) << 23) | (mantissa << 13)
            }
        }
        31 => sign | 0x7f80_0000 | (mantissa << 13),
        _ => sign | ((exponent + 127 - 15) << 23) | (mantissa << 13),
    };
    f32::from_bits(value)
}

/// Decode an EXR produced by [`encode_exr`] (uncompressed scanline, half or
/// float channels). Returns the size, sorted channel names and their samples.
pub fn decode_exr(bytes: &[u8]) -> Result<(u32, u32, Vec<ExrChannel>), String> {
    fn read_u32(bytes: &[u8], at: &mut usize) -> Result<u32, String> {
        let slice = bytes
            .get(*at..*at + 4)
            .ok_or_else(|| "truncated EXR".to_string())?;
        *at += 4;
        Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }
    fn read_i32(bytes: &[u8], at: &mut usize) -> Result<i32, String> {
        Ok(read_u32(bytes, at)? as i32)
    }
    fn read_u64(bytes: &[u8], at: &mut usize) -> Result<u64, String> {
        let slice = bytes
            .get(*at..*at + 8)
            .ok_or_else(|| "truncated EXR".to_string())?;
        *at += 8;
        let mut array = [0u8; 8];
        array.copy_from_slice(slice);
        Ok(u64::from_le_bytes(array))
    }
    fn read_string(bytes: &[u8], at: &mut usize) -> Result<String, String> {
        let start = *at;
        while *bytes.get(*at).ok_or_else(|| "truncated EXR".to_string())? != 0 {
            *at += 1;
        }
        let text = String::from_utf8_lossy(&bytes[start..*at]).into_owned();
        *at += 1;
        Ok(text)
    }
    let mut at = 0usize;
    if read_u32(bytes, &mut at)? != MAGIC {
        return Err("not an EXR file".to_string());
    }
    let version = read_u32(bytes, &mut at)?;
    if version & 0xff != VERSION {
        return Err(format!("unsupported EXR version {version}"));
    }
    let mut channels: Vec<(String, i32)> = Vec::new();
    let mut width = 0u32;
    let mut height = 0u32;
    loop {
        let name = read_string(bytes, &mut at)?;
        if name.is_empty() {
            break;
        }
        let kind = read_string(bytes, &mut at)?;
        let size = read_i32(bytes, &mut at)?;
        if size < 0 {
            return Err("negative EXR attribute size".to_string());
        }
        let start = at;
        let end = at + size as usize;
        if bytes.len() < end {
            return Err("truncated EXR attribute".to_string());
        }
        if name == "channels" {
            let mut inner = start;
            while inner < end {
                let channel = read_string(bytes, &mut inner)?;
                if channel.is_empty() {
                    break;
                }
                let pixel_type = read_i32(bytes, &mut inner)?;
                inner += 4; // pLinear and reserved
                let _x_sampling = read_i32(bytes, &mut inner)?;
                let _y_sampling = read_i32(bytes, &mut inner)?;
                channels.push((channel, pixel_type));
            }
        } else if name == "dataWindow" && kind == "box2i" {
            let mut inner = start;
            let _x_min = read_i32(bytes, &mut inner)?;
            let _y_min = read_i32(bytes, &mut inner)?;
            let x_max = read_i32(bytes, &mut inner)?;
            let y_max = read_i32(bytes, &mut inner)?;
            width = (x_max + 1).max(0) as u32;
            height = (y_max + 1).max(0) as u32;
        }
        at = end;
    }
    if channels.is_empty() || width == 0 || height == 0 {
        return Err("EXR has no channels or an empty window".to_string());
    }
    let pixels = width as usize * height as usize;
    let mut data: Vec<Vec<f32>> = channels.iter().map(|_| vec![0.0; pixels]).collect();
    let mut offsets = Vec::with_capacity(height as usize);
    for _ in 0..height {
        offsets.push(read_u64(bytes, &mut at)? as usize);
    }
    let mut order: Vec<usize> = (0..channels.len()).collect();
    order.sort_by(|a, b| channels[*a].0.cmp(&channels[*b].0));
    for y in 0..height as usize {
        let mut block = offsets[y];
        let scan_y = read_i32(bytes, &mut block)?;
        let data_size = read_i32(bytes, &mut block)?;
        if scan_y < 0 || scan_y as u32 >= height || data_size < 0 {
            return Err("bad EXR scanline".to_string());
        }
        let row = scan_y as usize * width as usize;
        for index in &order {
            let pixel_type = channels[*index].1;
            for x in 0..width as usize {
                let value = match pixel_type {
                    HALF => {
                        let bits = bytes
                            .get(block..block + 2)
                            .ok_or_else(|| "truncated EXR pixels".to_string())?;
                        block += 2;
                        f16_to_f32(u16::from_le_bytes([bits[0], bits[1]]))
                    }
                    FLOAT => {
                        let bits = bytes
                            .get(block..block + 4)
                            .ok_or_else(|| "truncated EXR pixels".to_string())?;
                        block += 4;
                        f32::from_le_bytes([bits[0], bits[1], bits[2], bits[3]])
                    }
                    other => return Err(format!("unsupported EXR pixel type {other}")),
                };
                data[*index][row + x] = value;
            }
        }
    }
    Ok((
        width,
        height,
        channels
            .into_iter()
            .zip(data)
            .map(|((name, _), data)| ExrChannel { name, data })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_round_trips_common_values() {
        for value in [0.0f32, 1.0, 0.5, -2.5, 0.001, 12.5] {
            let back = f16_to_f32(f32_to_f16(value));
            assert!(
                (back - value).abs() <= value.abs() * 0.002 + 1e-6,
                "{value} -> {back}"
            );
        }
    }

    #[test]
    fn writes_layers_as_half_and_float() {
        let width = 2u32;
        let height = 2u32;
        let channels = vec![
            ExrChannel {
                name: "R".to_string(),
                data: vec![0.0, 0.5, 1.0, 0.25],
            },
            ExrChannel {
                name: "Z".to_string(),
                data: vec![1.0, 2.0, 3.0, 4.0],
            },
        ];
        for half in [true, false] {
            let bytes = encode_exr(width, height, &channels, half).expect("encode");
            assert_eq!(&bytes[..4], &[0x76, 0x2f, 0x31, 0x01]);
            let (w, h, decoded) = decode_exr(&bytes).expect("decode");
            assert_eq!((w, h), (width, height));
            assert_eq!(decoded.len(), 2);
            assert_eq!(decoded[0].name, "R");
            assert_eq!(decoded[1].name, "Z");
            for (a, b) in channels[0].data.iter().zip(&decoded[0].data) {
                assert!((a - b).abs() < 2e-3);
            }
            for (a, b) in channels[1].data.iter().zip(&decoded[1].data) {
                assert!((a - b).abs() < 2e-3);
            }
        }
    }
}
