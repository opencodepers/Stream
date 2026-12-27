//! The COP network: a real image model and a set of image operators.
//!
//! A COP network in Houdini makes and filters 2D pictures. Stream now has that
//! as one SOP node: an ordered graph of COP nodes that cooks an [`Image`].
//!
//! # The image model
//!
//! An image is a resolution, a sample depth and a list of planes. A plane is
//! one named list of floating point samples, one per pixel, row major, top row
//! first. `R`, `G`, `B` and `A` are the colour planes; `depth` and `mask` are
//! extra planes a node may add. Every value is held as `f32`:
//!
//! - [`Depth::Float`] keeps the sample exactly as a node made it, and the cook
//!   runs in this depth: every operator works on 32-bit float samples.
//! - [`Depth::Eight`] is an 8-bit picture: a sample is snapped to the grid
//!   `k / 255` for an integer `k` from 0 to 255. A `File` node gives this depth
//!   because a PNG holds 8-bit data, and `ROP File Output` writes it back.
//!
//! So the network supports 8-bit and 32-bit float data, and the cook itself is
//! always 32-bit float: an 8-bit picture is read into floats on the `1/255`
//! grid, filtered in float, and snapped back to the grid only when a PNG is
//! written.
//!
//! # What the operators promise
//!
//! - `Constant` fills every pixel with one colour, and writes the `depth` plane
//!   or the `mask` plane when its `Planes` value asks for one.
//! - `Ramp` is `u = x / (width - 1)` along U or `v = y / (height - 1)` along V,
//!   so `u = 0` is the first pixel and `u = 1` is the last. Linear or smooth.
//! - `Noise` is value noise: a lattice of hashed values, smoothly interpolated.
//!   The same seed always gives the same pixels.
//! - `Blur` is a separable Gaussian with a radius in pixels: `w(d)` is
//!   `exp(-d * d / (2 * sigma * sigma))` for `sigma = radius / 3`, normalised so
//!   the weights of a row add up to one, then applied horizontally and
//!   vertically with the edge pixel repeated. Both passes touch every plane.
//! - `Composite` mixes a foreground over a background with straight (not
//!   premultiplied) alpha: `k = fg.a * opacity`, then `Over` gives
//!   `bg * (1 - k) + fg * k` and `a = bg.a * (1 - k) + k`, `Add` gives
//!   `bg + fg * k`, `Multiply` gives `bg * ((1 - k) + fg * k)` and `Screen`
//!   gives `bg + k * (1 - bg)`, with `bg` and `fg` short for a colour channel.
//! - `Transform 2D` maps an output pixel back to the source with
//!   `p = rotate(-angle) * ((out - centre - translate) / scale) + centre` and
//!   reads it with bilinear filtering, so a half pixel move is the average of
//!   the two neighbours it lands between.
//! - `Crop` copies a pixel rectangle, `Resize` resamples to a new size with
//!   bilinear filtering, `Switch` passes one input, `Merge` takes the planes a
//!   later input has and an earlier one does not, and `Subnet` runs its own
//!   nested graph on its input.
//!
//! # What is not read or written
//!
//! Only 8-bit PNG is read and written. There is no `.exr`, no `.rat`, no 16-bit
//! PNG, no palette PNG, no interlaced PNG and no image sequence (`foo.$F4.png`).
//! - `VEX Generator` and `VEX Filter` run the shared VEX interpreter once per
//!   pixel with `$X`, `$Y`, `$W`, `$H`, `$U`, `$V` and `$T`.
//!
//! There is no GPU, no ONNX, no 3D layer, no keyer, no LUT and no render
//! delegate; see `docs/COP.md`.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::nodes::Values;

// ---- the image model ----------------------------------------------------------

/// How the samples are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Depth {
    /// 8 bits: a sample sits on the `k / 255` grid.
    Eight,
    /// 32-bit float: a sample is whatever the node made it.
    Float,
}

impl Depth {
    pub fn name(self) -> &'static str {
        match self {
            Depth::Eight => "8-bit",
            Depth::Float => "32-bit float",
        }
    }

    /// Snap a sample to this depth's grid.
    pub fn quantize(self, value: f32) -> f32 {
        match self {
            Depth::Eight => (value.clamp(0.0, 1.0) * 255.0).round() / 255.0,
            Depth::Float => value,
        }
    }
}

/// One plane: a name and one sample per pixel, row major.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub name: &'static str,
    pub samples: Vec<f32>,
}

/// A picture: a resolution, a sample depth and a list of planes.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub depth: Depth,
    pub planes: Vec<Plane>,
}

impl Image {
    /// A picture of `RGB` and `A`, every pixel black and opaque.
    pub fn new(width: u32, height: u32, depth: Depth) -> Image {
        let mut image = Image {
            width: width.max(1),
            height: height.max(1),
            depth,
            planes: Vec::new(),
        };
        image.add_plane("R", 0.0);
        image.add_plane("G", 0.0);
        image.add_plane("B", 0.0);
        image.add_plane("A", 1.0);
        image
    }

    pub fn pixels(&self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Add a plane filled with one value. An existing plane is left alone.
    pub fn add_plane(&mut self, name: &'static str, value: f32) -> &mut Plane {
        if let Some(index) = self.planes.iter().position(|plane| plane.name == name) {
            return &mut self.planes[index];
        }
        self.planes.push(Plane {
            name,
            samples: vec![value; self.pixels()],
        });
        self.planes.last_mut().expect("the plane was just pushed")
    }

    pub fn has_plane(&self, name: &str) -> bool {
        self.planes.iter().any(|plane| plane.name == name)
    }

    pub fn plane(&self, name: &str) -> Option<&Plane> {
        self.planes.iter().find(|plane| plane.name == name)
    }

    pub fn plane_mut(&mut self, name: &str) -> Option<&mut Plane> {
        self.planes.iter_mut().find(|plane| plane.name == name)
    }

    pub fn plane_names(&self) -> Vec<&'static str> {
        self.planes.iter().map(|plane| plane.name).collect()
    }

    /// The sample at a pixel, or `None` when the plane or the pixel is missing.
    pub fn at(&self, plane: &str, x: u32, y: u32) -> Option<f32> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = y as usize * self.width as usize + x as usize;
        self.plane(plane)?.samples.get(index).copied()
    }

    pub fn set(&mut self, plane: &str, x: u32, y: u32, value: f32) {
        if x >= self.width || y >= self.height {
            return;
        }
        let index = y as usize * self.width as usize + x as usize;
        if let Some(plane) = self.plane_mut(plane) {
            if let Some(sample) = plane.samples.get_mut(index) {
                *sample = value;
            }
        }
    }

    /// The `R`, `G`, `B` and `A` samples of a pixel, with a clear alpha.
    pub fn color(&self, x: u32, y: u32) -> [f32; 4] {
        [
            self.at("R", x, y).unwrap_or(0.0),
            self.at("G", x, y).unwrap_or(0.0),
            self.at("B", x, y).unwrap_or(0.0),
            self.at("A", x, y).unwrap_or(1.0),
        ]
    }

    /// A copy with a new resolution, every plane resampled with bilinear
    /// filtering.
    pub fn resampled(&self, width: u32, height: u32) -> Image {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.width && height == self.height {
            return self.clone();
        }
        let mut out = Image {
            width,
            height,
            depth: self.depth,
            planes: Vec::with_capacity(self.planes.len()),
        };
        for plane in &self.planes {
            let mut samples = Vec::with_capacity(width as usize * height as usize);
            for y in 0..height {
                for x in 0..width {
                    let sx = (x as f32 + 0.5) * self.width as f32 / width as f32 - 0.5;
                    let sy = (y as f32 + 0.5) * self.height as f32 / height as f32 - 0.5;
                    samples.push(bilinear(plane, self.width, self.height, sx, sy));
                }
            }
            out.planes.push(Plane {
                name: plane.name,
                samples,
            });
        }
        out
    }

    /// The picture as eight-bit RGBA bytes, clamped and quantised.
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut bytes = vec![0u8; self.pixels() * 4];
        for y in 0..self.height {
            for x in 0..self.width {
                let color = self.color(x, y);
                let index = (y as usize * self.width as usize + x as usize) * 4;
                for channel in 0..4 {
                    // A PNG holds 8-bit data, so every sample snaps to the grid.
                    bytes[index + channel] =
                        (Depth::Eight.quantize(color[channel]) * 255.0).round() as u8;
                }
            }
        }
        bytes
    }

    /// A picture from eight-bit RGBA bytes: the depth is [`Depth::Eight`].
    pub fn from_rgba8(width: u32, height: u32, bytes: &[u8]) -> Image {
        let width = width.max(1);
        let height = height.max(1);
        let mut image = Image {
            width,
            height,
            depth: Depth::Eight,
            planes: Vec::new(),
        };
        for (channel, name) in ["R", "G", "B", "A"].iter().enumerate() {
            let mut plane = Plane {
                name,
                samples: Vec::with_capacity(width as usize * height as usize),
            };
            for index in 0..width as usize * height as usize {
                let byte = bytes.get(index * 4 + channel).copied().unwrap_or(0);
                plane.samples.push(byte as f32 / 255.0);
            }
            image.planes.push(plane);
        }
        image
    }
}

/// Read a sample with the edge pixel repeated.
fn sample_clamped(plane: &Plane, width: u32, height: u32, x: i32, y: i32) -> f32 {
    if plane.samples.is_empty() {
        return 0.0;
    }
    let x = x.clamp(0, width as i32 - 1) as usize;
    let y = y.clamp(0, height as i32 - 1) as usize;
    plane
        .samples
        .get(y * width as usize + x)
        .copied()
        .unwrap_or(0.0)
}

/// A bilinear sample at a fractional pixel position, clamped at the edges.
fn bilinear(plane: &Plane, width: u32, height: u32, x: f32, y: f32) -> f32 {
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let (x0, y0) = (x0 as i32, y0 as i32);
    let top = sample_clamped(plane, width, height, x0, y0) * (1.0 - fx)
        + sample_clamped(plane, width, height, x0 + 1, y0) * fx;
    let bottom = sample_clamped(plane, width, height, x0, y0 + 1) * (1.0 - fx)
        + sample_clamped(plane, width, height, x0 + 1, y0 + 1) * fx;
    top * (1.0 - fy) + bottom * fy
}

/// The nearest sample to a fractional pixel position, clamped at the edges.
fn nearest(plane: &Plane, width: u32, height: u32, x: f32, y: f32) -> f32 {
    sample_clamped(plane, width, height, x.round() as i32, y.round() as i32)
}

/// The luma of a colour, the Rec.709 weights the app uses elsewhere.
fn luma(color: [f32; 4]) -> f32 {
    0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2]
}

// ---- the node set -------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopKind {
    Constant,
    Ramp,
    Noise,
    File,
    RopFileOutput,
    Render,
    ColorCorrect,
    Blur,
    Sharpen,
    Composite,
    Transform2D,
    Crop,
    Resize,
    Switch,
    Merge,
    Subnet,
    VexGenerator,
    VexFilter,
}

impl CopKind {
    pub const ALL: [CopKind; 18] = [
        CopKind::Constant,
        CopKind::Ramp,
        CopKind::Noise,
        CopKind::File,
        CopKind::RopFileOutput,
        CopKind::Render,
        CopKind::ColorCorrect,
        CopKind::Blur,
        CopKind::Sharpen,
        CopKind::Composite,
        CopKind::Transform2D,
        CopKind::Crop,
        CopKind::Resize,
        CopKind::Switch,
        CopKind::Merge,
        CopKind::Subnet,
        CopKind::VexGenerator,
        CopKind::VexFilter,
    ];

    pub fn name(self) -> &'static str {
        match self {
            CopKind::Constant => "Constant",
            CopKind::Ramp => "Ramp",
            CopKind::Noise => "Noise",
            CopKind::File => "File",
            CopKind::RopFileOutput => "ROP File Output",
            CopKind::Render => "Render",
            CopKind::ColorCorrect => "Color Correct",
            CopKind::Blur => "Blur",
            CopKind::Sharpen => "Sharpen",
            CopKind::Composite => "Composite",
            CopKind::Transform2D => "Transform 2D",
            CopKind::Crop => "Crop",
            CopKind::Resize => "Resize",
            CopKind::Switch => "Switch",
            CopKind::Merge => "Merge",
            CopKind::Subnet => "Subnet",
            CopKind::VexGenerator => "VEX Generator",
            CopKind::VexFilter => "VEX Filter",
        }
    }

    pub fn from_name(name: &str) -> Option<CopKind> {
        let wanted = name.trim();
        if wanted.eq_ignore_ascii_case("Color") {
            return Some(CopKind::ColorCorrect);
        }
        if wanted.eq_ignore_ascii_case("Transform") {
            return Some(CopKind::Transform2D);
        }
        CopKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.name().eq_ignore_ascii_case(wanted))
    }

    pub fn is_known(name: &str) -> bool {
        CopKind::from_name(name).is_some()
    }

    pub fn input_names(self) -> &'static [&'static str] {
        match self {
            CopKind::Constant
            | CopKind::Ramp
            | CopKind::Noise
            | CopKind::File
            | CopKind::Render
            | CopKind::VexGenerator => &[],
            CopKind::Composite => &["bg", "fg", "mask"],
            CopKind::Switch => &["a", "b"],
            CopKind::Merge => &["a", "b", "c", "d"],
            _ => &["input"],
        }
    }

    /// The stored values a fresh node starts with.
    pub fn defaults(self) -> Vec<f32> {
        match self {
            // Red, green, blue, alpha, depth, planes.
            CopKind::Constant => vec![0.0, 0.0, 0.0, 1.0, 0.0, 2.0],
            // Axis, interpolation, from colour, to colour.
            CopKind::Ramp => vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            // Amplitude, frequency, seed, type.
            CopKind::Noise => vec![1.0, 4.0, 0.0, 0.0],
            CopKind::File | CopKind::RopFileOutput => Vec::new(),
            // Width, height.
            CopKind::Render => vec![256.0, 256.0],
            // Brightness, contrast, gamma, saturation.
            CopKind::ColorCorrect => vec![1.0, 1.0, 1.0, 1.0],
            CopKind::Blur => vec![1.0],
            // Amount, radius in pixels.
            CopKind::Sharpen => vec![0.5, 1.0],
            // Operation, opacity.
            CopKind::Composite => vec![0.0, 1.0],
            // Translate X, translate Y, rotate, scale, filter.
            CopKind::Transform2D => vec![0.0, 0.0, 0.0, 1.0, 0.0],
            // X0, Y0, X1, Y1: a zero X1 or Y1 means the input's edge.
            CopKind::Crop => vec![0.0, 0.0, 0.0, 0.0],
            CopKind::Resize => vec![512.0, 512.0],
            CopKind::Switch => vec![0.0],
            CopKind::Merge | CopKind::Subnet | CopKind::VexGenerator | CopKind::VexFilter => {
                Vec::new()
            }
        }
    }

    pub fn value_labels(self) -> &'static [&'static str] {
        match self {
            CopKind::Constant => &["Red", "Green", "Blue", "Alpha", "Depth", "Planes"],
            CopKind::Ramp => &[
                "Axis",
                "Interpolation",
                "From R",
                "From G",
                "From B",
                "To R",
                "To G",
                "To B",
            ],
            CopKind::Noise => &["Amplitude", "Frequency", "Seed", "Type"],
            CopKind::File
            | CopKind::RopFileOutput
            | CopKind::Merge
            | CopKind::Subnet
            | CopKind::VexGenerator
            | CopKind::VexFilter => &[],
            CopKind::Render => &["Width", "Height"],
            CopKind::ColorCorrect => &["Brightness", "Contrast", "Gamma", "Saturation"],
            CopKind::Blur => &["Radius (px)"],
            CopKind::Sharpen => &["Amount", "Radius (px)"],
            CopKind::Composite => &["Operation", "Opacity"],
            CopKind::Transform2D => &["Translate X", "Translate Y", "Rotate", "Scale", "Filter"],
            CopKind::Crop => &["X0", "Y0", "X1", "Y1"],
            CopKind::Resize => &["Width", "Height"],
            CopKind::Switch => &["Input"],
        }
    }

    pub fn value_choice(self, index: usize) -> Option<&'static [&'static str]> {
        match (self, index) {
            (CopKind::Constant, 5) => Some(&["RGB", "RGBA", "RGBA + depth", "RGBA + mask"]),
            (CopKind::Ramp, 0) => Some(&["U (across)", "V (down)"]),
            (CopKind::Ramp, 1) => Some(&["Linear", "Smooth"]),
            (CopKind::Noise, 3) => Some(&["Mono", "RGB"]),
            (CopKind::Composite, 0) => Some(&["Over", "Add", "Multiply", "Screen"]),
            (CopKind::Transform2D, 4) => Some(&["Bilinear", "Nearest"]),
            _ => None,
        }
    }

    /// The text field a node keeps: a path for File and ROP File Output, the
    /// nested graph for a Subnet.
    pub fn text_label(self) -> Option<&'static str> {
        match self {
            CopKind::File | CopKind::RopFileOutput => Some("Path"),
            CopKind::Render => Some("SOP node"),
            CopKind::Subnet => Some("Nested graph"),
            CopKind::VexGenerator | CopKind::VexFilter => Some("VEXpression"),
            _ => None,
        }
    }

    /// The name a node takes in the pane when it has no given name.
    pub fn default_name(self) -> &'static str {
        match self {
            CopKind::Constant => "constant",
            CopKind::Ramp => "ramp",
            CopKind::Noise => "noise",
            CopKind::File => "file",
            CopKind::RopFileOutput => "rop",
            CopKind::Render => "render",
            CopKind::ColorCorrect => "correct",
            CopKind::Blur => "blur",
            CopKind::Sharpen => "sharpen",
            CopKind::Composite => "composite",
            CopKind::Transform2D => "transform",
            CopKind::Crop => "crop",
            CopKind::Resize => "resize",
            CopKind::Switch => "switch",
            CopKind::Merge => "merge",
            CopKind::Subnet => "subnet",
            CopKind::VexGenerator => "vexgen",
            CopKind::VexFilter => "vexfilter",
        }
    }
}

fn value(values: &[f32], index: usize, fallback: f32) -> f32 {
    values.get(index).copied().unwrap_or(fallback)
}

// ---- the graph ----------------------------------------------------------------

/// One COP node: its kind, an optional name, one wire per input, its stored
/// values and its text field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CopNode {
    pub id: u32,
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub inputs: Vec<Option<u32>>,
    #[serde(default)]
    pub values: Vec<f32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
}

impl CopNode {
    pub fn kind_of(&self) -> Option<CopKind> {
        CopKind::from_name(&self.kind)
    }

    pub fn input(&self, slot: usize) -> Option<u32> {
        self.inputs.get(slot).copied().flatten()
    }

    pub fn label(&self) -> String {
        let name = self.name.trim();
        if name.is_empty() {
            self.kind_of()
                .map(|kind| kind.default_name().to_string())
                .unwrap_or_else(|| "cop".to_string())
        } else {
            name.to_string()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Graph {
    #[serde(default)]
    pub nodes: Vec<CopNode>,
    /// The node whose picture leaves the network.
    #[serde(default)]
    pub output: Option<u32>,
}

impl Graph {
    pub fn parse(text: &str) -> Result<Graph, String> {
        if text.trim().is_empty() {
            return Ok(Graph::default_graph());
        }
        let graph: Graph = serde_json::from_str(text)
            .map_err(|error| format!("COP Network could not read its graph: {error}"))?;
        for node in &graph.nodes {
            if !CopKind::is_known(&node.kind) {
                return Err(format!(
                    "COP Network has no node called {} (node {})",
                    node.kind, node.id
                ));
            }
        }
        Ok(graph)
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The graph a fresh node starts with: a ramp, a noise over it, and a
    /// colour correction of the result.
    pub fn default_graph() -> Graph {
        Graph {
            nodes: vec![
                CopNode {
                    id: 1,
                    kind: "Ramp".to_string(),
                    name: "ramp".to_string(),
                    inputs: vec![],
                    values: CopKind::Ramp.defaults(),
                    text: String::new(),
                },
                CopNode {
                    id: 2,
                    kind: "Noise".to_string(),
                    name: "noise".to_string(),
                    inputs: vec![],
                    values: vec![0.4, 8.0, 3.0, 0.0],
                    text: String::new(),
                },
                CopNode {
                    id: 3,
                    kind: "Composite".to_string(),
                    name: "comp".to_string(),
                    inputs: vec![Some(1), Some(2)],
                    values: vec![0.0, 0.5],
                    text: String::new(),
                },
            ],
            output: Some(3),
        }
    }

    pub fn node(&self, id: u32) -> Option<&CopNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn node_mut(&mut self, id: u32) -> Option<&mut CopNode> {
        self.nodes.iter_mut().find(|node| node.id == id)
    }

    pub fn next_id(&self) -> u32 {
        self.nodes.iter().map(|node| node.id).max().unwrap_or(0) + 1
    }

    pub fn output_node(&self) -> Option<u32> {
        self.output
            .filter(|id| self.node(*id).is_some())
            .or_else(|| self.nodes.last().map(|node| node.id))
    }

    /// Add a node, wired to the newest node with a free input, and make it the
    /// output, the way a COP network picks up the node you just made.
    pub fn add(&mut self, kind: CopKind) -> u32 {
        let id = self.next_id();
        let mut node = CopNode {
            id,
            kind: kind.name().to_string(),
            name: String::new(),
            inputs: vec![None; kind.input_names().len()],
            values: kind.defaults(),
            text: match kind {
                CopKind::VexGenerator => "@Cd = { $U, $V, 0.5 }; @A = 1.0;".to_string(),
                CopKind::VexFilter => "@Cd = @Cd * 0.5; @A = @A * 0.5;".to_string(),
                CopKind::Render => "Torus".to_string(),
                _ => String::new(),
            },
        };
        if let Some(previous) = self.nodes.last().map(|node| node.id) {
            for slot in 0..node.inputs.len() {
                node.inputs[slot] = Some(previous);
            }
        }
        self.nodes.push(node);
        self.output = Some(id);
        id
    }

    pub fn remove(&mut self, id: u32) {
        self.nodes.retain(|node| node.id != id);
        for node in &mut self.nodes {
            for slot in &mut node.inputs {
                if *slot == Some(id) {
                    *slot = None;
                }
            }
        }
        if self.output == Some(id) {
            self.output = self.nodes.last().map(|node| node.id);
        }
    }

    /// Wire input `slot` of `node` to `source`, or clear it. A wire that would
    /// close a loop is refused.
    pub fn connect(&mut self, node: u32, slot: usize, source: Option<u32>) {
        let source = match source {
            Some(source)
                if source != node && self.node(source).is_some() && !self.reaches(source, node) =>
            {
                Some(source)
            }
            _ => None,
        };
        let Some(target) = self.node_mut(node) else {
            return;
        };
        if target.inputs.len() <= slot {
            target.inputs.resize(slot + 1, None);
        }
        target.inputs[slot] = source;
    }

    pub fn candidates(&self, node: u32, _slot: usize) -> Vec<u32> {
        self.nodes
            .iter()
            .filter(|candidate| candidate.id != node)
            .filter(|candidate| !self.reaches(candidate.id, node))
            .map(|candidate| candidate.id)
            .collect()
    }

    fn reaches(&self, from: u32, target: u32) -> bool {
        let mut stack = vec![from];
        let mut seen = Vec::new();
        while let Some(id) = stack.pop() {
            if id == target {
                return true;
            }
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            if let Some(node) = self.node(id) {
                stack.extend(node.inputs.iter().flatten().copied());
            }
        }
        false
    }

    pub fn compile(&self) -> Result<Program, String> {
        if self.nodes.is_empty() {
            return Err("COP Network has no nodes".to_string());
        }
        let mut order: Vec<u32> = Vec::with_capacity(self.nodes.len());
        let mut state: std::collections::BTreeMap<u32, u8> = std::collections::BTreeMap::new();
        for node in &self.nodes {
            self.visit(node.id, &mut state, &mut order)?;
        }
        let mut index: std::collections::BTreeMap<u32, usize> = std::collections::BTreeMap::new();
        for (slot, id) in order.iter().enumerate() {
            index.insert(*id, slot);
        }
        let mut steps = Vec::with_capacity(order.len());
        for id in &order {
            let node = self
                .node(*id)
                .ok_or_else(|| format!("COP Network lost node {id}"))?;
            let kind = node
                .kind_of()
                .ok_or_else(|| format!("COP Network has no node called {}", node.kind))?;
            let mut inputs = Vec::with_capacity(kind.input_names().len());
            for slot in 0..kind.input_names().len() {
                inputs.push(node.input(slot).map(|source| index[&source]));
            }
            steps.push(Step {
                id: *id,
                kind,
                values: node.values.clone(),
                text: node.text.clone(),
                inputs,
            });
        }
        let output = self
            .output_node()
            .and_then(|id| index.get(&id).copied())
            .ok_or_else(|| "COP Network has no output node".to_string())?;
        Ok(Program { steps, output })
    }

    fn visit(
        &self,
        id: u32,
        state: &mut std::collections::BTreeMap<u32, u8>,
        order: &mut Vec<u32>,
    ) -> Result<(), String> {
        match state.get(&id).copied() {
            Some(2) => return Ok(()),
            Some(_) => {
                return Err(format!(
                    "COP Network has a loop through node {id}; a wire cannot feed itself"
                ));
            }
            None => {}
        }
        let node = self
            .node(id)
            .ok_or_else(|| format!("COP Network is wired to node {id}, which is missing"))?;
        state.insert(id, 1);
        for source in node.inputs.iter().flatten().copied() {
            self.visit(source, state, order)?;
        }
        state.insert(id, 2);
        order.push(id);
        Ok(())
    }
}

// ---- the compiled program -----------------------------------------------------

#[derive(Clone, Debug)]
struct Step {
    id: u32,
    kind: CopKind,
    values: Vec<f32>,
    text: String,
    inputs: Vec<Option<usize>>,
}

#[derive(Clone, Debug)]
pub struct Program {
    steps: Vec<Step>,
    output: usize,
}

impl Program {
    pub fn steps(&self) -> usize {
        self.steps.len()
    }
}

// ---- settings and the report --------------------------------------------------

/// The size a network cooks at. Generators use it; a filter keeps whatever size
/// its input has.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub name: String,
    pub width: u32,
    pub height: u32,
}

impl Settings {
    pub fn from_values(values: &Values) -> Settings {
        Settings {
            name: values.string(P_NAME).to_string(),
            width: values.iv(P_WIDTH).clamp(1, 8192) as u32,
            height: values.iv(P_HEIGHT).clamp(1, 8192) as u32,
        }
    }
}

pub const P_NAME: usize = 0;
pub const P_WIDTH: usize = 1;
pub const P_HEIGHT: usize = 2;
pub const P_GRAPH: usize = 3;

/// One plane of the last cook, summarised for the pane.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaneReport {
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub mean: f32,
}

/// What the last cook did.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub width: u32,
    pub height: u32,
    pub depth: Depth,
    pub nodes: usize,
    pub steps: usize,
    pub milliseconds: f32,
    pub planes: Vec<PlaneReport>,
    /// Files a ROP File Output node wrote on this cook.
    pub writes: Vec<String>,
}

thread_local! {
    static LAST_REPORT: RefCell<Option<Report>> = const { RefCell::new(None) };
    static LAST_IMAGE: RefCell<Option<Image>> = const { RefCell::new(None) };
    static LAST_PREVIEWS: RefCell<Vec<(u32, Image)>> = const { RefCell::new(Vec::new()) };
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static LAST_VEX_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn last_report() -> Option<Report> {
    LAST_REPORT.with(|report| report.borrow().clone())
}

pub fn last_image() -> Option<Image> {
    LAST_IMAGE.with(|image| image.borrow().clone())
}

/// The picture each COP node produced during the last cook, for live pane
/// thumbnails. A node that could not cook is left out.
pub fn previews() -> Vec<(u32, Image)> {
    LAST_PREVIEWS.with(|previews| previews.borrow().clone())
}

/// Run each node as its own output to make a thumbnail per node.
pub fn node_previews(graph: &Graph, settings: &Settings) -> Vec<(u32, Image)> {
    let mut out = Vec::new();
    for node in &graph.nodes {
        let mut single = graph.clone();
        single.output = Some(node.id);
        if let Ok((image, _)) = run(&single, settings) {
            out.push((node.id, image));
        }
    }
    out
}

pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

/// The last VEX COP error, or `None` when the last snippet ran cleanly.
pub fn last_vex_error() -> Option<String> {
    LAST_VEX_ERROR.with(|error| error.borrow().clone())
}

fn record_vex_error(message: &str) {
    LAST_VEX_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
}

fn clear_vex_error() {
    LAST_VEX_ERROR.with(|slot| *slot.borrow_mut() = None);
}

fn plane_stats(image: &Image) -> Vec<PlaneReport> {
    image
        .planes
        .iter()
        .map(|plane| {
            let mut min = f32::MAX;
            let mut max = f32::MIN;
            let mut total = 0.0f64;
            for sample in &plane.samples {
                min = min.min(*sample);
                max = max.max(*sample);
                total += *sample as f64;
            }
            let count = plane.samples.len().max(1) as f64;
            PlaneReport {
                name: plane.name.to_string(),
                min: if plane.samples.is_empty() { 0.0 } else { min },
                max: if plane.samples.is_empty() { 0.0 } else { max },
                mean: (total / count) as f32,
            }
        })
        .collect()
}

// ---- the cook -----------------------------------------------------------------

/// Cook a graph at a size.
pub fn run(graph: &Graph, settings: &Settings) -> Result<(Image, Report), String> {
    clear_vex_error();
    let program = graph.compile()?;
    let started = Instant::now();
    let mut writes = Vec::new();
    let image = run_program(&program, settings, None, 0, &mut writes)?;
    let milliseconds = started.elapsed().as_secs_f32() * 1000.0;
    let report = Report {
        width: image.width,
        height: image.height,
        depth: image.depth,
        nodes: graph.nodes.len(),
        steps: program.steps(),
        milliseconds,
        planes: plane_stats(&image),
        writes,
    };
    Ok((image, report))
}

fn run_program(
    program: &Program,
    settings: &Settings,
    base: Option<&Image>,
    depth: u32,
    writes: &mut Vec<String>,
) -> Result<Image, String> {
    // How many steps read each result, so an image can be dropped as soon as
    // the last reader has run.
    let mut uses = vec![0usize; program.steps.len()];
    for step in &program.steps {
        for source in step.inputs.iter().flatten() {
            uses[*source] += 1;
        }
    }
    let mut results: Vec<Option<Image>> = Vec::with_capacity(program.steps.len());
    for step in &program.steps {
        let mut inputs: Vec<Option<&Image>> = Vec::with_capacity(step.inputs.len());
        for source in &step.inputs {
            inputs.push(source.and_then(|slot| results.get(slot).and_then(Option::as_ref)));
        }
        let image = eval_step(step, &inputs, settings, base, depth, writes)?;
        for source in step.inputs.iter().flatten() {
            if let Some(count) = uses.get_mut(*source) {
                *count = count.saturating_sub(1);
                if *count == 0 && *source != program.output {
                    results[*source] = None;
                }
            }
        }
        results.push(Some(image));
    }
    results
        .into_iter()
        .nth(program.output)
        .flatten()
        .ok_or_else(|| "COP Network cooked no picture".to_string())
}

/// The image on an input, or the network's own input for a Subnet's unfed
/// first slot.
fn input_or<'a>(
    inputs: &[Option<&'a Image>],
    slot: usize,
    base: Option<&'a Image>,
) -> Option<&'a Image> {
    inputs
        .get(slot)
        .copied()
        .flatten()
        .or(if slot == 0 { base } else { None })
}

fn needed<'a>(
    inputs: &[Option<&'a Image>],
    slot: usize,
    base: Option<&'a Image>,
    step: &Step,
) -> Result<&'a Image, String> {
    input_or(inputs, slot, base).ok_or_else(|| {
        format!(
            "COP node {} ({}) has no image on its {} input",
            step.id,
            step.kind.name(),
            step.kind
                .input_names()
                .get(slot)
                .copied()
                .unwrap_or("first")
        )
    })
}

fn eval_step(
    step: &Step,
    inputs: &[Option<&Image>],
    settings: &Settings,
    base: Option<&Image>,
    depth: u32,
    writes: &mut Vec<String>,
) -> Result<Image, String> {
    let values = &step.values;
    match step.kind {
        CopKind::Constant => {
            let (width, height) = (settings.width, settings.height);
            let color = [
                value(values, 0, 0.0),
                value(values, 1, 0.0),
                value(values, 2, 0.0),
                value(values, 3, 1.0),
            ];
            let depth_value = value(values, 4, 0.0);
            let names: &[&'static str] = match value(values, 5, 2.0) as usize {
                0 => &["R", "G", "B"],
                1 => &["R", "G", "B", "A"],
                2 => &["R", "G", "B", "A", "depth"],
                _ => &["R", "G", "B", "A", "mask"],
            };
            let mut image = Image {
                width,
                height,
                depth: Depth::Float,
                planes: Vec::with_capacity(names.len()),
            };
            for name in names {
                let fill = match *name {
                    "R" => color[0],
                    "G" => color[1],
                    "B" => color[2],
                    "A" => color[3],
                    "depth" => depth_value,
                    _ => 1.0,
                };
                image.add_plane(name, fill);
            }
            Ok(image)
        }
        CopKind::Ramp => {
            let (width, height) = (settings.width, settings.height);
            let down = value(values, 0, 0.0) >= 0.5;
            let smooth = value(values, 1, 0.0) >= 0.5;
            let from = [
                value(values, 2, 0.0),
                value(values, 3, 0.0),
                value(values, 4, 0.0),
            ];
            let to = [
                value(values, 5, 1.0),
                value(values, 6, 1.0),
                value(values, 7, 1.0),
            ];
            let mut image = Image::new(width, height, Depth::Float);
            for y in 0..height {
                for x in 0..width {
                    let span = if down { height } else { width };
                    let step = if down { y } else { x };
                    let mut t = if span <= 1 {
                        0.0
                    } else {
                        step as f32 / (span - 1) as f32
                    };
                    if smooth {
                        t = t * t * (3.0 - 2.0 * t);
                    }
                    for (index, name) in ["R", "G", "B"].iter().enumerate() {
                        image.set(name, x, y, from[index] + (to[index] - from[index]) * t);
                    }
                    image.set("A", x, y, 1.0);
                }
            }
            Ok(image)
        }
        CopKind::Noise => {
            let (width, height) = (settings.width, settings.height);
            let amplitude = value(values, 0, 1.0);
            let frequency = value(values, 1, 4.0).max(0.0);
            let seed = value(values, 2, 0.0) as i32 as u32;
            let rgb = value(values, 3, 0.0) >= 0.5;
            let mut image = Image::new(width, height, Depth::Float);
            for y in 0..height {
                for x in 0..width {
                    let u = x as f32 / width as f32 * frequency;
                    let v = y as f32 / height as f32 * frequency;
                    let mono = value_noise(seed, u, v);
                    for (index, name) in ["R", "G", "B"].iter().enumerate() {
                        let sample = if rgb {
                            value_noise(seed.wrapping_add(index as u32 * 7919), u, v)
                        } else {
                            mono
                        };
                        image.set(name, x, y, amplitude * sample);
                    }
                    image.set("A", x, y, 1.0);
                }
            }
            Ok(image)
        }
        CopKind::File => {
            let path = step.text.trim();
            if path.is_empty() {
                return Err(format!("COP node {} (File) needs a path", step.id));
            }
            read_png(&PathBuf::from(path))
        }
        CopKind::RopFileOutput => {
            let image = needed(inputs, 0, base, step)?;
            let path = step.text.trim();
            if path.is_empty() {
                return Err(format!(
                    "COP node {} (ROP File Output) needs a path",
                    step.id
                ));
            }
            write_png(&PathBuf::from(path), image)?;
            writes.push(path.to_string());
            Ok(image.clone())
        }
        CopKind::Render => {
            let soppath = if step.text.trim().is_empty() {
                "Torus"
            } else {
                step.text.trim()
            };
            let width = value(values, 0, settings.width as f32).max(1.0) as u32;
            let height = value(values, 1, settings.height as f32).max(1.0) as u32;
            let frame = (crate::vex::current_time() * 24.0).round().max(1.0) as u32;
            let rendered = crate::top::render_sop_frame(soppath, 0.0, frame, width, height)?;
            let mut image = Image::new(rendered.width, rendered.height, Depth::Float);
            for y in 0..rendered.height {
                for x in 0..rendered.width {
                    let color = rendered.at(x, y);
                    image.set("R", x, y, color.x);
                    image.set("G", x, y, color.y);
                    image.set("B", x, y, color.z);
                    image.set("A", x, y, 1.0);
                }
            }
            Ok(image)
        }
        CopKind::ColorCorrect => {
            let image = needed(inputs, 0, base, step)?;
            Ok(color_correct(
                image,
                value(values, 0, 1.0),
                value(values, 1, 1.0),
                value(values, 2, 1.0),
                value(values, 3, 1.0),
            ))
        }
        CopKind::Blur => {
            let image = needed(inputs, 0, base, step)?;
            Ok(blur(image, value(values, 0, 1.0)))
        }
        CopKind::Sharpen => {
            let image = needed(inputs, 0, base, step)?;
            Ok(sharpen(image, value(values, 0, 0.5), value(values, 1, 1.0)))
        }
        CopKind::Composite => {
            let background = needed(inputs, 0, base, step)?;
            let foreground = needed(inputs, 1, None, step)?;
            let mask = input_or(inputs, 2, None);
            Ok(composite_with_mask(
                background,
                foreground,
                mask,
                value(values, 0, 0.0) as usize,
                value(values, 1, 1.0),
            ))
        }
        CopKind::Transform2D => {
            let image = needed(inputs, 0, base, step)?;
            Ok(transform(
                image,
                value(values, 0, 0.0),
                value(values, 1, 0.0),
                value(values, 2, 0.0).to_radians(),
                value(values, 3, 1.0),
                value(values, 4, 0.0) >= 0.5,
            ))
        }
        CopKind::Crop => {
            let image = needed(inputs, 0, base, step)?;
            let x0 = value(values, 0, 0.0).max(0.0) as u32;
            let y0 = value(values, 1, 0.0).max(0.0) as u32;
            let x1 = value(values, 2, 0.0);
            let y1 = value(values, 3, 0.0);
            let x1 = if x1 <= 0.0 {
                image.width
            } else {
                (x1 as u32).max(x0).min(image.width)
            };
            let y1 = if y1 <= 0.0 {
                image.height
            } else {
                (y1 as u32).max(y0).min(image.height)
            };
            if x1 <= x0 || y1 <= y0 {
                return Err(format!("COP node {} (Crop) selects no pixels", step.id));
            }
            Ok(crop(image, x0, y0, x1, y1))
        }
        CopKind::Resize => {
            let image = needed(inputs, 0, base, step)?;
            let width = value(values, 0, 512.0).max(1.0) as u32;
            let height = value(values, 1, 512.0).max(1.0) as u32;
            Ok(image.resampled(width, height))
        }
        CopKind::Switch => {
            let index = value(values, 0, 0.0) as usize;
            let picked =
                inputs
                    .get(index)
                    .copied()
                    .flatten()
                    .or(if index == 0 { base } else { None });
            picked.cloned().ok_or_else(|| {
                format!(
                    "COP node {} (Switch) has no image on input {}",
                    step.id, index
                )
            })
        }
        CopKind::Merge => {
            let mut merged: Option<Image> = None;
            for slot in 0..step.inputs.len() {
                let Some(image) = input_or(inputs, slot, base) else {
                    continue;
                };
                match &mut merged {
                    None => merged = Some(image.clone()),
                    Some(target) => {
                        let (width, height) = (target.width, target.height);
                        let source = if image.width == width && image.height == height {
                            image.clone()
                        } else {
                            image.resampled(width, height)
                        };
                        for plane in source.planes {
                            if !target.has_plane(plane.name) {
                                target.planes.push(plane);
                            }
                        }
                    }
                }
            }
            merged.ok_or_else(|| format!("COP node {} (Merge) has no input", step.id))
        }
        CopKind::VexGenerator | CopKind::VexFilter => {
            match eval_vex_cop(step, inputs, settings, base) {
                Ok(image) => Ok(image),
                Err(error) => {
                    record_vex_error(&error);
                    Err(format!(
                        "COP node {} ({}): {error}",
                        step.id,
                        step.kind.name()
                    ))
                }
            }
        }
        CopKind::Subnet => {
            if depth >= 8 {
                return Err("COP Network nests Subnets too deeply".to_string());
            }
            if step.text.trim().is_empty() {
                // An empty Subnet is a pass through, not the default graph.
                return input_or(inputs, 0, base).cloned().ok_or_else(|| {
                    format!(
                        "COP node {} (Subnet) has no nested graph and no input",
                        step.id
                    )
                });
            }
            let nested = Graph::parse(&step.text)?;
            let program = nested.compile()?;
            let picture = input_or(inputs, 0, base);
            run_program(&program, settings, picture, depth + 1, writes)
        }
    }
}

/// Run one VEX COP step. The generator makes a new picture at the cook size;
/// the filter keeps its input resolution and every extra plane. A failed
/// snippet returns an error and no picture, so the input image stays unchanged.
fn eval_vex_cop(
    step: &Step,
    inputs: &[Option<&Image>],
    settings: &Settings,
    base: Option<&Image>,
) -> Result<Image, String> {
    let filter = step.kind == CopKind::VexFilter;
    let source = if filter {
        Some(input_or(inputs, 0, base).ok_or_else(|| "has no image on its input".to_string())?)
    } else {
        None
    };
    let (width, height) = match source {
        Some(image) => (image.width, image.height),
        None => (settings.width, settings.height),
    };
    let input_pixels: Option<Vec<[f32; 4]>> = source.map(|image| {
        let mut pixels = Vec::with_capacity(image.pixels());
        for y in 0..image.height {
            for x in 0..image.width {
                pixels.push(image.color(x, y));
            }
        }
        pixels
    });
    let node = if filter {
        "VEX Filter"
    } else {
        "VEX Generator"
    };
    let output = crate::vex::run_cop(
        &step.text,
        width,
        height,
        input_pixels.as_deref(),
        crate::vex::current_time(),
        node,
    )
    .map_err(|error| cop_vex_error(error, width))?;
    let mut image = match source {
        Some(input) => input.clone(),
        None => Image::new(width, height, Depth::Float),
    };
    for y in 0..height {
        for x in 0..width {
            let pixel = output
                .get(y as usize * width as usize + x as usize)
                .copied()
                .unwrap_or([0.0, 0.0, 0.0, 1.0]);
            for (index, name) in ["R", "G", "B", "A"].iter().enumerate() {
                if image.has_plane(name) {
                    image.set(name, x, y, pixel[index]);
                }
            }
        }
    }
    Ok(image)
}

fn cop_vex_error(error: crate::vex::VexError, width: u32) -> String {
    match error {
        crate::vex::VexError::Runtime {
            message,
            element: Some(index),
            ..
        } => format!(
            "pixel ({}, {}): {message}",
            index % width.max(1) as usize,
            index / width.max(1) as usize
        ),
        other => other.to_string(),
    }
}

// ---- the operators ------------------------------------------------------------

/// Value noise: hashed lattice values, smoothly interpolated.
fn value_noise(seed: u32, x: f32, y: f32) -> f32 {
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let (x0, y0) = (x0 as i32, y0 as i32);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let corner = |ix: i32, iy: i32| hash_lattice(seed, ix, iy);
    let top = corner(x0, y0) * (1.0 - sx) + corner(x0 + 1, y0) * sx;
    let bottom = corner(x0, y0 + 1) * (1.0 - sx) + corner(x0 + 1, y0 + 1) * sx;
    top * (1.0 - sy) + bottom * sy
}

/// A hash of a lattice point to a number from 0 to 1.
fn hash_lattice(seed: u32, x: i32, y: i32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(0x8DA6_B343)
        .wrapping_add((y as u32).wrapping_mul(0xD816_3841))
        .wrapping_add(seed.wrapping_mul(0xCB1A_B31F));
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0x00FF_FFFF) as f32 / 16_777_215.0
}

/// Brightness, then contrast about 0.5, then gamma, then saturation about the
/// luma. Only the colour planes change.
fn color_correct(
    image: &Image,
    brightness: f32,
    contrast: f32,
    gamma: f32,
    saturation: f32,
) -> Image {
    let mut out = image.clone();
    for y in 0..image.height {
        for x in 0..image.width {
            let mut color = image.color(x, y);
            for channel in color.iter_mut().take(3) {
                let mut sample = *channel;
                sample *= brightness;
                sample = (sample - 0.5) * contrast + 0.5;
                if gamma > 0.0 && (gamma - 1.0).abs() > 1e-6 {
                    sample = sample.signum() * sample.abs().powf(1.0 / gamma);
                }
                *channel = sample;
            }
            let luma = luma(color);
            for channel in color.iter_mut().take(3) {
                *channel = luma + (*channel - luma) * saturation;
            }
            for (index, name) in ["R", "G", "B"].iter().enumerate() {
                out.set(name, x, y, color[index]);
            }
        }
    }
    out
}

/// A separable Gaussian blur with a radius in pixels.
fn blur(image: &Image, radius: f32) -> Image {
    let radius = radius.clamp(0.0, 256.0).round() as usize;
    if radius == 0 {
        return image.clone();
    }
    let sigma = radius as f32 / 3.0;
    let mut weights = Vec::with_capacity(radius + 1);
    for d in 0..=radius {
        let d = d as f32;
        weights.push((-d * d / (2.0 * sigma * sigma)).exp());
    }
    let total = weights[0] + 2.0 * weights[1..].iter().sum::<f32>();
    for weight in &mut weights {
        *weight /= total;
    }

    let (width, height) = (image.width, image.height);
    let mut out = image.clone();
    let mut horizontal = vec![0.0f32; image.pixels()];
    for plane in &image.planes {
        // Across first, into the scratch row buffer.
        for y in 0..height as usize {
            for x in 0..width as usize {
                let mut sum = plane.samples[y * width as usize + x] * weights[0];
                for d in 1..=radius {
                    let left = x as i32 - d as i32;
                    let right = x as i32 + d as i32;
                    let left = left.clamp(0, width as i32 - 1) as usize;
                    let right = right.clamp(0, width as i32 - 1) as usize;
                    sum += (plane.samples[y * width as usize + left]
                        + plane.samples[y * width as usize + right])
                        * weights[d];
                }
                horizontal[y * width as usize + x] = sum;
            }
        }
        // Then down, from the scratch buffer.
        let target = out
            .plane_mut(plane.name)
            .expect("every plane came from this image");
        for y in 0..height as usize {
            for x in 0..width as usize {
                let mut sum = horizontal[y * width as usize + x] * weights[0];
                for d in 1..=radius {
                    let up = (y as i32 - d as i32).clamp(0, height as i32 - 1) as usize;
                    let down = (y as i32 + d as i32).clamp(0, height as i32 - 1) as usize;
                    sum += (horizontal[up * width as usize + x]
                        + horizontal[down * width as usize + x])
                        * weights[d];
                }
                target.samples[y * width as usize + x] = sum;
            }
        }
    }
    out
}

/// Unsharp mask: `original + amount * (original - blur(original))`, clamped
/// to the 0..1 range for every plane, including alpha and extra planes.
fn sharpen(image: &Image, amount: f32, radius: f32) -> Image {
    let amount = amount.max(0.0);
    if amount == 0.0 {
        return image.clone();
    }
    let blurred = blur(image, radius);
    let mut out = image.clone();
    for plane in &image.planes {
        let Some(soft) = blurred.plane(plane.name) else {
            continue;
        };
        let Some(target) = out.plane_mut(plane.name) else {
            continue;
        };
        for index in 0..plane.samples.len() {
            let original = plane.samples[index];
            let blur_value = soft.samples.get(index).copied().unwrap_or(original);
            target.samples[index] = (original + amount * (original - blur_value)).clamp(0.0, 1.0);
        }
    }
    out
}

/// Composite a foreground over a background with straight alpha.
fn composite(background: &Image, foreground: &Image, operation: usize, opacity: f32) -> Image {
    composite_with_mask(background, foreground, None, operation, opacity)
}

/// Composite with an optional mask image. The mask's luma times its alpha
/// scales the foreground's alpha, so black hides and white shows the foreground.
fn composite_with_mask(
    background: &Image,
    foreground: &Image,
    mask: Option<&Image>,
    operation: usize,
    opacity: f32,
) -> Image {
    let mut out = background.clone();
    let opacity = opacity.clamp(0.0, 1.0);
    for y in 0..background.height {
        for x in 0..background.width {
            let back = background.color(x, y);
            let front = if x < foreground.width && y < foreground.height {
                foreground.color(x, y)
            } else {
                [0.0, 0.0, 0.0, 0.0]
            };
            let masked = match mask {
                Some(mask) if x < mask.width && y < mask.height => {
                    let value = mask.color(x, y);
                    (luma(value) * value[3]).clamp(0.0, 1.0)
                }
                Some(_) => 0.0,
                None => 1.0,
            };
            let k = (front[3] * opacity * masked).clamp(0.0, 1.0);
            let mut color = [0.0f32; 4];
            match operation {
                1 => {
                    // Add
                    for channel in 0..3 {
                        color[channel] = back[channel] + front[channel] * k;
                    }
                    color[3] = (back[3] + k).clamp(0.0, 1.0);
                }
                2 => {
                    // Multiply
                    for channel in 0..3 {
                        color[channel] = back[channel] * ((1.0 - k) + front[channel] * k);
                    }
                    color[3] = back[3];
                }
                3 => {
                    // Screen
                    for channel in 0..3 {
                        color[channel] = back[channel] + k * (1.0 - back[channel]);
                    }
                    color[3] = back[3];
                }
                _ => {
                    // Over
                    for channel in 0..3 {
                        color[channel] = back[channel] * (1.0 - k) + front[channel] * k;
                    }
                    color[3] = back[3] * (1.0 - k) + k;
                }
            }
            for (index, name) in ["R", "G", "B", "A"].iter().enumerate() {
                if out.has_plane(name) {
                    out.set(name, x, y, color[index]);
                }
            }
        }
    }
    out
}

/// Translate, rotate and scale in pixels, with bilinear or nearest filtering.
fn transform(
    image: &Image,
    translate_x: f32,
    translate_y: f32,
    angle: f32,
    scale: f32,
    nearest_filter: bool,
) -> Image {
    let scale = if scale.abs() < 1e-6 { 1e-6 } else { scale };
    let (width, height) = (image.width, image.height);
    let centre = (width as f32 * 0.5, height as f32 * 0.5);
    let (sin, cos) = (-angle).sin_cos();
    let mut out = image.clone();
    for y in 0..height {
        for x in 0..width {
            let local_x = (x as f32 + 0.5 - centre.0 - translate_x) / scale;
            let local_y = (y as f32 + 0.5 - centre.1 - translate_y) / scale;
            let source_x = local_x * cos - local_y * sin + centre.0 - 0.5;
            let source_y = local_x * sin + local_y * cos + centre.1 - 0.5;
            for plane in &image.planes {
                let sample = if nearest_filter {
                    nearest(plane, width, height, source_x, source_y)
                } else {
                    bilinear(plane, width, height, source_x, source_y)
                };
                if let Some(target) = out.plane_mut(plane.name) {
                    target.samples[y as usize * width as usize + x as usize] = sample;
                }
            }
        }
    }
    out
}

/// Copy a pixel rectangle. `x1` and `y1` are exclusive.
fn crop(image: &Image, x0: u32, y0: u32, x1: u32, y1: u32) -> Image {
    let width = x1.saturating_sub(x0).max(1);
    let height = y1.saturating_sub(y0).max(1);
    let mut out = Image {
        width,
        height,
        depth: image.depth,
        planes: Vec::with_capacity(image.planes.len()),
    };
    for plane in &image.planes {
        let mut samples = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height {
            for x in 0..width {
                let source_x = (x0 + x).min(image.width.saturating_sub(1));
                let source_y = (y0 + y).min(image.height.saturating_sub(1));
                samples.push(
                    plane.samples[source_y as usize * image.width as usize + source_x as usize],
                );
            }
        }
        out.planes.push(Plane {
            name: plane.name,
            samples,
        });
    }
    out
}

/// Read a PNG into an image.
pub fn read_png(path: &std::path::Path) -> Result<Image, String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let decoded =
        crate::png::decode(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(Image::from_rgba8(
        decoded.width,
        decoded.height,
        &decoded.rgba,
    ))
}

/// Write an image as an 8-bit PNG, making its folder when needed.
pub fn write_png(path: &std::path::Path, image: &Image) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("could not make {}: {error}", parent.display()))?;
        }
    }
    let bytes = crate::png::encode(image.width, image.height, &image.to_rgba8());
    std::fs::write(path, bytes)
        .map_err(|error| format!("could not write {}: {error}", path.display()))
}

// ---- the node parameter side --------------------------------------------------

/// Cook the network of a node, and remember the picture for the pane.
pub fn cook(values: &Values) -> Result<Report, String> {
    let settings = Settings::from_values(values);
    let graph = graph_from_values(values);
    let result = run(&graph, &settings);
    match result {
        Ok((image, report)) => {
            LAST_IMAGE.with(|slot| *slot.borrow_mut() = Some(image));
            LAST_REPORT.with(|slot| *slot.borrow_mut() = Some(report.clone()));
            LAST_PREVIEWS.with(|slot| *slot.borrow_mut() = node_previews(&graph, &settings));
            LAST_ERROR.with(|slot| *slot.borrow_mut() = None);
            Ok(report)
        }
        Err(error) => {
            LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(error.clone()));
            LAST_REPORT.with(|slot| *slot.borrow_mut() = None);
            LAST_IMAGE.with(|slot| *slot.borrow_mut() = None);
            LAST_PREVIEWS.with(|slot| slot.borrow_mut().clear());
            Err(error)
        }
    }
}

pub fn graph_from_values(values: &Values) -> Graph {
    Graph::parse(&values.string(P_GRAPH)).unwrap_or_default()
}

pub fn store_graph(values: &mut Values, graph: &Graph) {
    if let Some(slot) = values.0.get_mut(P_GRAPH) {
        *slot = crate::nodes::Value::Text(graph.to_text());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(width: u32, height: u32) -> Settings {
        Settings {
            name: "test".to_string(),
            width,
            height,
        }
    }

    fn node(id: u32, kind: CopKind, inputs: Vec<Option<u32>>, values: Vec<f32>) -> CopNode {
        CopNode {
            id,
            kind: kind.name().to_string(),
            name: String::new(),
            inputs,
            values: if values.is_empty() {
                kind.defaults()
            } else {
                values
            },
            text: String::new(),
        }
    }

    fn cook(nodes: Vec<CopNode>, width: u32, height: u32) -> Image {
        let output = nodes.len() as u32;
        let graph = Graph {
            nodes,
            output: Some(output),
        };
        run(&graph, &settings(width, height))
            .unwrap_or_else(|error| panic!("{error}"))
            .0
    }

    #[test]
    fn a_constant_holds_the_exact_samples() {
        let image = cook(
            vec![node(
                1,
                CopKind::Constant,
                vec![],
                vec![1.0, 0.5, 0.0, 1.0, 0.25, 2.0],
            )],
            4,
            3,
        );
        assert_eq!((image.width, image.height), (4, 3));
        assert_eq!(image.depth, Depth::Float);
        assert_eq!(image.plane_names(), vec!["R", "G", "B", "A", "depth"]);
        for y in 0..3 {
            for x in 0..4 {
                assert_eq!(image.at("R", x, y), Some(1.0));
                assert_eq!(image.at("G", x, y), Some(0.5));
                assert_eq!(image.at("B", x, y), Some(0.0));
                assert_eq!(image.at("A", x, y), Some(1.0));
                assert_eq!(image.at("depth", x, y), Some(0.25));
            }
        }
        assert_eq!(image.at("R", 4, 0), None, "a sample past the edge is gone");
    }

    #[test]
    fn a_ramp_ends_at_the_two_colours() {
        // Black at u = 0, white at u = 1, four pixels wide.
        let image = cook(
            vec![node(
                1,
                CopKind::Ramp,
                vec![],
                vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )],
            4,
            1,
        );
        assert_eq!(image.at("R", 0, 0), Some(0.0));
        assert_eq!(image.at("R", 3, 0), Some(1.0));
        // Linear between: u = 1/3 and u = 2/3.
        assert!((image.at("R", 1, 0).unwrap() - 1.0 / 3.0).abs() < 1e-6);
        assert!((image.at("R", 2, 0).unwrap() - 2.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn a_blur_spreads_one_pixel_with_the_kernel_weights() {
        // A 3x3 picture with a single white pixel in the middle, blurred with
        // radius one: sigma is 1/3, so the neighbour weight is exp(-4.5).
        let mut image = Image::new(3, 3, Depth::Float);
        image.set("R", 1, 1, 1.0);
        let blurred = blur(&image, 1.0);
        // Hand numbers: side = exp(-4.5) = 0.011109, sum = 1 + 2 * side.
        let side = (-4.5f32).exp();
        let row = 1.0 + 2.0 * side;
        let centre = 1.0 / row / row;
        let edge = side / row / row;
        let corner = side * side / row / row;
        assert!((blurred.at("R", 1, 1).unwrap() - centre).abs() < 1e-6);
        assert!((blurred.at("R", 0, 1).unwrap() - edge).abs() < 1e-6);
        assert!((blurred.at("R", 1, 0).unwrap() - edge).abs() < 1e-6);
        assert!((blurred.at("R", 0, 0).unwrap() - corner).abs() < 1e-6);
        assert!((blurred.at("R", 2, 2).unwrap() - corner).abs() < 1e-6);
        // The normalised weights keep the pixel's energy: the nine samples add
        // up to one.
        let total: f32 = (0..3)
            .flat_map(|y| (0..3).map(move |x| (x, y)))
            .map(|(x, y)| blurred.at("R", x, y).unwrap())
            .sum();
        assert!((total - 1.0).abs() < 1e-5, "energy {total}");
    }

    #[test]
    fn a_composite_over_mixes_the_alpha() {
        let mut background = Image::new(1, 1, Depth::Float);
        background.set("B", 0, 0, 1.0);
        let mut foreground = Image::new(1, 1, Depth::Float);
        foreground.set("R", 0, 0, 1.0);
        foreground.set("A", 0, 0, 0.5);
        let over = composite(&background, &foreground, 0, 1.0);
        assert!((over.at("R", 0, 0).unwrap() - 0.5).abs() < 1e-6);
        assert!((over.at("B", 0, 0).unwrap() - 0.5).abs() < 1e-6);
        assert!((over.at("A", 0, 0).unwrap() - 1.0).abs() < 1e-6);
        // At half opacity the same foreground is a quarter of the way in.
        let half = composite(&background, &foreground, 0, 0.5);
        assert!((half.at("R", 0, 0).unwrap() - 0.25).abs() < 1e-6);
        assert!((half.at("B", 0, 0).unwrap() - 0.75).abs() < 1e-6);
    }

    #[test]
    fn a_transform_of_half_a_pixel_filters_between_neighbours() {
        // A four pixel ramp, moved half a pixel to the right: every pixel is
        // the average of the two it lands between.
        let image = cook(
            vec![node(
                1,
                CopKind::Ramp,
                vec![],
                vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )],
            4,
            1,
        );
        let moved = transform(&image, 0.5, 0.0, 0.0, 1.0, false);
        assert!((moved.at("R", 0, 0).unwrap() - 0.0).abs() < 1e-6, "clamped");
        assert!((moved.at("R", 1, 0).unwrap() - 1.0 / 6.0).abs() < 1e-6);
        assert!((moved.at("R", 2, 0).unwrap() - 0.5).abs() < 1e-6);
        assert!((moved.at("R", 3, 0).unwrap() - (2.0 / 3.0 + 1.0) / 2.0).abs() < 1e-6);
    }

    #[test]
    fn a_png_round_trip_keeps_the_samples() {
        let mut image = Image::new(5, 4, Depth::Float);
        for y in 0..4 {
            for x in 0..5 {
                image.set("R", x, y, x as f32 / 4.0);
                image.set("G", x, y, y as f32 / 3.0);
                image.set("B", x, y, 0.123);
                image.set("A", x, y, 0.5);
            }
        }
        let path = std::env::temp_dir().join("stream-cop-round-trip.png");
        write_png(&path, &image).expect("write");
        let read = read_png(&path).expect("read");
        assert_eq!((read.width, read.height), (5, 4));
        assert_eq!(read.depth, Depth::Eight);
        for y in 0..4 {
            for x in 0..5 {
                for plane in ["R", "G", "B", "A"] {
                    let wanted = image.at(plane, x, y).unwrap();
                    let got = read.at(plane, x, y).unwrap();
                    // An 8-bit file can move a sample by half a level.
                    assert!(
                        (wanted - got).abs() <= 0.5 / 255.0 + 1e-6,
                        "{plane} at {x},{y} is {got}, wanted {wanted}"
                    );
                }
            }
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_loop_and_an_unknown_node_are_reported() {
        let graph = Graph {
            nodes: vec![
                node(1, CopKind::Blur, vec![Some(2)], vec![1.0]),
                node(2, CopKind::Blur, vec![Some(1)], vec![1.0]),
            ],
            output: Some(2),
        };
        let error = run(&graph, &settings(4, 4))
            .err()
            .expect("a loop must not cook");
        assert!(error.contains("loop"), "{error}");

        let mut text = node(1, CopKind::Constant, vec![], vec![]);
        text.kind = "Wrangle".to_string();
        let error = Graph::parse(
            &Graph {
                nodes: vec![text],
                output: Some(1),
            }
            .to_text(),
        )
        .err()
        .expect("an unknown node must not parse");
        assert!(error.contains("Wrangle"), "{error}");
    }

    #[test]
    fn color_correct_applies_the_four_steps_in_order() {
        let mut image = Image::new(1, 1, Depth::Float);
        image.set("R", 0, 0, 0.25);
        // Brightness 2 gives 0.5, contrast 2 around 0.5 keeps 0.5, and gamma 2
        // gives sqrt(0.5). Green and blue were 0, so contrast takes them to
        // -0.5 and gamma takes the sign with the root.
        let corrected = color_correct(&image, 2.0, 2.0, 2.0, 1.0);
        let wanted = 0.5f32.sqrt();
        assert!((corrected.at("R", 0, 0).unwrap() - wanted).abs() < 1e-6);
        assert!((corrected.at("G", 0, 0).unwrap() + wanted).abs() < 1e-6);
        // Saturation 0 turns the colour grey at its own luma, which the test
        // computes from the Rec.709 weights itself.
        let luma = 0.2126 * wanted + 0.7152 * -wanted + 0.0722 * -wanted;
        let grey = color_correct(&image, 2.0, 2.0, 2.0, 0.0);
        for plane in ["R", "G", "B"] {
            let got = grey.at(plane, 0, 0).unwrap();
            assert!(
                (got - luma).abs() < 1e-6,
                "{plane} is {got}, the luma is {luma}"
            );
        }
    }

    #[test]
    fn a_crop_and_a_resize_change_the_resolution() {
        let image = cook(
            vec![node(
                1,
                CopKind::Constant,
                vec![],
                vec![0.75, 0.25, 0.0, 1.0, 0.0, 1.0],
            )],
            8,
            8,
        );
        let small = crop(&image, 2, 3, 6, 8);
        assert_eq!((small.width, small.height), (4, 5));
        assert_eq!(small.at("R", 0, 0), Some(0.75));
        let resized = small.resampled(2, 2);
        assert_eq!((resized.width, resized.height), (2, 2));
        assert_eq!(resized.at("G", 1, 1), Some(0.25));
    }

    fn vex_node(id: u32, kind: CopKind, inputs: Vec<Option<u32>>, text: &str) -> CopNode {
        let mut node = node(id, kind, inputs, vec![]);
        node.text = text.to_string();
        node
    }

    #[test]
    fn a_vex_generator_makes_pixels_from_cop_variables() {
        crate::vex::set_frame(48.0);
        let graph = Graph {
            nodes: vec![vex_node(
                1,
                CopKind::VexGenerator,
                vec![],
                "@Cd = { $U, $V, ($X + $Y) / ($W + $H) }; @A = $T * 0.25;",
            )],
            output: Some(1),
        };
        let (image, report) = run(&graph, &settings(4, 2)).unwrap();
        assert_eq!((image.width, image.height), (4, 2));
        assert_eq!(image.plane_names(), vec!["R", "G", "B", "A"]);
        assert_eq!(image.depth, Depth::Float);
        // U = x / (W - 1), V = y / (H - 1), and $T = frame / 24 = 2.
        let corner = image.color(3, 1);
        assert!((corner[0] - 1.0).abs() < 1e-6);
        assert!((corner[1] - 1.0).abs() < 1e-6);
        assert!((corner[2] - 4.0 / 6.0).abs() < 1e-6);
        assert!((corner[3] - 0.5).abs() < 1e-6);
        let middle = image.color(1, 0);
        assert!((middle[0] - 1.0 / 3.0).abs() < 1e-6);
        assert!((middle[1] - 0.0).abs() < 1e-6);
        assert!((middle[2] - 1.0 / 6.0).abs() < 1e-6);
        assert_eq!(report.planes.len(), 4);
        assert!(last_vex_error().is_none(), "a good snippet leaves no error");
    }

    #[test]
    fn a_vex_filter_reads_and_writes_the_input_pixel() {
        let generator = vex_node(
            1,
            CopKind::VexGenerator,
            vec![],
            "@Cd = { 0.2, 0.4, 0.8 }; @A = 0.6;",
        );
        let filter = vex_node(
            2,
            CopKind::VexFilter,
            vec![Some(1)],
            "vector src = @input; @Cd = @Cd * 0.5 + src * 0.5 + { 0.4 * $U, 0.0, 0.0 }; @A = @A * 0.5 + @input.a * 0.25;",
        );
        let graph = Graph {
            nodes: vec![generator, filter],
            output: Some(2),
        };
        let (image, _) = run(&graph, &settings(3, 1)).unwrap();
        // @Cd and @input both start at the input pixel, so it survives the
        // average; the last pixel adds 0.4 to red, and alpha is 0.45.
        let first = image.color(0, 0);
        assert!((first[0] - 0.2).abs() < 1e-6);
        assert!((first[1] - 0.4).abs() < 1e-6);
        assert!((first[2] - 0.8).abs() < 1e-6);
        assert!((first[3] - 0.45).abs() < 1e-6);
        let last = image.color(2, 0);
        assert!((last[0] - 0.6).abs() < 1e-6);
        assert!((last[1] - 0.4).abs() < 1e-6);
        assert!((last[2] - 0.8).abs() < 1e-6);
        assert!((last[3] - 0.45).abs() < 1e-6);
        assert!(last_vex_error().is_none());

        // Extra planes and the input resolution pass through a filter unchanged.
        let mut generator = vex_node(1, CopKind::VexGenerator, vec![], "@Cd = { 1.0, 0.0, 0.0 };");
        generator.kind = CopKind::Constant.name().to_string();
        generator.values = vec![1.0, 0.0, 0.0, 1.0, 0.5, 2.0];
        let filter = vex_node(2, CopKind::VexFilter, vec![Some(1)], "@Cd = @Cd * 0.5;");
        let (image, _) = run(
            &Graph {
                nodes: vec![generator, filter],
                output: Some(2),
            },
            &settings(6, 5),
        )
        .unwrap();
        assert_eq!((image.width, image.height), (6, 5));
        assert_eq!(image.at("R", 2, 2), Some(0.5));
        assert_eq!(image.at("depth", 2, 2), Some(0.5));
    }

    #[test]
    fn a_bad_vex_cop_leaves_the_input_image_unchanged() {
        let generator = vex_node(
            1,
            CopKind::VexGenerator,
            vec![],
            "@Cd = { $U, 0.25, 0.75 }; @A = 0.5;",
        );
        let baseline = run(
            &Graph {
                nodes: vec![generator.clone()],
                output: Some(1),
            },
            &settings(4, 3),
        )
        .unwrap()
        .0;
        let runtime = vex_node(
            2,
            CopKind::VexFilter,
            vec![Some(1)],
            "float bad = 1.0 / 0.0; @Cd = { bad, bad, bad };",
        );
        let error = run(
            &Graph {
                nodes: vec![generator.clone(), runtime],
                output: Some(2),
            },
            &settings(4, 3),
        )
        .unwrap_err();
        assert!(error.contains("VEX Filter"), "{error}");
        assert!(error.contains("pixel (0, 0)"), "{error}");
        assert!(error.contains("division by zero"), "{error}");
        let line = last_vex_error().expect("the VEX error line is recorded");
        assert!(line.contains("pixel (0, 0)"), "{line}");

        let compile = vex_node(2, CopKind::VexFilter, vec![Some(1)], "@Cd = ;");
        let error = run(
            &Graph {
                nodes: vec![generator.clone(), compile],
                output: Some(2),
            },
            &settings(4, 3),
        )
        .unwrap_err();
        assert!(error.contains("line 1"), "{error}");
        assert!(last_vex_error().is_some());

        // Reading @input in a generator is an error, not a silent zero.
        let generated = vex_node(1, CopKind::VexGenerator, vec![], "@Cd = @input;");
        let error = run(
            &Graph {
                nodes: vec![generated],
                output: Some(1),
            },
            &settings(2, 2),
        )
        .unwrap_err();
        assert!(error.contains("@input is only available"), "{error}");

        let again = run(
            &Graph {
                nodes: vec![generator],
                output: Some(1),
            },
            &settings(4, 3),
        )
        .unwrap()
        .0;
        assert_eq!(baseline, again, "the input image must stay unchanged");
    }

    #[test]
    fn the_vex_cops_save_and_reload_with_the_scene() {
        let graph = Graph {
            nodes: vec![
                vex_node(
                    1,
                    CopKind::VexGenerator,
                    vec![],
                    "@Cd = { $U, $V, 0.5 + 0.5 * sin($T * 6.2832) }; @A = 1.0;",
                ),
                vex_node(
                    2,
                    CopKind::VexFilter,
                    vec![Some(1)],
                    "vector src = @input; @Cd = @Cd * 0.5 + src * 0.25; @A = 0.8;",
                ),
            ],
            output: Some(2),
        };
        let mut params = crate::nodes::defaults(crate::nodes::NodeKind::CopNetwork);
        params.0[P_NAME] = crate::nodes::Value::Text("plate".to_string());
        params.0[P_WIDTH] = crate::nodes::Value::Int(16);
        params.0[P_HEIGHT] = crate::nodes::Value::Int(12);
        params.0[P_GRAPH] = crate::nodes::Value::Text(graph.to_text());
        let mut scene = crate::graph::Graph::new();
        let ring = scene.add_node(crate::nodes::NodeKind::Torus, [0.0, 0.0]);
        let plate = scene.add_node_with(
            "plate".to_string(),
            crate::nodes::NodeKind::CopNetwork,
            params,
            Default::default(),
            [250.0, 0.0],
        );
        assert!(scene.connect(ring, plate, 0));
        let tint = scene.add_node(crate::nodes::NodeKind::Color, [500.0, 0.0]);
        assert!(scene.connect(plate, tint, 0));
        scene.set_display(Some(tint));
        scene.set_frame(24.0);
        scene.evaluate().expect("first scene cook");
        let first_image =
            last_image().unwrap_or_else(|| panic!("the COP network cooked: {:?}", last_error()));
        let first_report = last_report().expect("the COP report");
        assert_eq!((first_image.width, first_image.height), (16, 12));
        assert!(first_image.at("R", 15, 0).unwrap() > 0.0);
        let text = scene
            .to_scene_json(&crate::anim::Playback::default())
            .expect("scene json");
        let (mut reloaded, _) = crate::graph::Graph::from_scene_json(&text).expect("scene parses");
        reloaded.set_frame(24.0);
        reloaded.evaluate().expect("reloaded scene cook");
        let second_image = last_image().expect("the reloaded COP network cooked");
        let second_report = last_report().expect("the reloaded COP report");
        assert_eq!(first_image, second_image);
        assert_eq!(first_report.nodes, second_report.nodes);
        let saved = reloaded
            .node(plate)
            .expect("reloaded COP node")
            .params
            .string(P_GRAPH);
        assert_eq!(Graph::parse(&saved).unwrap(), graph);
        let saved_graph = Graph::parse(&saved).unwrap();
        assert_eq!(saved_graph.node(2).unwrap().kind, "VEX Filter");
        assert!(saved_graph.node(2).unwrap().text.contains("@input"));
        assert!(last_vex_error().is_none());
    }

    #[test]
    fn noise_is_deterministic_and_inside_its_amplitude() {
        let one = cook(
            vec![node(1, CopKind::Noise, vec![], vec![0.5, 6.0, 42.0, 0.0])],
            16,
            16,
        );
        let two = cook(
            vec![node(1, CopKind::Noise, vec![], vec![0.5, 6.0, 42.0, 0.0])],
            16,
            16,
        );
        assert_eq!(one, two, "the same seed must give the same pixels");
        let other = cook(
            vec![node(1, CopKind::Noise, vec![], vec![0.5, 6.0, 43.0, 0.0])],
            16,
            16,
        );
        assert_ne!(one, other, "a new seed must give new pixels");
        for sample in &one.plane("R").unwrap().samples {
            assert!((0.0..=0.5).contains(sample), "sample {sample} is outside");
        }
    }
}
