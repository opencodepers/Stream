//! The Stream mark and application icon.
//!
//! One hexagon-and-play glyph is shared by the in-app title bar, the window
//! icon, the taskbar/explorer icon and the website. Keeping the geometry here
//! means a change to the logo can never leave one of those behind: the vector
//! painter and the rasteriser read the same coordinates.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// The website's blue, used by the favicon and the mark.
pub const BLUE: Color32 = Color32::from_rgb(0x5B, 0x9B, 0xFF);
const INK: [u8; 3] = [0x08, 0x09, 0x0B];
const BORDER: [u8; 3] = [0x24, 0x28, 0x33];

/// Hexagon outline on the website's 64-unit icon grid.
const HEX: [[f32; 2]; 6] = [
    [32.0, 10.5],
    [51.0, 21.3],
    [51.0, 42.7],
    [32.0, 53.5],
    [13.0, 42.7],
    [13.0, 21.3],
];

/// The play mark inside the hexagon.
const PLAY: [[f32; 2]; 3] = [[27.0, 23.0], [41.0, 32.0], [27.0, 41.0]];

/// Paint the mark inside `rect`, preserving its square aspect ratio.
pub fn paint(painter: &Painter, rect: Rect, color: Color32) {
    let side = rect.width().min(rect.height());
    if side < 3.0 {
        return;
    }
    let scale = side / 64.0;
    let origin = rect.center() - Vec2::splat(side * 0.5);
    let point = |p: &[f32; 2]| Pos2::new(origin.x + p[0] * scale, origin.y + p[1] * scale);

    let outline = Stroke::new((3.0 * scale).max(1.0), color);
    painter.add(Shape::closed_line(
        HEX.iter().map(point).collect::<Vec<_>>(),
        outline,
    ));
    painter.add(Shape::convex_polygon(
        PLAY.iter().map(point).collect(),
        color,
        Stroke::NONE,
    ));
}

/// RGBA pixels for the window and taskbar icon.
///
/// The mark is rasterised at 4x4 supersampling so 16 px taskbar icons keep a
/// clean hexagon edge. Colours and geometry match `site/assets/favicon.svg`.
pub fn rgba(size: u32) -> Vec<u8> {
    let size = size.clamp(8, 512) as usize;
    let samples = 4usize;
    let mut pixels = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let mut r = 0.0;
            let mut g = 0.0;
            let mut b = 0.0;
            let mut a = 0.0;
            for sy in 0..samples {
                for sx in 0..samples {
                    let px = (x as f32 + (sx as f32 + 0.5) / samples as f32) / size as f32 * 64.0;
                    let py = (y as f32 + (sy as f32 + 0.5) / samples as f32) / size as f32 * 64.0;
                    let (sample, alpha) = sample(px, py);
                    r += sample[0] as f32 * alpha;
                    g += sample[1] as f32 * alpha;
                    b += sample[2] as f32 * alpha;
                    a += alpha;
                }
            }
            let total = (samples * samples) as f32;
            let covered = a.max(1.0);
            pixels.extend_from_slice(&[
                (r / covered).round().clamp(0.0, 255.0) as u8,
                (g / covered).round().clamp(0.0, 255.0) as u8,
                (b / covered).round().clamp(0.0, 255.0) as u8,
                (a / total * 255.0).round().clamp(0.0, 255.0) as u8,
            ]);
        }
    }
    pixels
}

/// The icon used by winit, the taskbar and the window title bar.
pub fn icon_data(size: u32) -> egui::IconData {
    egui::IconData {
        rgba: rgba(size),
        width: size,
        height: size,
    }
}

/// A Windows `.ico` containing PNG-compressed 16–256 px variants.
///
/// Windows Vista and later read PNG entries, and every size is generated from
/// the same glyph as the live window icon.
pub fn ico_bytes() -> Vec<u8> {
    const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
    let images: Vec<(u32, Vec<u8>)> = SIZES
        .iter()
        .map(|size| (*size, crate::png::encode(*size, *size, &rgba(*size))))
        .collect();

    let header = 6 + images.len() * 16;
    let mut out =
        Vec::with_capacity(header + images.iter().map(|(_, png)| png.len()).sum::<usize>());
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // icon
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());

    let mut offset = header as u32;
    for (size, png) in &images {
        let dimension = if *size >= 256 { 0u8 } else { *size as u8 };
        out.push(dimension);
        out.push(dimension);
        out.push(0); // palette entries
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in &images {
        out.extend_from_slice(png);
    }
    out
}

/// One supersample: returns the colour and whether the point is covered.
fn sample(x: f32, y: f32) -> ([u8; 3], f32) {
    if !inside_rounded(x, y, 0.0, 0.0, 64.0, 64.0, 14.0) {
        return ([0, 0, 0], 0.0);
    }
    if !inside_rounded(x, y, 1.5, 1.5, 62.5, 62.5, 12.5) {
        return (BORDER, 1.0);
    }
    let blue = [BLUE.r(), BLUE.g(), BLUE.b()];
    if point_in_triangle(x, y, PLAY) || distance_to_hex(x, y) <= 1.5 {
        return (blue, 1.0);
    }
    (INK, 1.0)
}

fn inside_rounded(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32) -> bool {
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    let cx = x.clamp(x0 + radius, x1 - radius);
    let cy = y.clamp(y0 + radius, y1 - radius);
    (x - cx).powi(2) + (y - cy).powi(2) <= radius * radius
}

fn point_in_triangle(px: f32, py: f32, triangle: [[f32; 2]; 3]) -> bool {
    let sign = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
        (a[0] - c[0]) * (b[1] - c[1]) - (b[0] - c[0]) * (a[1] - c[1])
    };
    let point = [px, py];
    let d1 = sign(point, triangle[0], triangle[1]);
    let d2 = sign(point, triangle[1], triangle[2]);
    let d3 = sign(point, triangle[2], triangle[0]);
    let negative = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let positive = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(negative && positive)
}

fn distance_to_hex(x: f32, y: f32) -> f32 {
    let mut nearest = f32::INFINITY;
    for i in 0..HEX.len() {
        nearest = nearest.min(distance_to_segment(x, y, HEX[i], HEX[(i + 1) % HEX.len()]));
    }
    nearest
}

fn distance_to_segment(x: f32, y: f32, a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length_squared = dx * dx + dy * dy;
    let t = if length_squared <= 1e-6 {
        0.0
    } else {
        (((x - a[0]) * dx + (y - a[1]) * dy) / length_squared).clamp(0.0, 1.0)
    };
    let px = a[0] + dx * t;
    let py = a[1] + dy * t;
    ((x - px).powi(2) + (y - py).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasterises_an_opaque_blue_mark() {
        let pixels = rgba(64);
        assert_eq!(pixels.len(), 64 * 64 * 4);
        let alpha = pixels.chunks_exact(4).map(|px| px[3]).max().unwrap();
        assert_eq!(alpha, 255, "the icon should have opaque pixels");
        // The triangle centre must be Stream blue, not background ink.
        let index = (32 * 64 + 32) * 4;
        assert_eq!(&pixels[index..index + 3], &[BLUE.r(), BLUE.g(), BLUE.b()]);
    }

    #[test]
    fn ico_contains_every_taskbar_size() {
        let bytes = ico_bytes();
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 1);
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 7);
        // 256 is encoded as 0 in the directory.
        for (index, size) in [16u8, 24, 32, 48, 64, 128, 0].iter().enumerate() {
            assert_eq!(bytes[6 + index * 16], *size);
        }
        assert!(bytes.len() > 7 * 64, "icon should carry real PNG payloads");
    }
}
