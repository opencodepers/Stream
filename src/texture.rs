//! Image texture files for shaders, the VEX standard library and glTF export.
//!
//! A texture reference is a file path on desktop, or a `data:image/...;base64,`
//! / `base64:` / `b64:` reference that works in both builds. Missing or bad
//! textures return a clear error and the caller shades with a magenta placeholder.

use glam::{Vec2, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WrapMode {
    Repeat,
    Clamp,
    Mirror,
}

impl WrapMode {
    pub fn from_u8(value: u8) -> WrapMode {
        match value {
            1 => WrapMode::Clamp,
            2 => WrapMode::Mirror,
            _ => WrapMode::Repeat,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            WrapMode::Repeat => "repeat",
            WrapMode::Clamp => "clamp",
            WrapMode::Mirror => "mirror",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    /// Row-major linear colours, one entry per pixel.
    pub rgb: Vec<Vec3>,
}

impl Texture {
    /// Decode PNG or JPEG bytes into a texture.
    pub fn from_bytes(bytes: &[u8], label: &str) -> Result<Texture, String> {
        let decoded = image::load_from_memory(bytes)
            .map_err(|error| format!("Texture '{label}': could not decode image: {error}"))?;
        let rgba = decoded.to_rgba8();
        let width = rgba.width();
        let height = rgba.height();
        if width == 0 || height == 0 {
            return Err(format!("Texture '{label}': image has no pixels"));
        }
        let mut rgb = Vec::with_capacity((width * height) as usize);
        for pixel in rgba.pixels() {
            rgb.push(Vec3::new(
                pixel[0] as f32 / 255.0,
                pixel[1] as f32 / 255.0,
                pixel[2] as f32 / 255.0,
            ));
        }
        Ok(Texture { width, height, rgb })
    }

    /// Load a file path or an inline base64 / data URI texture reference.
    pub fn load_reference(reference: &str) -> Result<Texture, String> {
        let reference = reference.trim();
        if reference.is_empty() {
            return Err("Texture reference is empty".to_string());
        }
        let bytes = reference_bytes(reference)?;
        Texture::from_bytes(&bytes, label_of(reference))
    }

    /// A missing, bad or unsupported texture shades with this magenta checker.
    pub fn placeholder() -> Texture {
        let mut rgb = Vec::with_capacity(64);
        for y in 0..8 {
            for x in 0..8 {
                let odd = (x / 2 + y / 2) % 2 == 1;
                rgb.push(if odd {
                    Vec3::new(0.95, 0.12, 0.95)
                } else {
                    Vec3::new(0.18, 0.02, 0.18)
                });
            }
        }
        Texture {
            width: 8,
            height: 8,
            rgb,
        }
    }

    fn texel(&self, x: i32, y: i32, wrap: WrapMode) -> Vec3 {
        let w = self.width as i32;
        let h = self.height as i32;
        let at = |value: i32, size: i32| match wrap {
            WrapMode::Repeat => value.rem_euclid(size),
            WrapMode::Clamp => value.clamp(0, size - 1),
            WrapMode::Mirror => {
                let period = size * 2;
                let m = value.rem_euclid(period);
                if m >= size { period - 1 - m } else { m }
            }
        };
        let x = at(x, w) as usize;
        let y = at(y, h) as usize;
        self.rgb[y * self.width as usize + x]
    }

    /// Bilinear sample with repeat wrapping.
    pub fn sample(&self, uv: Vec2) -> Vec3 {
        self.sample_wrapped(uv, Vec2::ONE, Vec2::ZERO, WrapMode::Repeat)
    }

    /// Bilinear sample with a wrap mode, tiling and offset.
    pub fn sample_wrapped(&self, uv: Vec2, tiling: Vec2, offset: Vec2, wrap: WrapMode) -> Vec3 {
        if self.width == 0 || self.height == 0 || self.rgb.is_empty() {
            return Vec3::ONE;
        }
        let coord = Vec2::new(uv.x * tiling.x + offset.x, uv.y * tiling.y + offset.y);
        let prepare = |value: f32| {
            let wrapped = match wrap {
                WrapMode::Repeat => value.rem_euclid(1.0),
                WrapMode::Clamp => value.clamp(0.0, 1.0),
                WrapMode::Mirror => {
                    let t = value.rem_euclid(2.0);
                    if t > 1.0 { 2.0 - t } else { t }
                }
            };
            wrapped
        };
        let u = prepare(coord.x) * self.width as f32 - 0.5;
        let v = prepare(coord.y) * self.height as f32 - 0.5;
        let x0 = u.floor() as i32;
        let y0 = v.floor() as i32;
        let tx = u - u.floor();
        let ty = v - v.floor();
        let top = self
            .texel(x0, y0, wrap)
            .lerp(self.texel(x0 + 1, y0, wrap), tx);
        let bottom = self
            .texel(x0, y0 + 1, wrap)
            .lerp(self.texel(x0 + 1, y0 + 1, wrap), tx);
        top.lerp(bottom, ty)
    }

    /// Decode a tangent-space normal map sample from an RGB lookup.
    pub fn normal_at(
        &self,
        uv: Vec2,
        tiling: Vec2,
        offset: Vec2,
        wrap: WrapMode,
        strength: f32,
    ) -> Vec3 {
        let encoded = self.sample_wrapped(uv, tiling, offset, wrap) * 2.0 - Vec3::ONE;
        Vec3::new(
            encoded.x * strength,
            encoded.y * strength,
            encoded.z.max(0.001),
        )
        .normalize_or(Vec3::Z)
    }

    /// The image as PNG bytes (for embedding in GLB and MaterialX exports).
    pub fn png_bytes(&self) -> Vec<u8> {
        let mut rgba = vec![255u8; self.rgb.len() * 4];
        for (index, color) in self.rgb.iter().enumerate() {
            rgba[index * 4] = (color.x.clamp(0.0, 1.0) * 255.0).round() as u8;
            rgba[index * 4 + 1] = (color.y.clamp(0.0, 1.0) * 255.0).round() as u8;
            rgba[index * 4 + 2] = (color.z.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        crate::png::encode(self.width, self.height, &rgba)
    }
}

fn label_of(reference: &str) -> &str {
    if reference.starts_with("data:")
        || reference.starts_with("base64:")
        || reference.starts_with("b64:")
    {
        "inline base64 image"
    } else {
        reference
    }
}

fn reference_bytes(reference: &str) -> Result<Vec<u8>, String> {
    if let Some(rest) = reference.strip_prefix("data:") {
        let Some((_, payload)) = rest.split_once(',') else {
            return Err("Texture data URI has no comma before its payload".to_string());
        };
        if !reference[..reference.len() - payload.len()].contains(";base64") {
            return Err("Texture data URI must be base64 encoded".to_string());
        }
        return decode_base64(payload.trim())
            .ok_or_else(|| "Texture data URI has invalid base64".to_string());
    }
    for prefix in ["base64:", "b64:"] {
        if let Some(payload) = reference.strip_prefix(prefix) {
            return decode_base64(payload.trim())
                .ok_or_else(|| "Texture base64 reference is invalid".to_string());
        }
    }
    // A long run of base64 characters with no path separator is an inline image.
    if reference.len() >= 64
        && !reference.contains('/')
        && !reference.contains('\\')
        && !reference.contains('.')
        && reference
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'=' || b == b'-' || b == b'_')
        && let Some(bytes) = decode_base64(reference)
    {
        return Ok(bytes);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = std::path::Path::new(reference);
        std::fs::read(path)
            .map_err(|error| format!("Texture '{reference}': could not read file: {error}"))
    }
    #[cfg(target_arch = "wasm32")]
    {
        Err(format!(
            "Texture '{reference}': file paths are not available in the browser build; use a data: URI or base64 reference"
        ))
    }
}

/// Check that a texture reference loads; returns the readable error when not.
pub fn validate_reference(reference: &str) -> Result<(), String> {
    Texture::load_reference(reference).map(|_| ())
}

/// Decode standard or URL-safe base64, with or without padding.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in text.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        let value = match byte {
            b'A'..=b'Z' => (byte - b'A') as u32,
            b'a'..=b'z' => (byte - b'a' + 26) as u32,
            b'0'..=b'9' => (byte - b'0' + 52) as u32,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => continue,
            _ => return None,
        };
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

/// Standard base64 encoding for embedding image bytes.
pub fn encode_base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let value = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((value >> 18) & 63) as usize] as char);
        out.push(TABLE[((value >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((value >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(value & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_by_two() -> Texture {
        Texture {
            width: 2,
            height: 2,
            rgb: vec![Vec3::X, Vec3::Z, Vec3::Z, Vec3::X],
        }
    }

    #[test]
    fn wrap_modes_sample_outside_the_unit_square() {
        let texture = two_by_two();
        let repeat = texture.sample_wrapped(
            Vec2::new(1.25, 0.25),
            Vec2::ONE,
            Vec2::ZERO,
            WrapMode::Repeat,
        );
        let inside = texture.sample_wrapped(
            Vec2::new(0.25, 0.25),
            Vec2::ONE,
            Vec2::ZERO,
            WrapMode::Repeat,
        );
        assert!(
            (repeat - inside).length() < 1e-5,
            "{repeat:?} vs {inside:?}"
        );
        let clamp =
            texture.sample_wrapped(Vec2::new(4.0, 0.25), Vec2::ONE, Vec2::ZERO, WrapMode::Clamp);
        let edge = texture.sample_wrapped(
            Vec2::new(0.75, 0.25),
            Vec2::ONE,
            Vec2::ZERO,
            WrapMode::Clamp,
        );
        assert!((clamp - edge).length() < 1e-5);
        // Mirror at 1.25 reflects to 0.75, the same edge texel as clamp.
        let mirror = texture.sample_wrapped(
            Vec2::new(1.25, 0.25),
            Vec2::ONE,
            Vec2::ZERO,
            WrapMode::Mirror,
        );
        assert!((mirror - edge).length() < 1e-5);
        let tiled = texture.sample_wrapped(
            Vec2::new(0.125, 0.25),
            Vec2::new(2.0, 1.0),
            Vec2::ZERO,
            WrapMode::Repeat,
        );
        assert!((tiled - inside).length() < 1e-5);
    }

    #[test]
    fn base64_round_trips_bytes() {
        let bytes = b"stream texture bytes \x00\xff";
        let text = encode_base64(bytes);
        assert_eq!(decode_base64(&text).as_deref(), Some(&bytes[..]));
    }
}
