//! PNG, JPEG and EXR helpers for render output.

use glam::Vec3;

/// Write an 8-bit RGBA PNG.
#[allow(dead_code)]
pub fn write_png(
    path: &std::path::Path,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(), String> {
    crate::png::write(path, width, height, rgba).map_err(|error| error.to_string())
}

/// Write an 8-bit JPEG with the given quality (1..=100).
pub fn encode_jpeg(width: u32, height: u32, rgb: &[u8], quality: u8) -> Result<Vec<u8>, String> {
    let quality = quality.clamp(1, 100);
    let mut buffer = Vec::new();
    let image = image::RgbImage::from_raw(width, height, rgb.to_vec())
        .ok_or_else(|| "JPEG input is the wrong size".to_string())?;
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buffer, quality);
    encoder
        .encode_image(&image)
        .map_err(|error| error.to_string())?;
    Ok(buffer)
}

/// Write an 8-bit JPEG with the given quality (1..=100).
pub fn write_jpeg(
    path: &std::path::Path,
    width: u32,
    height: u32,
    rgb: &[u8],
    quality: u8,
) -> Result<(), String> {
    let buffer = encode_jpeg(width, height, rgb, quality)?;
    std::fs::write(path, buffer).map_err(|error| error.to_string())
}

/// Split linear RGB samples into R, G and B channels.
pub fn rgb_channels(rgb: &[Vec3]) -> Vec<crate::exr::ExrChannel> {
    use crate::exr::ExrChannel;
    let mut out = [
        ExrChannel {
            name: "R".to_string(),
            data: Vec::with_capacity(rgb.len()),
        },
        ExrChannel {
            name: "G".to_string(),
            data: Vec::with_capacity(rgb.len()),
        },
        ExrChannel {
            name: "B".to_string(),
            data: Vec::with_capacity(rgb.len()),
        },
    ];
    for pixel in rgb {
        out[0].data.push(pixel.x);
        out[1].data.push(pixel.y);
        out[2].data.push(pixel.z);
    }
    out.into_iter().collect()
}

/// Write an RGB EXR from linear float colour. `half` selects 16-bit half,
/// otherwise 32-bit float. This writer is pure Rust and works in the browser.
pub fn write_exr_precision(
    path: &std::path::Path,
    width: u32,
    height: u32,
    rgb: &[Vec3],
    half: bool,
) -> Result<(), String> {
    let channels = rgb_channels(rgb);
    crate::exr::write_exr(path, width, height, &channels, half)
}

/// Write a half-float RGB EXR from linear float colour.
#[allow(dead_code)]
pub fn write_exr(
    path: &std::path::Path,
    width: u32,
    height: u32,
    rgb: &[Vec3],
) -> Result<(), String> {
    write_exr_precision(path, width, height, rgb, true)
}

/// Read a PNG into RGBA8.
#[allow(dead_code)]
pub fn read_png(path: &std::path::Path) -> Result<crate::png::Decoded, String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    crate::png::decode(&bytes)
}

/// Read a JPEG into RGB8.
#[allow(dead_code)]
pub fn read_jpeg(path: &std::path::Path) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let image = image::load_from_memory(&bytes).map_err(|error| error.to_string())?;
    let rgb = image.to_rgb8();
    Ok((rgb.width(), rgb.height(), rgb.into_raw()))
}

/// Read an EXR into RGB f32.
#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
pub fn read_exr(path: &std::path::Path) -> Result<(u32, u32, Vec<[f32; 3]>), String> {
    use exr::prelude::*;
    let image = read_first_rgba_layer_from_file(
        path,
        |resolution, _| {
            let empty_line = vec![[0.0f32, 0.0, 0.0, 1.0]; resolution.width()];
            vec![empty_line; resolution.height()]
        },
        |pixels, position, (r, g, b, _a): (f32, f32, f32, f32)| {
            pixels[position.y()][position.x()] = [r, g, b, 1.0];
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let width = image.layer_data.size.x() as u32;
    let height = image.layer_data.size.y() as u32;
    let mut out = Vec::with_capacity((width * height) as usize);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let pixel = image.layer_data.channel_data.pixels[y][x];
            out.push([pixel[0], pixel[1], pixel[2]]);
        }
    }
    Ok((width, height, out))
}

/// EXR input needs the native EXR crate.
#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
pub fn read_exr(_path: &std::path::Path) -> Result<(u32, u32, Vec<[f32; 3]>), String> {
    Err("EXR is not available in the browser build".to_string())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn exr_round_trips_floats() {
        let width = 4;
        let height = 3;
        let mut pixels = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                pixels.push(Vec3::new(x as f32 * 0.25, y as f32 * 0.3, 0.7));
            }
        }
        let path = std::env::temp_dir().join("stream-test.exr");
        write_exr(&path, width as u32, height as u32, &pixels).expect("write exr");
        let (w, h, read) = read_exr(&path).expect("read exr");
        assert_eq!(w, width as u32);
        assert_eq!(h, height as u32);
        for (a, b) in pixels.iter().zip(read.iter()) {
            assert!((a.x - b[0]).abs() < 1e-3);
            assert!((a.y - b[1]).abs() < 1e-3);
            assert!((a.z - b[2]).abs() < 1e-3);
        }
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn png_round_trips_within_tolerance() {
        let width = 4;
        let height = 3;
        let mut rgba = vec![0u8; width * height * 4];
        for (index, value) in rgba.iter_mut().enumerate() {
            *value = (index * 37 % 256) as u8;
        }
        let path = std::env::temp_dir().join("stream-test.png");
        write_png(&path, width as u32, height as u32, &rgba).expect("write png");
        let decoded = read_png(&path).expect("read png");
        assert_eq!(decoded.width, width as u32);
        assert_eq!(decoded.height, height as u32);
        for (a, b) in rgba.iter().zip(decoded.rgba.iter()) {
            let diff = (*a as i32 - *b as i32).abs() as f32;
            assert!(diff <= 1.0, "png channel changed by {diff}");
        }
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn jpeg_round_trips_loosely() {
        let width = 8;
        let height = 6;
        let mut rgb = vec![0u8; width * height * 3];
        for (index, value) in rgb.iter_mut().enumerate() {
            *value = (index * 19 % 256) as u8;
        }
        let path = std::env::temp_dir().join("stream-test.jpg");
        write_jpeg(&path, width as u32, height as u32, &rgb, 90).expect("write jpeg");
        let (w, h, read) = read_jpeg(&path).expect("read jpeg");
        assert_eq!(w, width as u32);
        assert_eq!(h, height as u32);
        let mut total = 0.0f32;
        for (a, b) in rgb.iter().zip(read.iter()) {
            total += (*a as i32 - *b as i32).abs() as f32;
        }
        let mean = total / rgb.len() as f32;
        assert!(mean < 12.0, "jpeg mean error {mean}");
        let _ = std::fs::remove_file(path);
    }
}
