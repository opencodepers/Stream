//! A tiny PNG codec, so the app can save a rendered frame (`--shot`) and the COP
//! network can read and write pictures without pulling in an image library.
//!
//! The encoder writes 8-bit RGBA PNGs using uncompressed ("stored") zlib
//! blocks. Files are larger than a normal encoder's output, but every viewer
//! reads them, and the code stays a page long.
//!
//! The decoder reads 8-bit, non-interlaced PNGs of colour type 0 (grey), 2
//! (RGB), 4 (grey and alpha) and 6 (RGBA), with every filter type. The inflate
//! step uses `miniz_oxide`, which the USD importer already depends on. Sixteen
//! bit files, palette files and interlaced files are reported, not guessed at.

/// Encode `rgba` (four bytes per pixel, row major) as a PNG file.
pub fn encode(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len() / 2 + 128);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    // 8 bit depth, colour type 6 (RGBA), deflate, adaptive filter, no interlace.
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);

    // Raw scanlines, each prefixed with filter type 0.
    let stride = width as usize * 4;
    let mut raw = Vec::with_capacity((stride + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0);
        let start = y * stride;
        raw.extend_from_slice(&rgba[start..start + stride]);
    }

    // A zlib stream of stored blocks.
    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let mut offset = 0;
    while offset < raw.len() {
        let len = (raw.len() - offset).min(65535);
        let last = offset + len >= raw.len();
        zlib.push(u8::from(last));
        zlib.extend_from_slice(&(len as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(len as u16)).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + len]);
        offset += len;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Write a PNG to `path`.
pub fn write(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, encode(width, height, rgba))
}

/// A decoded picture: eight bits per channel, four channels, row major.
#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Read a PNG file's bytes into RGBA8 samples.
pub fn decode(bytes: &[u8]) -> Result<Decoded, String> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 8 || bytes[..8] != SIGNATURE {
        return Err("not a PNG file: the signature is wrong".to_string());
    }
    let (mut width, mut height) = (0u32, 0u32);
    let (mut bit_depth, mut colour_type, mut interlace) = (0u8, 0u8, 0u8);
    let mut idat = Vec::new();
    let mut offset = 8usize;
    while offset + 8 <= bytes.len() {
        let length = u32::from_be_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]) as usize;
        let kind = [
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ];
        let start = offset + 8;
        let end = start
            .checked_add(length)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| "PNG chunk runs past the end of the file".to_string())?;
        let data = &bytes[start..end];
        match &kind {
            b"IHDR" => {
                if data.len() < 13 {
                    return Err("PNG header is short".to_string());
                }
                width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                bit_depth = data[8];
                colour_type = data[9];
                interlace = data[12];
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        offset = end + 4;
    }
    if width == 0 || height == 0 {
        return Err("PNG has no picture: the header is missing".to_string());
    }
    if bit_depth != 8 {
        return Err(format!(
            "PNG is {bit_depth} bits per channel; only 8 bit files are read"
        ));
    }
    if interlace != 0 {
        return Err("PNG is interlaced; only plain scan order is read".to_string());
    }
    let channels = match colour_type {
        0 => 1usize,
        2 => 3,
        4 => 2,
        6 => 4,
        other => {
            return Err(format!(
                "PNG colour type {other} is not read; only grey, RGB and their alpha forms are"
            ));
        }
    };
    if idat.is_empty() {
        return Err("PNG has no image data".to_string());
    }
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&idat)
        .map_err(|error| format!("PNG data did not inflate: {error:?}"))?;
    let stride = width as usize * channels;
    let needed = (stride + 1) * height as usize;
    if raw.len() < needed {
        return Err(format!(
            "PNG data is {} bytes, the picture needs {needed}",
            raw.len()
        ));
    }

    // Undo the per scanline filter, one row at a time.
    let mut pixels = vec![0u8; stride * height as usize];
    for y in 0..height as usize {
        let source = y * (stride + 1);
        let filter = raw[source];
        let row = &raw[source + 1..source + 1 + stride];
        let previous_start = y.saturating_sub(1) * stride;
        for x in 0..stride {
            let left = if x >= channels {
                pixels[y * stride + x - channels]
            } else {
                0
            };
            let up = if y > 0 { pixels[previous_start + x] } else { 0 };
            let corner = if y > 0 && x >= channels {
                pixels[previous_start + x - channels]
            } else {
                0
            };
            let value = match filter {
                0 => row[x],
                1 => row[x].wrapping_add(left),
                2 => row[x].wrapping_add(up),
                3 => row[x].wrapping_add(((left as u16 + up as u16) / 2) as u8),
                4 => row[x].wrapping_add(paeth(left, up, corner)),
                other => return Err(format!("PNG row {y} uses filter {other}")),
            };
            pixels[y * stride + x] = value;
        }
    }

    // Widen to RGBA whatever the file carried.
    let mut rgba = vec![255u8; width as usize * height as usize * 4];
    for index in 0..width as usize * height as usize {
        let source = index * channels;
        let target = index * 4;
        match channels {
            1 => {
                let grey = pixels[source];
                rgba[target] = grey;
                rgba[target + 1] = grey;
                rgba[target + 2] = grey;
            }
            2 => {
                let grey = pixels[source];
                rgba[target] = grey;
                rgba[target + 1] = grey;
                rgba[target + 2] = grey;
                rgba[target + 3] = pixels[source + 1];
            }
            3 => {
                rgba[target] = pixels[source];
                rgba[target + 1] = pixels[source + 1];
                rgba[target + 2] = pixels[source + 2];
            }
            _ => {
                rgba[target] = pixels[source];
                rgba[target + 1] = pixels[source + 1];
                rgba[target + 2] = pixels[source + 2];
                rgba[target + 3] = pixels[source + 3];
            }
        }
    }
    Ok(Decoded {
        width,
        height,
        rgba,
    })
}

/// The Paeth predictor from the PNG specification.
fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let estimate = left as i32 + up as i32 - corner as i32;
    let to_left = (estimate - left as i32).abs();
    let to_up = (estimate - up as i32).abs();
    let to_corner = (estimate - corner as i32).abs();
    if to_left <= to_up && to_left <= to_corner {
        left
    } else if to_up <= to_corner {
        up
    } else {
        corner
    }
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        let mut c = (crc ^ byte as u32) & 0xFF;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        crc = (crc >> 8) ^ c;
    }
    !crc
}
