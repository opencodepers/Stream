//! Screenshots of the real panes, without a window and without a GPU.
//!
//! `--ui-shot <what> <out.png>` builds a demo application, runs the same egui
//! code the window runs, tessellates the frame with egui's own tessellator and
//! rasterises the triangles here. The 3D view is a wgpu callback in the window;
//! a shot fills that rectangle with the CPU still renderer instead, so the
//! pane's own chrome is drawn by the pane and only the shaded pixels differ.
//!
//! The route has no window and no surface, so it runs on a machine with no
//! display and in the test suite.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;
use egui::epaint::Primitive;
use egui::{Color32, Pos2, Rect, TextureId, Vec2};

use crate::app::App;
use crate::theme;

/// Set by `--ui-shot`. A network operator's serialized graph is one long
/// field, so the docs shots keep the short settings in the side pane and let
/// the network pane show the graph.
static DOCS: AtomicBool = AtomicBool::new(false);

pub fn docs_mode() -> bool {
    DOCS.load(Ordering::Relaxed)
}

pub fn set_docs_mode(on: bool) {
    DOCS.store(on, Ordering::Relaxed);
}

/// Set by the `attribute-tools` docs scene in both the desktop and browser
/// builds: the Parameters pane keeps the short settings and the Geometry
/// Spreadsheet scrolls to the attribute columns so the ramp editor and the
/// typed columns are in view at the same time.
static ATTRIBUTE_SCENE: AtomicBool = AtomicBool::new(false);

pub fn attribute_scene() -> bool {
    ATTRIBUTE_SCENE.load(Ordering::Relaxed)
}

pub fn set_attribute_scene(on: bool) {
    ATTRIBUTE_SCENE.store(on, Ordering::Relaxed);
}

/// One rendered screenshot: eight bits per channel, four channels, row major.
#[derive(Clone)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[allow(dead_code)]
impl Shot {
    /// The colour of one pixel, with alpha dropped.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let x = x.min(self.width.saturating_sub(1)) as usize;
        let y = y.min(self.height.saturating_sub(1)) as usize;
        let start = (y * self.width as usize + x) * 4;
        [
            self.rgba[start],
            self.rgba[start + 1],
            self.rgba[start + 2],
            self.rgba[start + 3],
        ]
    }

    /// How many different colours the image holds, and how many pixels are not
    /// the most common colour. A shot of a blank pane collapses to one colour.
    pub fn variety(&self) -> (usize, usize) {
        let mut counts: HashMap<[u8; 3], usize> = HashMap::new();
        for pixel in self.rgba.chunks_exact(4) {
            *counts.entry([pixel[0], pixel[1], pixel[2]]).or_insert(0) += 1;
        }
        let total = (self.width * self.height) as usize;
        let common = counts.values().copied().max().unwrap_or(0);
        (counts.len(), total - common)
    }

    pub fn write(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("could not make {}: {error}", parent.display()))?;
        }
        crate::png::write(path, self.width, self.height, &self.rgba)
            .map_err(|error| format!("could not write {}: {error}", path.display()))
    }
}

/// Draw `what` offscreen at `width` x `height` and rasterise the result.
pub fn shot(app: &mut App, what: &str, width: u32, height: u32) -> Result<Shot, String> {
    if !crate::app::App::valid_shot(what) {
        return Err(format!("unknown shot target: {what}"));
    }
    let width = width.clamp(320, 4096);
    let height = height.clamp(240, 4096);
    let ctx = egui::Context::default();
    // Docs shots render the default tokens for the requested theme and density,
    // never the user's saved settings overrides. The 125 % type shot is the one
    // exception: it shows the Settings screen at a 1.25 font scale.
    if what == "settings-font125" || what == "settings-font150" {
        let overrides = crate::tokens::Overrides {
            font_scale: Some(if what == "settings-font150" {
                1.5
            } else {
                1.25
            }),
            ..Default::default()
        };
        theme::apply_with_overrides(&ctx, theme::mode(), theme::density(), &overrides);
    } else {
        theme::apply_for(&ctx, theme::mode(), theme::density());
    }
    if what == "uv-tools" || what == "uv-distortion" {
        // Pick the UV viewport shading mode before the first frame so the
        // distortion heat-map shot opens on the heat map.
        let mode = if what == "uv-distortion" {
            2usize
        } else {
            1usize
        };
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("stream-uv-view-mode"), mode));
    }
    if matches!(what, "uv-unwrap" | "uv-noise" | "udim") {
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("stream-uv-view-mode"), 1usize));
    }
    if what == "udim" {
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("stream-uv-selected-tile"), 1002u32));
    }
    ctx.set_pixels_per_point(1.0);
    // Settings and Workbench shots pick their category, search or collapsed
    // section from the shot name, so one binary renders every docs state.
    crate::workbench::seed_shot(&ctx, what);

    // Two passes: the first sizes the containers, the second draws them at the
    // size they settled on. Docked layouts need the second pass to be exact.
    let mut textures: HashMap<TextureId, Texture> = HashMap::new();
    let mut frame = None;
    for pass in 0..2 {
        let input = raw_input(width, height, pass as f64 * 0.25);
        let mut output = ctx.run_ui(input, |ui| app.shot_ui(what, ui));
        apply_textures(&mut textures, &output.textures_delta);
        output.textures_delta.clear();
        frame = Some(output);
    }
    let frame = frame.filter(|frame: &egui::FullOutput| !frame.shapes.is_empty());
    let Some(frame) = frame else {
        return Err("the frame drew nothing".to_string());
    };

    let background = ctx.global_style().visuals.panel_fill;
    let mut canvas = Canvas::new(width as usize, height as usize, background);
    let ppp = frame.pixels_per_point;
    for clipped in ctx.tessellate(frame.shapes, ppp) {
        match clipped.primitive {
            Primitive::Mesh(mesh) => {
                canvas.mesh(&mesh, clipped.clip_rect, &textures, ppp);
            }
            Primitive::Callback(callback) => {
                // The window paints the 3D view with wgpu here. A shot has no
                // device, so the CPU still renderer fills the same rectangle.
                let rect = callback.rect;
                let scene_width = ((rect.width() * ppp).round() as u32).max(1);
                let scene_height = ((rect.height() * ppp).round() as u32).max(1);
                if let Some(scene) = app.shot_scene(scene_width, scene_height) {
                    canvas.image(&scene, rect, clipped.clip_rect, ppp);
                }
            }
            Primitive::Clear(rect) => canvas.clear(rect, clipped.clip_rect, ppp),
        }
    }

    Ok(Shot {
        width,
        height,
        rgba: canvas.pixels(),
    })
}

fn raw_input(width: u32, height: u32, time: f64) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(width as f32, height as f32),
        )),
        time: Some(time),
        ..Default::default()
    }
}

// ---- textures ---------------------------------------------------------------

/// One texture as premultiplied sRGB bytes, row major.
struct Texture {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

impl Texture {
    fn sample(&self, uv: Pos2) -> [f32; 4] {
        let x = uv.x * self.width as f32 - 0.5;
        let y = uv.y * self.height as f32 - 0.5;
        let x0 = x.floor();
        let y0 = y.floor();
        let fx = x - x0;
        let fy = y - y0;
        let fetch = |px: f32, py: f32| {
            let px = (px as isize).clamp(0, self.width as isize - 1) as usize;
            let py = (py as isize).clamp(0, self.height as isize - 1) as usize;
            self.pixels[py * self.width + px]
        };
        let mut out = [0.0f32; 4];
        for channel in 0..4 {
            let top = fetch(x0, y0)[channel] * (1.0 - fx) + fetch(x0 + 1.0, y0)[channel] * fx;
            let bottom =
                fetch(x0, y0 + 1.0)[channel] * (1.0 - fx) + fetch(x0 + 1.0, y0 + 1.0)[channel] * fx;
            out[channel] = top * (1.0 - fy) + bottom * fy;
        }
        out
    }
}

fn apply_textures(textures: &mut HashMap<TextureId, Texture>, delta: &egui::TexturesDelta) {
    for (id, patches) in &delta.set {
        for patch in patches {
            let image = &patch.image;
            let [width, height] = image.resolution();
            let source: &[egui::Color32] = match image {
                egui::ImageData::Color(image) => image.pixels(),
            };
            if patch.pos.is_none() {
                textures.insert(
                    *id,
                    Texture {
                        width,
                        height,
                        pixels: source
                            .iter()
                            .map(|color| {
                                let [r, g, b, a] = color.to_array();
                                [
                                    r as f32 / 255.0,
                                    g as f32 / 255.0,
                                    b as f32 / 255.0,
                                    a as f32 / 255.0,
                                ]
                            })
                            .collect(),
                    },
                );
            }
            if let (Some(place), Some([x, y])) = (textures.get_mut(id), patch.pos) {
                for row in 0..height {
                    for column in 0..width {
                        let px = x + column;
                        let py = y + row;
                        if px >= place.width || py >= place.height {
                            continue;
                        }
                        let [r, g, b, a] = source[row * width + column].to_array();
                        place.pixels[py * place.width + px] = [
                            r as f32 / 255.0,
                            g as f32 / 255.0,
                            b as f32 / 255.0,
                            a as f32 / 255.0,
                        ];
                    }
                }
            }
        }
    }
}

// ---- rasteriser -------------------------------------------------------------

/// An opaque sRGB canvas.
struct Canvas {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

impl Canvas {
    fn new(width: usize, height: usize, background: Color32) -> Self {
        let [r, g, b, _] = background.to_array();
        let mut rgba = Vec::with_capacity(width * height * 4);
        for _ in 0..width * height {
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
        Self {
            width,
            height,
            rgba,
        }
    }

    fn pixels(&self) -> Vec<u8> {
        self.rgba.clone()
    }

    /// A rectangle in points as whole pixels, clipped to the canvas.
    fn pixel_rect(&self, rect: Rect, ppp: f32) -> [i64; 4] {
        let left = (rect.min.x * ppp).floor() as i64;
        let top = (rect.min.y * ppp).floor() as i64;
        let right = (rect.max.x * ppp).ceil() as i64;
        let bottom = (rect.max.y * ppp).ceil() as i64;
        [
            left.max(0),
            top.max(0),
            right.min(self.width as i64),
            bottom.min(self.height as i64),
        ]
    }

    fn clear(&mut self, rect: Rect, clip: Rect, ppp: f32) {
        let [left, top, right, bottom] = intersect(
            self.pixel_rect(rect, ppp),
            self.pixel_rect(clip, ppp),
            self.width,
            self.height,
        );
        for y in top..bottom {
            for x in left..right {
                let start = (y as usize * self.width + x as usize) * 4;
                self.rgba[start..start + 4].copy_from_slice(&[0, 0, 0, 0]);
            }
        }
    }

    fn blend(&mut self, x: usize, y: usize, colour: [f32; 4]) {
        let alpha = colour[3].clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return;
        }
        let start = (y * self.width + x) * 4;
        for channel in 0..3 {
            let source = colour[channel].clamp(0.0, 1.0) * 255.0;
            let old = self.rgba[start + channel] as f32 / 255.0;
            let value = source + old * (1.0 - alpha) * 255.0;
            self.rgba[start + channel] = value.round().clamp(0.0, 255.0) as u8;
        }
    }

    fn mesh(
        &mut self,
        mesh: &egui::Mesh,
        clip: Rect,
        textures: &HashMap<TextureId, Texture>,
        ppp: f32,
    ) {
        let texture = textures.get(&mesh.texture_id);
        let clip = self.pixel_rect(clip, ppp);
        for triangle in mesh.indices.chunks_exact(3) {
            let corner = |index: u32| &mesh.vertices[index as usize];
            let a = corner(triangle[0]);
            let b = corner(triangle[1]);
            let c = corner(triangle[2]);
            self.triangle(a, b, c, texture, clip, ppp);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn triangle(
        &mut self,
        a: &egui::epaint::Vertex,
        b: &egui::epaint::Vertex,
        c: &egui::epaint::Vertex,
        texture: Option<&Texture>,
        clip: [i64; 4],
        ppp: f32,
    ) {
        let pa = [a.pos.x * ppp, a.pos.y * ppp];
        let mut pb = [b.pos.x * ppp, b.pos.y * ppp];
        let mut pc = [c.pos.x * ppp, c.pos.y * ppp];
        let area = (pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0]);
        if !area.is_finite() || area.abs() < 1e-6 {
            return;
        }
        if area < 0.0 {
            std::mem::swap(&mut pb, &mut pc);
        }
        let min_x = (pa[0].min(pb[0]).min(pc[0])).floor().max(clip[0] as f32) as i64;
        let max_x = (pa[0].max(pb[0]).max(pc[0])).ceil().min(clip[2] as f32) as i64;
        let min_y = (pa[1].min(pb[1]).min(pc[1])).floor().max(clip[1] as f32) as i64;
        let max_y = (pa[1].max(pb[1]).max(pc[1])).ceil().min(clip[3] as f32) as i64;
        if min_x >= max_x || min_y >= max_y {
            return;
        }

        let colours = [a.color, b.color, c.color];
        let mut uvs = [[a.uv.x, a.uv.y], [b.uv.x, b.uv.y], [c.uv.x, c.uv.y]];
        if area < 0.0 {
            uvs.swap(1, 2);
        }
        let edge = |p: [f32; 2], q: [f32; 2], point: [f32; 2]| {
            (q[0] - p[0]) * (point[1] - p[1]) - (q[1] - p[1]) * (point[0] - p[0])
        };
        let total = edge(pa, pb, pc);

        for y in min_y..max_y {
            for x in min_x..max_x {
                let point = [x as f32 + 0.5, y as f32 + 0.5];
                let w0 = edge(pb, pc, point) / total;
                let w1 = edge(pc, pa, point) / total;
                let w2 = edge(pa, pb, point) / total;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let mut colour = [0.0f32; 4];
                for channel in 0..4 {
                    colour[channel] = colours[0].to_array()[channel] as f32 / 255.0 * w0
                        + colours[1].to_array()[channel] as f32 / 255.0 * w1
                        + colours[2].to_array()[channel] as f32 / 255.0 * w2;
                }
                if let Some(texture) = texture {
                    let uv = Pos2::new(
                        uvs[0][0] * w0 + uvs[1][0] * w1 + uvs[2][0] * w2,
                        uvs[0][1] * w0 + uvs[1][1] * w1 + uvs[2][1] * w2,
                    );
                    let texel = texture.sample(uv);
                    for channel in 0..4 {
                        colour[channel] *= texel[channel];
                    }
                }
                self.blend(x as usize, y as usize, colour);
            }
        }
    }

    /// Draw a shaded image inside `rect`, scaled to fit.
    fn image(&mut self, image: &[u8], rect: Rect, clip: Rect, ppp: f32) {
        if image.len() < 16 {
            return;
        }
        let [left, top, right, bottom] = intersect(
            self.pixel_rect(rect, ppp),
            self.pixel_rect(clip, ppp),
            self.width,
            self.height,
        );
        if left >= right || top >= bottom {
            return;
        }
        let source_width = rect.width() * ppp;
        let source_height = rect.height() * ppp;
        // The renderer writes straight-alpha RGBA at one byte per channel.
        let source_pixels = image.len() / 4;
        let source_w = (source_width.round().max(1.0)) as usize;
        let source_h = (source_pixels / source_w).max(1);
        for y in top..bottom {
            for x in left..right {
                let u = ((x as f32 - rect.min.x * ppp) / source_width).clamp(0.0, 0.999);
                let v = ((y as f32 - rect.min.y * ppp) / source_height).clamp(0.0, 0.999);
                let sx = (u * source_w as f32) as usize;
                let sy = (v * source_h as f32).min(source_h as f32 - 1.0) as usize;
                let start = (sy * source_w + sx) * 4;
                if start + 3 >= image.len() {
                    continue;
                }
                let alpha = image[start + 3] as f32 / 255.0;
                let colour = [
                    image[start] as f32 / 255.0 * alpha,
                    image[start + 1] as f32 / 255.0 * alpha,
                    image[start + 2] as f32 / 255.0 * alpha,
                    alpha,
                ];
                self.blend(x as usize, y as usize, colour);
            }
        }
    }
}

fn intersect(a: [i64; 4], b: [i64; 4], width: usize, height: usize) -> [i64; 4] {
    [
        a[0].max(b[0]).max(0),
        a[1].max(b[1]).max(0),
        a[2].min(b[2]).min(width as i64),
        a[3].min(b[3]).min(height as i64),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Pane;

    /// Every pane draws at two sizes and paints more than one colour, with no
    /// window, no GPU and no screen.
    #[test]
    fn every_pane_draws_at_two_sizes() {
        let panes = [
            "sop",
            "cvex",
            "cvex-fur",
            "hython-scene",
            "python-geometry",
            "poly-quads",
            "sop-quads",
            "sop-polys",
            "dop",
            "pop",
            "pop-wrangle",
            "pop-vop",
            "sim-constraints",
            "pop-library",
            "vex-dops",
            "vex-chops",
            "vex-cops",
            "fem",
            "vop",
            "vop-vex",
            "chop",
            "lop",
            "cop",
            "mat",
            "vex-surface",
            "vex-light",
            "top",
            "python-runner",
            "hscript",
            "viewport",
            "workbench",
            "settings",
            "addons",
            "main",
        ];
        for (index, name) in panes.iter().enumerate() {
            for (width, height) in [(1440, 900), (800, 600)] {
                let mut app = App::demo();
                let shot = shot(&mut app, name, width, height)
                    .unwrap_or_else(|error| panic!("{name} at {width}x{height}: {error}"));
                assert_eq!((shot.width, shot.height), (width, height));
                let (colours, varied) = shot.variety();
                assert!(
                    colours > 8 && varied > 2_000,
                    "{name} at {width}x{height} drew {colours} colours and {varied} painted pixels"
                );
                let _ = index;
            }
        }
    }

    #[test]
    fn an_unknown_shot_name_is_reported() {
        let mut app = App::demo();
        assert!(shot(&mut app, "nope", 800, 600).is_err());
    }

    #[test]
    fn every_pane_has_a_shot_name() {
        for pane in Pane::ALL {
            let name = crate::app::shot_name(pane.clone());
            assert_eq!(
                crate::app::pane_from_shot(name),
                Some(pane.clone()),
                "{name} does not map back to {}",
                pane.title()
            );
        }
    }
}
