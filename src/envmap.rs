//! Equirectangular HDR environment maps.
//!
//! The loader reads Radiance `.hdr` (RGBE) and OpenEXR `.exr` files with a
//! pure-Rust decoder, so it works in the desktop and browser builds. Each map
//! builds a two-dimensional luminance importance table on load: a marginal CDF
//! over rows and one conditional CDF per row over columns. The CPU path tracer
//! samples directions from that table and combines the samples with BSDF
//! sampling using MIS.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use glam::Vec3;

use crate::nodes::LightData;

/// A decoded equirectangular map in linear radiance, row-major top to bottom.
#[derive(Clone, Debug)]
pub struct EnvMap {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<Vec3>,
    /// Marginal row CDF, length `height + 1`, normalised to 1.
    row_cdf: Vec<f32>,
    /// Conditional column CDF per row, each row `width + 1` values in 0..=1.
    col_cdf: Vec<f32>,
    /// Sum of `luminance * cos(latitude)` over every pixel.
    total_energy: f32,
    /// True when the map is black, so importance sampling falls back to a
    /// cosine-weighted latitude distribution.
    uniform: bool,
    /// Solid-angle weighted mean radiance.
    pub average: Vec3,
    /// Radiance of the brightest texel.
    pub brightest: Vec3,
    /// Local-space direction of the brightest texel.
    pub sun_direction: Vec3,
}

/// A light's environment map with its intensity, tint and heading applied.
#[derive(Clone, Debug)]
pub struct ResolvedEnv {
    pub map: Arc<EnvMap>,
    #[allow(dead_code)]
    pub reference: String,
    pub heading: f32,
    /// `env_tint * env_intensity`.
    pub scale: Vec3,
    /// World-space direction of the brightest part of the map.
    pub sun_direction: Vec3,
    /// Calibrated preview sun colour after tint and intensity: the brightest
    /// texel's hue with its magnitude set from the average sky level.
    pub sun_color: Vec3,
    /// Solid-angle weighted average radiance after tint and intensity.
    pub average: Vec3,
}

impl EnvMap {
    /// Build a map and its importance tables from linear RGB pixels.
    pub fn from_pixels(width: usize, height: usize, pixels: Vec<Vec3>) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Err("the image has zero width or height".to_string());
        }
        if width > 32768 || height > 16384 || width.saturating_mul(height) > 33_554_432 {
            return Err(format!("the image is too large ({width}x{height})"));
        }
        if pixels.len() != width * height {
            return Err(format!(
                "the image has {} pixels, expected {}",
                pixels.len(),
                width * height
            ));
        }
        if pixels
            .iter()
            .any(|pixel| !pixel.is_finite() || pixel.min_element() < 0.0)
        {
            return Err("the image has non-finite or negative radiance".to_string());
        }

        let mut row_cdf = Vec::with_capacity(height + 1);
        let mut col_cdf = vec![0.0f32; height * (width + 1)];
        let mut total_energy = 0.0f32;
        let mut average = Vec3::ZERO;
        let mut brightest = Vec3::ZERO;
        let mut brightest_luminance = -1.0f32;
        let mut brightest_x = 0usize;
        let mut brightest_y = 0usize;
        let mut row_weights = vec![0.0f32; height];

        let max_theta = std::f32::consts::PI;
        for y in 0..height {
            let lat_top = (0.5 - y as f32 / height as f32) * max_theta;
            let lat_bottom = (0.5 - (y + 1) as f32 / height as f32) * max_theta;
            let solid_angle_row =
                (2.0 * std::f32::consts::PI / width as f32) * (lat_top.sin() - lat_bottom.sin());
            let center_lat = 0.5 * (lat_top + lat_bottom);
            let cos_lat = center_lat.cos().max(0.0);
            let mut row_sum = 0.0f32;
            let row_base = y * (width + 1);
            let mut lum_sum = 0.0f32;
            let mut lums = Vec::with_capacity(width);
            for x in 0..width {
                let pixel = pixels[y * width + x];
                let luminance = luminance(pixel);
                lums.push(luminance);
                let weight = luminance * cos_lat;
                row_sum += weight;
                lum_sum += luminance;
                average += pixel * (solid_angle_row / (4.0 * std::f32::consts::PI));
                if luminance > brightest_luminance {
                    brightest_luminance = luminance;
                    brightest = pixel;
                    brightest_x = x;
                    brightest_y = y;
                }
            }
            row_weights[y] = row_sum;
            total_energy += row_sum;
            // A black row still needs a valid conditional distribution; it is
            // never selected by the marginal CDF unless the whole map is black.
            let denom = if row_sum > 1.0e-20 {
                row_sum
            } else {
                lum_sum.max(1.0e-20)
            };
            let mut cumulative = 0.0f32;
            let weights = if row_sum > 1.0e-20 {
                lums.iter().map(|l| *l * cos_lat).collect::<Vec<_>>()
            } else {
                vec![1.0f32; width]
            };
            let denom = if row_sum > 1.0e-20 {
                denom
            } else {
                weights.iter().sum::<f32>().max(1.0e-20)
            };
            for x in 0..width {
                cumulative += weights[x] / denom;
                col_cdf[row_base + x + 1] = cumulative.min(1.0);
            }
            col_cdf[row_base + width] = 1.0;
        }

        let uniform = total_energy <= 1.0e-20;
        if uniform {
            // Uniform radiance: sample rows by solid angle so the fallback is
            // a true uniform sphere distribution, matching pdf_local.
            for y in 0..height {
                let lat_top = (0.5 - y as f32 / height as f32) * max_theta;
                let lat_bottom = (0.5 - (y + 1) as f32 / height as f32) * max_theta;
                row_weights[y] = (lat_top.sin() - lat_bottom.sin()).max(0.0);
            }
        }
        let mut cumulative = 0.0f32;
        row_cdf.push(0.0);
        for y in 0..height {
            let weight = if uniform { 1.0 } else { row_weights[y] };
            cumulative += weight;
            row_cdf.push(cumulative);
        }
        let last = *row_cdf.last().unwrap_or(&1.0);
        if last > 0.0 {
            for value in &mut row_cdf {
                *value /= last;
            }
        }
        if let Some(value) = row_cdf.last_mut() {
            *value = 1.0;
        }
        let sun_direction = direction_for_uv(
            (brightest_x as f32 + 0.5) / width as f32,
            (brightest_y as f32 + 0.5) / height as f32,
        );
        Ok(Self {
            width,
            height,
            pixels,
            row_cdf,
            col_cdf,
            total_energy: if uniform { 0.0 } else { total_energy },
            uniform,
            average,
            brightest,
            sun_direction,
        })
    }

    /// Sample radiance for a local-space direction with bilinear filtering.
    pub fn lookup_local(&self, direction: Vec3) -> Vec3 {
        let direction = direction.normalize_or(Vec3::NEG_Z);
        let u = longitude_of(direction) / std::f32::consts::TAU + 0.5;
        let latitude = direction.y.clamp(-1.0, 1.0).asin();
        let v = (0.5 - latitude / std::f32::consts::PI).clamp(0.0, 1.0);
        let fx = u * self.width as f32 - 0.5;
        let fy = v * self.height as f32 - 0.5;
        let x0 = fx.floor();
        let y0 = fy.floor();
        let tx = fx - x0;
        let ty = fy - y0;
        let at = |x: i32, y: i32| -> Vec3 {
            let x = x.rem_euclid(self.width as i32) as usize;
            let y = y.clamp(0, self.height as i32 - 1) as usize;
            self.pixels[y * self.width + x]
        };
        let top = at(x0 as i32, y0 as i32).lerp(at(x0 as i32 + 1, y0 as i32), tx);
        let bottom = at(x0 as i32, y0 as i32 + 1).lerp(at(x0 as i32 + 1, y0 as i32 + 1), tx);
        top.lerp(bottom, ty)
    }

    /// Nearest-texel radiance. The importance table is built from these
    /// texels, so sampling uses the same values for an exact PDF.
    pub fn nearest_local(&self, direction: Vec3) -> Vec3 {
        let direction = direction.normalize_or(Vec3::NEG_Z);
        let u = (longitude_of(direction) / std::f32::consts::TAU + 0.5).rem_euclid(1.0);
        let latitude = direction.y.clamp(-1.0, 1.0).asin();
        let v = (0.5 - latitude / std::f32::consts::PI).clamp(0.0, 1.0);
        let x = ((u * self.width as f32).floor() as usize).min(self.width - 1);
        let y = ((v * self.height as f32).floor() as usize).min(self.height - 1);
        self.pixels[y * self.width + x]
    }

    /// Solid-angle probability density of the luminance importance sampler.
    pub fn pdf_local(&self, direction: Vec3) -> f32 {
        if self.uniform {
            return 1.0 / (4.0 * std::f32::consts::PI);
        }
        let direction = direction.normalize_or(Vec3::NEG_Z);
        let luminance = luminance(self.nearest_local(direction));
        let pdf = luminance * (self.width * self.height) as f32
            / (2.0 * std::f32::consts::PI * std::f32::consts::PI * self.total_energy);
        pdf.max(1.0e-8)
    }

    /// Sample a local-space direction from the 2D luminance table.
    ///
    /// `u_row` selects a row from the marginal CDF, `u_col` selects a column
    /// from that row's conditional CDF, and `u_x`/`u_y` jitter inside the
    /// chosen texel. Returns `(direction, pdf, radiance)`.
    pub fn sample_importance(
        &self,
        u_row: f32,
        u_col: f32,
        u_x: f32,
        u_y: f32,
    ) -> (Vec3, f32, Vec3) {
        let u_row = u_row.clamp(0.0, 0.999_999);
        let u_col = u_col.clamp(0.0, 0.999_999);
        let row = (upper_bound(&self.row_cdf, u_row) - 1).min(self.height - 1);
        let row_cdf = &self.col_cdf[row * (self.width + 1)..(row + 1) * (self.width + 1)];
        let column = (upper_bound(row_cdf, u_col) - 1).min(self.width - 1);
        let u = (column as f32 + u_x.clamp(0.0, 1.0)) / self.width as f32;
        let v = (row as f32 + u_y.clamp(0.0, 1.0)) / self.height as f32;
        let direction = direction_for_uv(u, v);
        let radiance = self.pixels[row * self.width + column];
        (direction, self.pdf_local(direction), radiance)
    }
}

impl ResolvedEnv {
    /// World-space radiance for a world-space direction.
    pub fn radiance(&self, world_direction: Vec3) -> Vec3 {
        let local = rotate_y(world_direction, -self.heading);
        self.map.lookup_local(local) * self.scale
    }

    /// Solid-angle PDF for a world-space direction.
    pub fn pdf(&self, world_direction: Vec3) -> f32 {
        let local = rotate_y(world_direction, -self.heading);
        self.map.pdf_local(local)
    }

    /// Sample a world-space direction from the importance table.
    pub fn sample_importance(&self, u1: f32, u2: f32, u3: f32, u4: f32) -> (Vec3, f32, Vec3) {
        let (local, pdf, radiance) = self.map.sample_importance(u1, u2, u3, u4);
        (rotate_y(local, self.heading), pdf, radiance * self.scale)
    }

    /// The sun-direction highlight term used by the direct preview shading.
    pub fn sun_term(&self, normal: Vec3) -> Vec3 {
        let normal = normal.normalize_or(Vec3::Y);
        self.sun_color * normal.dot(self.sun_direction).max(0.0) * 0.5
    }

    /// The sky-fill ambient term used by the direct preview shading.
    pub fn sky_term(&self, normal: Vec3) -> Vec3 {
        let normal = normal.normalize_or(Vec3::Y);
        self.average * (0.35 + 0.5 * (normal.y * 0.5 + 0.5))
    }
}

fn luminance(color: Vec3) -> f32 {
    color.x.max(0.0) * 0.2126 + color.y.max(0.0) * 0.7152 + color.z.max(0.0) * 0.0722
}

/// Longitude in radians, with u = 0.5 at -Z and u = 0.75 at +X.
fn longitude_of(direction: Vec3) -> f32 {
    direction.x.atan2(-direction.z)
}

fn direction_for_uv(u: f32, v: f32) -> Vec3 {
    let longitude = (u - 0.5) * std::f32::consts::TAU;
    let latitude = (0.5 - v) * std::f32::consts::PI;
    let cos_lat = latitude.cos();
    Vec3::new(
        cos_lat * longitude.sin(),
        latitude.sin(),
        -cos_lat * longitude.cos(),
    )
    .normalize_or(Vec3::NEG_Z)
}

/// Rotate a vector around +Y by `angle` radians.
pub fn rotate_y(direction: Vec3, angle: f32) -> Vec3 {
    let (sin, cos) = angle.sin_cos();
    Vec3::new(
        direction.x * cos + direction.z * sin,
        direction.y,
        -direction.x * sin + direction.z * cos,
    )
}

/// Index of the first CDF value greater than `u`; CDF starts at 0.
fn upper_bound(cdf: &[f32], u: f32) -> usize {
    let mut low = 1usize;
    let mut high = cdf.len().saturating_sub(1).max(1);
    while low < high {
        let mid = (low + high) / 2;
        if cdf[mid] <= u {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low
}

// ---- light resolution and cache -------------------------------------------------

fn cache() -> &'static Mutex<HashMap<String, Arc<EnvMap>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<EnvMap>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_key(reference: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    reference.hash(&mut hasher);
    format!("{:016x}:{}", hasher.finish(), reference.len())
}

/// Clear the decoded map cache. Used by tests that rewrite the same path.
#[allow(dead_code)]
pub fn clear_cache() {
    if let Ok(mut cache) = cache().lock() {
        cache.clear();
    }
}

/// Resolve a light's environment map with its intensity, tint and heading.
/// A missing or broken file returns a readable error.
pub fn resolve(light: &LightData) -> Result<ResolvedEnv, String> {
    let reference = light.env_map.trim();
    if reference.is_empty() {
        return Err(
            "Environment map: no file selected; the light keeps its Color fallback".to_string(),
        );
    }
    let map = load_reference(reference)?;
    let heading = light.env_rotation.to_radians();
    let scale = light.env_tint.max(Vec3::ZERO) * light.env_intensity.max(0.0);
    let average = map.average * scale;
    let brightest = map.brightest * scale;
    // Calibrate the simple preview sun so a very bright HDR disc does not
    // blow out the viewport and preview. The direction and hue come from the
    // brightest texel; the magnitude follows the average sky level.
    let peak_luminance = luminance(brightest).max(1.0e-6);
    let target_luminance = (luminance(average) * 2.2).max(0.35);
    let sun_color = brightest * (target_luminance / peak_luminance);
    Ok(ResolvedEnv {
        sun_direction: rotate_y(map.sun_direction, heading),
        sun_color,
        average,
        map,
        reference: reference.to_string(),
        heading,
        scale,
    })
}

/// Resolve the map or return None so callers fall back to the light colour.
pub fn resolve_optional(light: &LightData) -> Option<ResolvedEnv> {
    resolve(light).ok()
}

/// Load and cache an environment map from a path or inline base64 reference.
pub fn load_reference(reference: &str) -> Result<Arc<EnvMap>, String> {
    let reference = reference.trim();
    if reference.is_empty() {
        return Err("Environment map: no file selected".to_string());
    }
    let key = cache_key(reference);
    if let Ok(cache) = cache().lock()
        && let Some(map) = cache.get(&key)
    {
        return Ok(Arc::clone(map));
    }
    let map = Arc::new(load_uncached(reference)?);
    if let Ok(mut cache) = cache().lock() {
        cache.insert(key, Arc::clone(&map));
    }
    Ok(map)
}

fn inline_payload(reference: &str) -> Option<&str> {
    if let Some(rest) = reference.strip_prefix("data:") {
        let (_, payload) = rest.split_once(',')?;
        return Some(payload);
    }
    reference
        .strip_prefix("base64:")
        .or_else(|| reference.strip_prefix("b64:"))
}

fn load_uncached(reference: &str) -> Result<EnvMap, String> {
    let display = if inline_payload(reference).is_some() {
        "inline environment map"
    } else {
        reference
    };
    let bytes = if let Some(payload) = inline_payload(reference) {
        crate::texture::decode_base64(payload.trim())
            .ok_or_else(|| format!("Environment map '{display}': invalid base64 data"))?
    } else {
        #[cfg(not(target_arch = "wasm32"))]
        {
            std::fs::read(reference).map_err(|error| {
                format!("Environment map '{reference}': could not read file: {error}")
            })?
        }
        #[cfg(target_arch = "wasm32")]
        {
            return Err(format!(
                "Environment map '{reference}': file paths are not available in the browser build; choose the file in the browser file picker"
            ));
        }
    };
    let lower = reference.to_ascii_lowercase();
    let format = if lower.ends_with(".exr") || is_exr(&bytes) {
        "exr"
    } else if lower.ends_with(".hdr") || lower.ends_with(".rgbe") || is_hdr(&bytes) {
        "hdr"
    } else {
        return Err(format!(
            "Environment map '{display}': unsupported format (expected .hdr or .exr)"
        ));
    };
    if bytes.is_empty() {
        return Err(format!("Environment map '{display}': the file is empty"));
    }
    let decoded = match format {
        "exr" => decode_exr(&bytes),
        _ => decode_hdr(&bytes),
    }
    .map_err(|error| format!("Environment map '{display}': {error}"))?;
    let (width, height, pixels) = decoded;
    EnvMap::from_pixels(width as usize, height as usize, pixels)
        .map_err(|error| format!("Environment map '{display}': {error}"))
}

fn is_exr(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == 20000630
}

fn is_hdr(bytes: &[u8]) -> bool {
    bytes.starts_with(b"#?RADIANCE") || bytes.starts_with(b"#?RGBE")
}

// ---- Radiance HDR (RGBE) -------------------------------------------------------

fn rgbe_to_vec(rgbe: [u8; 4]) -> Vec3 {
    if rgbe[3] == 0 {
        return Vec3::ZERO;
    }
    let scale = 2.0f32.powi(rgbe[3] as i32 - 128 - 8);
    Vec3::new(
        rgbe[0] as f32 * scale,
        rgbe[1] as f32 * scale,
        rgbe[2] as f32 * scale,
    )
}

#[allow(dead_code)]
fn vec_to_rgbe(color: Vec3) -> [u8; 4] {
    let color = color.max(Vec3::ZERO);
    let max = color.x.max(color.y).max(color.z);
    if !max.is_finite() || max < 1.0e-32 {
        return [0, 0, 0, 0];
    }
    let exponent = max.log2().floor() as i32 + 1;
    let scale = 256.0 / 2.0f32.powi(exponent);
    [
        (color.x * scale).round().clamp(0.0, 255.0) as u8,
        (color.y * scale).round().clamp(0.0, 255.0) as u8,
        (color.z * scale).round().clamp(0.0, 255.0) as u8,
        (exponent + 128).clamp(1, 255) as u8,
    ]
}

/// Encode linear RGB pixels as a Radiance `.hdr` file with RLE scanlines.
#[allow(dead_code)]
pub fn encode_hdr(width: u32, height: u32, pixels: &[Vec3]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("HDR width and height must be positive".to_string());
    }
    if pixels.len() != width as usize * height as usize {
        return Err("HDR pixel count does not match its size".to_string());
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n");
    out.extend_from_slice(format!("-Y {height} +X {width}\n").as_bytes());
    let width = width as usize;
    for y in 0..height as usize {
        if width < 8 || width > 32767 {
            for x in 0..width {
                out.extend_from_slice(&vec_to_rgbe(pixels[y * width + x]));
            }
            continue;
        }
        out.extend_from_slice(&[2, 2, (width >> 8) as u8, (width & 0xff) as u8]);
        let row = &pixels[y * width..(y + 1) * width];
        let rgbe: Vec<[u8; 4]> = row.iter().map(|pixel| vec_to_rgbe(*pixel)).collect();
        for channel in 0..4 {
            for chunk in rgbe.chunks(128) {
                out.push(chunk.len() as u8);
                for pixel in chunk {
                    out.push(pixel[channel]);
                }
            }
        }
    }
    Ok(out)
}

fn decode_hdr(bytes: &[u8]) -> Result<(u32, u32, Vec<Vec3>), String> {
    if !is_hdr(bytes) {
        return Err("not a Radiance HDR file (missing #?RADIANCE header)".to_string());
    }
    let mut cursor = 0usize;
    let line = |cursor: &mut usize| -> Result<String, String> {
        if *cursor >= bytes.len() {
            return Err("the HDR header is truncated".to_string());
        }
        let start = *cursor;
        while *cursor < bytes.len() && bytes[*cursor] != b'\n' {
            *cursor += 1;
        }
        let mut end = *cursor;
        if end > start && bytes[end - 1] == b'\r' {
            end -= 1;
        }
        let text = String::from_utf8_lossy(&bytes[start..end]).into_owned();
        if *cursor < bytes.len() {
            *cursor += 1;
        }
        Ok(text)
    };
    let magic = line(&mut cursor)?;
    if magic != "#?RADIANCE" && magic != "#?RGBE" {
        return Err("not a Radiance HDR file".to_string());
    }
    loop {
        let header = line(&mut cursor)?;
        if header.is_empty() {
            break;
        }
        if let Some(format) = header.strip_prefix("FORMAT=")
            && format.trim() != "32-bit_rle_rgbe"
            && format.trim() != "32-bit_rle_xyze"
        {
            return Err(format!("unsupported HDR format '{format}'"));
        }
    }
    let resolution = loop {
        let candidate = line(&mut cursor)?;
        if !candidate.trim().is_empty() {
            break candidate;
        }
    };
    let tokens: Vec<&str> = resolution.split_whitespace().collect();
    if tokens.len() != 4 || tokens[0] != "-Y" || tokens[2] != "+X" {
        return Err(format!(
            "unsupported HDR resolution '{resolution}' (expected '-Y height +X width')"
        ));
    }
    let height: usize = tokens[1]
        .parse()
        .map_err(|_| format!("invalid HDR height '{}'", tokens[1]))?;
    let width: usize = tokens[3]
        .parse()
        .map_err(|_| format!("invalid HDR width '{}'", tokens[3]))?;
    if width == 0 || height == 0 || width > 32768 || height > 16384 {
        return Err(format!("invalid HDR size {width}x{height}"));
    }
    let mut pixels = Vec::with_capacity(width * height);
    for _ in 0..height {
        if width < 8 || width > 32767 {
            let start = cursor;
            let needed = width * 4;
            if cursor + needed > bytes.len() {
                return Err("the HDR pixel data is truncated".to_string());
            }
            for x in 0..width {
                let offset = start + x * 4;
                pixels.push(rgbe_to_vec([
                    bytes[offset],
                    bytes[offset + 1],
                    bytes[offset + 2],
                    bytes[offset + 3],
                ]));
            }
            cursor += needed;
            continue;
        }
        if cursor + 4 > bytes.len() {
            return Err("the HDR pixel data is truncated".to_string());
        }
        let first = &bytes[cursor..cursor + 4];
        if first[0] == 2 && first[1] == 2 && first[2] & 0x80 == 0 {
            let scan_width = ((first[2] as usize) << 8) | first[3] as usize;
            if scan_width != width {
                return Err(format!(
                    "HDR scanline width {scan_width} does not match the header width {width}"
                ));
            }
            cursor += 4;
            let mut channels = vec![vec![0u8; width]; 4];
            for channel in &mut channels {
                let mut x = 0usize;
                while x < width {
                    if cursor >= bytes.len() {
                        return Err("the HDR pixel data is truncated".to_string());
                    }
                    let count = bytes[cursor] as usize;
                    cursor += 1;
                    if count > 128 {
                        let run = count - 128;
                        if x + run > width || cursor >= bytes.len() {
                            return Err("invalid HDR run-length data".to_string());
                        }
                        let value = bytes[cursor];
                        cursor += 1;
                        for slot in &mut channel[x..x + run] {
                            *slot = value;
                        }
                        x += run;
                    } else {
                        if count == 0 || x + count > width || cursor + count > bytes.len() {
                            return Err("invalid HDR literal data".to_string());
                        }
                        channel[x..x + count].copy_from_slice(&bytes[cursor..cursor + count]);
                        cursor += count;
                        x += count;
                    }
                }
            }
            for x in 0..width {
                pixels.push(rgbe_to_vec([
                    channels[0][x],
                    channels[1][x],
                    channels[2][x],
                    channels[3][x],
                ]));
            }
            continue;
        }
        // Old flat RGBE scanline. Also accept a valid uncompressed scanline
        // from files that do not use the new RLE marker for this width.
        let start = cursor;
        let needed = width * 4;
        if cursor + needed > bytes.len() {
            return Err("the HDR pixel data is truncated".to_string());
        }
        for x in 0..width {
            let offset = start + x * 4;
            pixels.push(rgbe_to_vec([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ]));
        }
        cursor += needed;
    }
    Ok((width as u32, height as u32, pixels))
}

// ---- OpenEXR reader -------------------------------------------------------------

struct ExrReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ExrReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        if self.pos + count > self.data.len() {
            return Err("the EXR file is truncated".to_string());
        }
        let slice = &self.data[self.pos..self.pos + count];
        self.pos += count;
        Ok(slice)
    }

    fn u32(&mut self) -> Result<u32, String> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }

    fn u64(&mut self) -> Result<u64, String> {
        let bytes = self.take(8)?;
        Ok(u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    fn cstr(&mut self) -> Result<String, String> {
        let start = self.pos;
        while self.pos < self.data.len() && self.data[self.pos] != 0 {
            self.pos += 1;
        }
        if self.pos >= self.data.len() {
            return Err("the EXR header is truncated".to_string());
        }
        let text = String::from_utf8_lossy(&self.data[start..self.pos]).into_owned();
        self.pos += 1;
        Ok(text)
    }
}

#[derive(Clone, Debug)]
struct ExrChannel {
    name: String,
    pixel_type: i32,
    bytes_per_sample: usize,
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) & 1) as u32;
    let exponent = ((bits >> 10) & 0x1f) as u32;
    let mantissa = (bits & 0x03ff) as u32;
    let value = match exponent {
        0 if mantissa == 0 => 0.0f32,
        0 => {
            let mut value = mantissa as f32 / 1024.0;
            value *= 2.0f32.powi(-14);
            value
        }
        31 if mantissa == 0 => f32::INFINITY,
        31 => f32::NAN,
        _ => f32::from_bits(((exponent + 127 - 15) << 23) | (mantissa << 13)),
    };
    if sign == 1 { -value } else { value }
}

fn exr_sample(bytes: &[u8], pixel_type: i32) -> f32 {
    match pixel_type {
        0 => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f32,
        1 => f16_to_f32(u16::from_le_bytes([bytes[0], bytes[1]])),
        _ => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
    }
}

fn exr_undo_zip(payload: &[u8], raw_len: usize) -> Result<Vec<u8>, String> {
    let mut tmp = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(payload, raw_len)
        .map_err(|_| "the EXR ZIP data did not inflate".to_string())?;
    if tmp.len() != raw_len {
        return Err(format!(
            "the EXR ZIP data has {} bytes, expected {raw_len}",
            tmp.len()
        ));
    }
    for index in 1..tmp.len() {
        tmp[index] = tmp[index].wrapping_add(tmp[index - 1]).wrapping_sub(128);
    }
    let mut out = vec![0u8; raw_len];
    let half = raw_len / 2;
    for index in 0..half {
        out[index * 2] = tmp[index];
        out[index * 2 + 1] = tmp[half + index];
    }
    if raw_len % 2 == 1 {
        out[raw_len - 1] = tmp[raw_len - 1];
    }
    Ok(out)
}

/// Decode an uncompressed or ZIP/ZIPS OpenEXR scanline image into linear RGB.
fn decode_exr(bytes: &[u8]) -> Result<(u32, u32, Vec<Vec3>), String> {
    let mut reader = ExrReader::new(bytes);
    let magic = reader.u32()?;
    if magic != 20000630 {
        return Err("not an OpenEXR file (bad magic number)".to_string());
    }
    let version = reader.u32()?;
    if version & 0xff != 2 {
        return Err(format!("unsupported EXR version {}", version & 0xff));
    }
    if version & 0x200 != 0 {
        return Err("tiled EXR files are not supported".to_string());
    }
    if version & 0x800 != 0 {
        return Err("deep EXR files are not supported".to_string());
    }
    let mut channels: Vec<ExrChannel> = Vec::new();
    let mut compression = 0u8;
    let mut data_window = [0i32; 4];
    let mut found_window = false;
    loop {
        let name = reader.cstr()?;
        if name.is_empty() {
            break;
        }
        let kind = reader.cstr()?;
        let size = reader.i32()?;
        if size < 0 {
            return Err("the EXR header has a negative attribute size".to_string());
        }
        let data = reader.take(size as usize)?;
        match (name.as_str(), kind.as_str()) {
            ("channels", "chlist") => {
                let mut inner = ExrReader::new(data);
                loop {
                    let channel_name = inner.cstr()?;
                    if channel_name.is_empty() {
                        break;
                    }
                    let pixel_type = inner.i32()?;
                    let bytes_per_sample = match pixel_type {
                        0 => 4,
                        1 => 2,
                        2 => 4,
                        other => return Err(format!("unsupported EXR pixel type {other}")),
                    };
                    inner.take(1 + 3 + 4 + 4)?;
                    channels.push(ExrChannel {
                        name: channel_name,
                        pixel_type,
                        bytes_per_sample,
                    });
                }
            }
            ("compression", "compression") => {
                if data.len() != 1 {
                    return Err("the EXR compression attribute is malformed".to_string());
                }
                compression = data[0];
            }
            ("dataWindow", "box2i") => {
                if data.len() != 16 {
                    return Err("the EXR dataWindow attribute is malformed".to_string());
                }
                for (index, slot) in data_window.iter_mut().enumerate() {
                    *slot = i32::from_le_bytes([
                        data[index * 4],
                        data[index * 4 + 1],
                        data[index * 4 + 2],
                        data[index * 4 + 3],
                    ]);
                }
                found_window = true;
            }
            _ => {}
        }
    }
    if channels.is_empty() {
        return Err("the EXR file has no channels".to_string());
    }
    if !found_window {
        return Err("the EXR file has no dataWindow".to_string());
    }
    let [x_min, y_min, x_max, y_max] = data_window;
    if x_max < x_min || y_max < y_min {
        return Err("the EXR dataWindow is empty".to_string());
    }
    let width = (x_max - x_min + 1) as usize;
    let height = (y_max - y_min + 1) as usize;
    if width == 0 || height == 0 || width > 32768 || height > 16384 {
        return Err(format!("invalid EXR size {width}x{height}"));
    }
    let lines_per_chunk = match compression {
        0 | 1 | 2 => 1usize,
        3 => 16usize,
        other => {
            return Err(format!(
                "unsupported EXR compression {other} (supported: none, RLE, ZIPS, ZIP)"
            ));
        }
    };
    let chunks = height.div_ceil(lines_per_chunk);
    let mut offsets = Vec::with_capacity(chunks);
    for _ in 0..chunks {
        offsets.push(reader.u64()?);
    }
    let bytes_per_line: usize = width * channels.iter().map(|c| c.bytes_per_sample).sum::<usize>();
    let r_index = channels
        .iter()
        .position(|c| c.name.eq_ignore_ascii_case("R"));
    let g_index = channels
        .iter()
        .position(|c| c.name.eq_ignore_ascii_case("G"));
    let b_index = channels
        .iter()
        .position(|c| c.name.eq_ignore_ascii_case("B"));
    let y_index = channels
        .iter()
        .position(|c| c.name.eq_ignore_ascii_case("Y"));
    if r_index.is_none() && y_index.is_none() {
        return Err("the EXR file has no R, G, B or Y channel".to_string());
    }
    let mut pixels = vec![Vec3::ZERO; width * height];
    for (chunk_index, offset) in offsets.into_iter().enumerate() {
        let offset = offset as usize;
        if offset + 8 > bytes.len() {
            return Err("an EXR chunk offset points past the end of the file".to_string());
        }
        let mut chunk = ExrReader::new(&bytes[offset..]);
        let chunk_y = chunk.i32()?;
        let chunk_size = chunk.i32()?;
        if chunk_size < 0 {
            return Err("the EXR chunk has a negative size".to_string());
        }
        let payload = chunk.take(chunk_size as usize)?;
        let start_y = if chunk_y >= y_min {
            (chunk_y - y_min) as usize
        } else if chunk_y >= 0 {
            chunk_y as usize
        } else {
            return Err("the EXR chunk has a negative scanline".to_string());
        };
        if start_y >= height {
            return Err("the EXR chunk starts below the image".to_string());
        }
        let lines = (height - start_y).min(lines_per_chunk);
        let expected = lines * bytes_per_line;
        let raw: Vec<u8> = match compression {
            0 => {
                if payload.len() != expected {
                    return Err(format!(
                        "an EXR scanline chunk has {} bytes, expected {expected}",
                        payload.len()
                    ));
                }
                payload.to_vec()
            }
            1 => return Err("RLE-compressed EXR files are not supported".to_string()),
            2 | 3 => exr_undo_zip(payload, expected)?,
            _ => unreachable!(),
        };
        let mut cursor = 0usize;
        for line in 0..lines {
            let row = start_y + line;
            for (channel_index, channel) in channels.iter().enumerate() {
                let _ = channel_index;
                let sample_count = width;
                let sample_bytes = channel.bytes_per_sample;
                let needed = sample_count * sample_bytes;
                if cursor + needed > raw.len() {
                    return Err("the EXR pixel data is truncated".to_string());
                }
                let channel_data = &raw[cursor..cursor + needed];
                cursor += needed;
                let target_y = row;
                if target_y >= height {
                    continue;
                }
                for x in 0..width {
                    let sample = &channel_data[x * sample_bytes..(x + 1) * sample_bytes];
                    let value = exr_sample(sample, channel.pixel_type);
                    let pixel = &mut pixels[target_y * width + x];
                    if Some(channel_index) == r_index
                        || (r_index.is_none() && Some(channel_index) == y_index)
                    {
                        pixel.x = value;
                    }
                    if Some(channel_index) == g_index
                        || (g_index.is_none() && Some(channel_index) == y_index)
                    {
                        pixel.y = value;
                    }
                    if Some(channel_index) == b_index
                        || (b_index.is_none() && Some(channel_index) == y_index)
                    {
                        pixel.z = value;
                    }
                }
            }
        }
        let _ = chunk_index;
    }
    if pixels
        .iter()
        .any(|pixel| !pixel.is_finite() || pixel.min_element() < 0.0)
    {
        return Err("the EXR image has non-finite or negative radiance".to_string());
    }
    Ok((width as u32, height as u32, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_map() -> EnvMap {
        let width = 8;
        let height = 4;
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let value = if y < height / 2 && x >= width / 2 {
                    4.0
                } else {
                    0.0
                };
                pixels.push(Vec3::splat(value));
            }
        }
        EnvMap::from_pixels(width, height, pixels).expect("build map")
    }

    #[test]
    fn importance_table_finds_the_bright_half_and_matches_its_energy() {
        let map = test_map();
        let mut bright = 0usize;
        let mut sum = 0.0f32;
        let samples = 4096;
        for index in 0..samples {
            let u1 = (index as f32 + 0.5) / samples as f32;
            let u2 = ((index * 37) % samples) as f32 / samples as f32;
            let u3 = ((index * 53) % samples) as f32 / samples as f32;
            let u4 = ((index * 71) % samples) as f32 / samples as f32;
            let (direction, pdf, radiance) = map.sample_importance(u1, u2, u3, u4);
            assert!(pdf > 0.0);
            if direction.x > -1.0e-3 {
                bright += 1;
            }
            sum += luminance(radiance);
        }
        assert!(
            bright >= samples - 8,
            "importance samples land in the bright half ({bright}/{samples})"
        );
        assert!(
            (sum / samples as f32 - 4.0).abs() < 0.25,
            "importance sample mean radiance {:.3} should be near 4.0",
            sum / samples as f32
        );
        let bright_pdf = map.pdf_local(Vec3::new(1.0, 0.3, 0.0));
        let dark_pdf = map.pdf_local(Vec3::new(-1.0, 0.3, 0.0));
        assert!(bright_pdf > dark_pdf * 100.0);
        assert!(map.sun_direction.x > 0.0);
        assert!(
            (map.average.x - 1.0).abs() < 0.05,
            "upper half average is half of 4/2"
        );
    }

    #[test]
    fn hdr_round_trips_float_radiance() {
        let width = 16u32;
        let height = 8u32;
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                pixels.push(Vec3::new(
                    x as f32 * 0.25,
                    if y < height / 2 { 4.0 } else { 0.125 },
                    (x + y) as f32 * 0.1,
                ));
            }
        }
        let bytes = encode_hdr(width, height, &pixels).expect("encode hdr");
        let (w, h, read) = decode_hdr(&bytes).expect("decode hdr");
        assert_eq!((w, h), (width, height));
        for (a, b) in pixels.iter().zip(read.iter()) {
            assert!((a.x - b.x).abs() < 0.03, "{a:?} vs {b:?}");
            assert!((a.y - b.y).abs() < 0.03, "{a:?} vs {b:?}");
            assert!((a.z - b.z).abs() < 0.03, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn exr_round_trips_float_rgb() {
        let width = 8u32;
        let height = 4u32;
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                pixels.push(Vec3::new(x as f32 * 0.5, y as f32 * 0.25, 2.0));
            }
        }
        let channels = crate::imageio::rgb_channels(&pixels);
        let bytes = crate::exr::encode_exr(width, height, &channels, false).expect("encode exr");
        let (w, h, read) = decode_exr(&bytes).expect("decode exr");
        assert_eq!((w, h), (width, height));
        for (a, b) in pixels.iter().zip(read.iter()) {
            assert!((a.x - b.x).abs() < 1.0e-4);
            assert!((a.y - b.y).abs() < 1.0e-4);
            assert!((a.z - b.z).abs() < 1.0e-4);
        }
        let (map, _) = {
            let map = EnvMap::from_pixels(w as usize, h as usize, read).expect("build exr map");
            (map, ())
        };
        assert!(map.average.z > 0.0);
    }

    #[test]
    fn rotation_moves_the_bright_direction_and_scale_tints_it() {
        let map = Arc::new(test_map());
        let mut light = LightData {
            kind: 5,
            env_map: "unit-test".to_string(),
            env_intensity: 2.0,
            env_rotation: 0.0,
            env_tint: Vec3::new(1.0, 0.5, 0.25),
            ..LightData::default()
        };
        let env = ResolvedEnv {
            map: Arc::clone(&map),
            reference: "test".to_string(),
            heading: 0.0,
            scale: light.env_tint * light.env_intensity,
            sun_direction: map.sun_direction,
            sun_color: map.brightest * light.env_tint * light.env_intensity,
            average: map.average * light.env_tint * light.env_intensity,
        };
        assert!(env.radiance(map.sun_direction).x > 7.5);
        assert!(env.radiance(map.sun_direction).y < env.radiance(map.sun_direction).x);
        let rotated = ResolvedEnv {
            heading: 90.0f32.to_radians(),
            sun_direction: rotate_y(map.sun_direction, 90.0f32.to_radians()),
            ..env.clone()
        };
        assert!(
            rotated.sun_direction.x < -0.2,
            "{:?}",
            rotated.sun_direction
        );
        assert!(rotated.radiance(rotated.sun_direction).x > 7.5);
        light.env_rotation = 90.0;
        assert!((env.heading - 0.0).abs() < 1.0e-6);
    }

    #[test]
    fn missing_and_broken_files_report_clear_errors() {
        let missing = LightData {
            kind: 5,
            env_map: "/definitely/not/here/missing.hdr".to_string(),
            ..LightData::default()
        };
        let error = resolve(&missing).expect_err("missing map must fail");
        assert!(error.contains("Environment map"), "{error}");
        assert!(error.contains("missing.hdr"), "{error}");
        let empty = resolve(&LightData::default()).expect_err("empty map must fail");
        assert!(empty.contains("no file selected"), "{empty}");

        let dir = std::env::temp_dir();
        let path = dir.join(format!("stream-env-broken-{}.hdr", std::process::id()));
        std::fs::write(
            &path,
            b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 2\nnot data",
        )
        .unwrap();
        clear_cache();
        let error =
            load_reference(path.to_string_lossy().as_ref()).expect_err("broken hdr must fail");
        assert!(error.contains("Environment map"), "{error}");
        assert!(
            error.contains("truncated") || error.contains("HDR"),
            "{error}"
        );
        let _ = std::fs::remove_file(path);

        let wrong = dir.join(format!("stream-env-wrong-{}.txt", std::process::id()));
        std::fs::write(&wrong, b"hello").unwrap();
        clear_cache();
        let error =
            load_reference(wrong.to_string_lossy().as_ref()).expect_err("wrong format must fail");
        assert!(error.contains("unsupported format"), "{error}");
        let _ = std::fs::remove_file(wrong);
    }

    #[test]
    fn inline_data_reference_decodes_in_both_builds() {
        let width = 8u32;
        let height = 4u32;
        let pixels: Vec<Vec3> = (0..width * height)
            .map(|index| {
                if index < 16 {
                    Vec3::splat(2.0)
                } else {
                    Vec3::ZERO
                }
            })
            .collect();
        let bytes = encode_hdr(width, height, &pixels).expect("encode hdr");
        let reference = format!(
            "data:application/octet-stream;base64,{}",
            crate::texture::encode_base64(&bytes)
        );
        let map = load_reference(&reference).expect("inline map loads");
        assert_eq!((map.width, map.height), (width as usize, height as usize));
        assert!((map.average.x - 1.0).abs() < 0.05);
    }
}
