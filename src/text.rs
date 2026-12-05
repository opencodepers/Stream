//! Font SOP: turns editable text into extruded, flat-shaded geometry.
//!
//! The outlines come from the bundled Pretendard OTFs through `ttf-parser`
//! (which supports both TrueType and CFF outlines). `lyon` fills the contours,
//! then this module caps the fill and builds side walls along the contours.
//! No external font or system asset is needed at runtime.

use glam::{Vec2, Vec3};
use lyon::math::point;
use lyon::path::Path;
use lyon::tessellation::{BuffersBuilder, FillOptions, FillTessellator, FillVertex, VertexBuffers};
use ttf_parser::{Face, OutlineBuilder};

use crate::geometry::Geometry;

pub static FONT_REGULAR: &[u8] = include_bytes!("../assets/Pretendard-Regular.otf");
pub static FONT_MEDIUM: &[u8] = include_bytes!("../assets/Pretendard-Medium.otf");
pub static FONT_SEMIBOLD: &[u8] = include_bytes!("../assets/Pretendard-SemiBold.otf");
pub static FONT_BOLD: &[u8] = include_bytes!("../assets/Pretendard-Bold.otf");

pub const WEIGHTS: [&str; 4] = ["Regular", "Medium", "SemiBold", "Bold"];
pub const ALIGNMENTS: [&str; 3] = ["Left", "Center", "Right"];

fn font_data(weight: usize) -> &'static [u8] {
    match weight {
        1 => FONT_MEDIUM,
        2 => FONT_SEMIBOLD,
        3 => FONT_BOLD,
        _ => FONT_REGULAR,
    }
}

/// Collect glyph outlines into one lyon path and, in parallel, keep the
/// flattened contours for the extrusion walls.
struct OutlineSink {
    path: lyon::path::Builder,
    contours: Vec<Vec<Vec2>>,
    current: Vec<Vec2>,
    scale: f32,
    pen: f32,
    contour_open: bool,
}

impl OutlineSink {
    fn new(scale: f32) -> Self {
        Self {
            path: Path::builder(),
            contours: Vec::new(),
            current: Vec::new(),
            scale,
            pen: 0.0,
            contour_open: false,
        }
    }

    fn point(&self, x: f32, y: f32) -> Vec2 {
        Vec2::new(x * self.scale + self.pen, y * self.scale)
    }

    fn finish_contour(&mut self) {
        if self.contour_open {
            self.path.end(true);
            self.contour_open = false;
        }
        if self.current.len() > 1 {
            if self.current.first() == self.current.last() {
                self.current.pop();
            }
            if self.current.len() > 1 {
                self.contours.push(std::mem::take(&mut self.current));
            } else {
                self.current.clear();
            }
        } else {
            self.current.clear();
        }
    }
}

impl OutlineBuilder for OutlineSink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish_contour();
        let p = self.point(x, y);
        self.path.begin(point(p.x, p.y));
        self.contour_open = true;
        self.current.push(p);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.path.line_to(point(p.x, p.y));
        self.current.push(p);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let c = self.point(x1, y1);
        let p = self.point(x, y);
        self.path
            .quadratic_bezier_to(point(c.x, c.y), point(p.x, p.y));
        let start = self.current.last().copied().unwrap_or(c);
        for step in 1..=8 {
            let t = step as f32 / 8.0;
            let mt = 1.0 - t;
            self.current
                .push(start * (mt * mt) + c * (2.0 * mt * t) + p * (t * t));
        }
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let c1 = self.point(x1, y1);
        let c2 = self.point(x2, y2);
        let p = self.point(x, y);
        self.path
            .cubic_bezier_to(point(c1.x, c1.y), point(c2.x, c2.y), point(p.x, p.y));
        let start = self.current.last().copied().unwrap_or(c1);
        for step in 1..=10 {
            let t = step as f32 / 10.0;
            let mt = 1.0 - t;
            self.current.push(
                start * (mt * mt * mt)
                    + c1 * (3.0 * mt * mt * t)
                    + c2 * (3.0 * mt * t * t)
                    + p * (t * t * t),
            );
        }
    }

    fn close(&mut self) {
        if self.contour_open {
            self.path.end(true);
            self.contour_open = false;
        }
        self.finish_contour();
    }
}

/// Build an extruded mesh for one line of text.
///
/// `size` is the requested font size in world units, `depth` is the extrusion
/// along Z, and `tracking` is extra spacing per glyph. The finished mesh is
/// centered around the origin in X and Y.
pub fn text_mesh(
    text: &str,
    size: f32,
    depth: f32,
    tracking: f32,
    weight: usize,
    align: usize,
) -> Geometry {
    let text = text.trim_end();
    if text.is_empty() {
        return Geometry::new();
    }
    let Ok(face) = Face::parse(font_data(weight), 0) else {
        return Geometry::new();
    };
    let units = face.units_per_em().max(1) as f32;
    let scale = size.max(0.001) / units;
    let mut sink = OutlineSink::new(scale);
    let mut has_glyph = false;

    for ch in text.chars() {
        if ch == ' ' {
            sink.pen += face
                .glyph_hor_advance(face.glyph_index(' ').unwrap_or(ttf_parser::GlyphId(0)))
                .unwrap_or(units as u16) as f32
                * scale
                + tracking;
            continue;
        }
        let Some(glyph) = face.glyph_index(ch) else {
            continue;
        };
        has_glyph = true;
        face.outline_glyph(glyph, &mut sink);
        sink.finish_contour();
        sink.pen += face.glyph_hor_advance(glyph).unwrap_or(units as u16) as f32 * scale + tracking;
    }
    if !has_glyph {
        return Geometry::new();
    }
    sink.finish_contour();

    let path = sink.path.build();
    let mut buffers: VertexBuffers<lyon::math::Point, u32> = VertexBuffers::new();
    let mut tessellator = FillTessellator::new();
    if tessellator
        .tessellate_path(
            &path,
            &FillOptions::default(),
            &mut BuffersBuilder::new(&mut buffers, |vertex: FillVertex| vertex.position()),
        )
        .is_err()
        || buffers.indices.is_empty()
    {
        return Geometry::new();
    }

    // Align the flattened glyphs. Contour bounds are enough here and avoid
    // including the fill tessellator's duplicate vertices.
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for contour in &sink.contours {
        for p in contour {
            min = min.min(*p);
            max = max.max(*p);
        }
    }
    if !min.is_finite() || !max.is_finite() {
        return Geometry::new();
    }
    let offset = match align {
        1 => Vec2::new(-(min.x + max.x) * 0.5, -(min.y + max.y) * 0.5),
        2 => Vec2::new(-max.x, -(min.y + max.y) * 0.5),
        _ => Vec2::new(-min.x, -(min.y + max.y) * 0.5),
    };
    for p in &mut buffers.vertices {
        p.x += offset.x;
        p.y += offset.y;
    }
    for contour in &mut sink.contours {
        for p in contour {
            *p += offset;
        }
    }

    let depth = depth.max(0.0);
    let half = depth * 0.5;
    let color = Vec3::ONE;
    let mut geo = Geometry::new();

    // Front and back caps. The tessellator can emit either winding, so orient
    // each triangle by its geometric normal rather than trusting the output.
    let front = half;
    let front_base = geo.point_count() as u32;
    for p in &buffers.vertices {
        geo.add_point(Vec3::new(p.x, p.y, front), Vec3::Z, color, 1.0);
    }
    for tri in buffers.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0], tri[1], tri[2]);
        let cross = (buffers.vertices[b as usize] - buffers.vertices[a as usize])
            .extend(0.0)
            .cross((buffers.vertices[c as usize] - buffers.vertices[a as usize]).extend(0.0));
        if cross.z < 0.0 {
            geo.add_tri(front_base + a, front_base + c, front_base + b);
        } else {
            geo.add_tri(front_base + a, front_base + b, front_base + c);
        }
    }

    if depth > 0.0001 {
        let back = -half;
        let back_base = geo.point_count() as u32;
        for p in &buffers.vertices {
            geo.add_point(Vec3::new(p.x, p.y, back), Vec3::NEG_Z, color, 1.0);
        }
        for tri in buffers.indices.chunks_exact(3) {
            let (a, b, c) = (tri[0], tri[1], tri[2]);
            let cross = (buffers.vertices[b as usize] - buffers.vertices[a as usize])
                .extend(0.0)
                .cross((buffers.vertices[c as usize] - buffers.vertices[a as usize]).extend(0.0));
            if cross.z < 0.0 {
                geo.add_tri(back_base + a, back_base + b, back_base + c);
            } else {
                geo.add_tri(back_base + a, back_base + c, back_base + b);
            }
        }

        // Side walls follow the flattened outline. Outer contours and holes
        // have opposite winding, so derive the outward direction from the
        // contour's signed area.
        for contour in &sink.contours {
            if contour.len() < 2 {
                continue;
            }
            let mut area = 0.0;
            for i in 0..contour.len() {
                let a = contour[i];
                let b = contour[(i + 1) % contour.len()];
                area += a.x * b.y - b.x * a.y;
            }
            let flip = area < 0.0;
            for i in 0..contour.len() {
                let a = contour[i];
                let b = contour[(i + 1) % contour.len()];
                let edge = b - a;
                let normal = if flip {
                    Vec3::new(-edge.y, edge.x, 0.0)
                } else {
                    Vec3::new(edge.y, -edge.x, 0.0)
                }
                .normalize_or_zero();
                if normal == Vec3::ZERO {
                    continue;
                }
                let base = geo.point_count() as u32;
                geo.add_point(Vec3::new(a.x, a.y, half), normal, color, 1.0);
                geo.add_point(Vec3::new(b.x, b.y, half), normal, color, 1.0);
                geo.add_point(Vec3::new(b.x, b.y, -half), normal, color, 1.0);
                geo.add_point(Vec3::new(a.x, a.y, -half), normal, color, 1.0);
                let tri_a = [base, base + 1, base + 2];
                let tri_b = [base, base + 2, base + 3];
                for tri in [tri_a, tri_b] {
                    let pa = geo.positions[tri[0] as usize];
                    let pb = geo.positions[tri[1] as usize];
                    let pc = geo.positions[tri[2] as usize];
                    let cross = (pb - pa).cross(pc - pa);
                    if cross.dot(normal) < 0.0 {
                        geo.add_tri(tri[0], tri[2], tri[1]);
                    } else {
                        geo.add_tri(tri[0], tri[1], tri[2]);
                    }
                }
            }
        }
    }

    geo
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_produces_capped_and_extruded_geometry() {
        let geo = text_mesh("Stream", 1.0, 0.12, 0.0, 2, 1);
        assert!(geo.point_count() > 200, "points: {}", geo.point_count());
        assert!(geo.tri_count() > 100, "tris: {}", geo.tri_count());
        let bounds = geo.bounds();
        assert!(bounds.is_valid());
        assert!((bounds.size().z - 0.12).abs() < 0.001);
    }

    #[test]
    fn empty_text_is_empty_geometry() {
        assert!(text_mesh("   ", 1.0, 0.1, 0.0, 0, 0).is_empty());
    }
}
