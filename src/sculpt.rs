//! Heightfield sculpt brushes: the layer stack, the seven brushes, the mask
//! layer and the stroke history. The Heightfield node keeps the layer stack in
//! its "Sculpt layers" parameter and cooks the baked heights, so the sculpted
//! terrain flows into erosion, noise and remap nodes like any other
//! heightfield. The Scene View sculpt tool drives the same code through a
//! stroke.

use glam::{Vec2, Vec3};

use crate::heightfield::Heightfield;
use crate::nodes::Values;

/// Names of the sculpt brushes in parameter order.
pub const BRUSH_NAMES: [&str; 7] = [
    "Draw", "Smooth", "Flatten", "Erase", "Terrace", "Noise", "Mask",
];
/// Names of the symmetry modes in parameter order.
pub const SYMMETRY_NAMES: [&str; 4] = ["Off", "X mirror", "Z mirror", "XZ mirror"];
/// Names of the layer blend modes in parameter order.
pub const BLEND_NAMES: [&str; 4] = ["Add", "Multiply", "Max", "Mix"];

/// Height a Draw brush adds per dab at full strength and weight.
pub const DRAW_LIFT: f32 = 0.08;
/// Height a Noise brush adds per dab at full strength and weight.
pub const NOISE_LIFT: f32 = 0.25;

/// The sculpt brushes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushKind {
    /// Raise the surface.
    Draw,
    /// Pull each point toward the average of its neighbours.
    Smooth,
    /// Pull each point toward the height under the brush centre.
    Flatten,
    /// Lower the active layer back toward zero.
    Erase,
    /// Quantise heights to a fixed number of steps.
    Terrace,
    /// Add deterministic noise.
    Noise,
    /// Paint the mask layer that restricts every other brush.
    Mask,
}

impl BrushKind {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => BrushKind::Smooth,
            2 => BrushKind::Flatten,
            3 => BrushKind::Erase,
            4 => BrushKind::Terrace,
            5 => BrushKind::Noise,
            6 => BrushKind::Mask,
            _ => BrushKind::Draw,
        }
    }

    pub fn label(self) -> &'static str {
        BRUSH_NAMES[self as usize]
    }
}

/// How a layer combines with the layers below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendMode {
    /// Add the layer height, scaled by opacity.
    Add,
    /// Multiply the height below by the layer height (1 leaves it unchanged).
    Multiply,
    /// Keep the larger of the height below and the scaled layer height.
    Max,
    /// Mix toward the layer height by opacity.
    Mix,
}

impl BlendMode {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => BlendMode::Multiply,
            2 => BlendMode::Max,
            3 => BlendMode::Mix,
            _ => BlendMode::Add,
        }
    }

    pub fn label(self) -> &'static str {
        BLEND_NAMES[self as usize]
    }

    /// Combine the baked height below with one sample of this layer.
    pub fn apply(self, below: f32, layer: f32, opacity: f32) -> f32 {
        let opacity = opacity.clamp(0.0, 1.0);
        match self {
            BlendMode::Add => below + layer * opacity,
            BlendMode::Multiply => below * (1.0 - opacity + opacity * layer),
            BlendMode::Max => below.max(layer * opacity),
            BlendMode::Mix => below + (layer - below) * opacity,
        }
    }
}

/// Brush settings. They live in the Heightfield node parameters after the
/// layer blob.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub kind: BrushKind,
    pub radius: f32,
    pub strength: f32,
    pub falloff: f32,
    /// Bit 0 mirrors across X, bit 1 across Z.
    pub symmetry: usize,
    pub terrace_steps: u32,
    pub seed: u32,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            kind: BrushKind::Draw,
            radius: 1.5,
            strength: 0.6,
            falloff: 0.7,
            symmetry: 0,
            terrace_steps: 5,
            seed: 1,
        }
    }
}

/// One layer of the stack. Layer 0 is always the base.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    /// Normalised heights (world height divided by the node Height scale).
    pub heights: Vec<f32>,
    pub opacity: f32,
    pub blend: BlendMode,
    /// A mask layer stores coverage 0..1 and is not part of the height bake.
    pub mask: bool,
    pub visible: bool,
}

#[derive(Clone, Debug)]
struct Snapshot {
    layers: Vec<Layer>,
    active: usize,
}

/// The sculpt layer stack, brush and stroke history of one heightfield.
#[derive(Clone, Debug)]
pub struct SculptDoc {
    /// Cells per side; heights hold `(resolution + 1)^2` samples.
    pub resolution: usize,
    /// World extent on X and Z, centred on the origin.
    pub size: f32,
    /// World height of a normalised height of 1.
    pub scale: f32,
    pub layers: Vec<Layer>,
    pub active: usize,
    pub brush: Brush,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    in_stroke: bool,
}

/// What a sculpt node parameter index holds.
pub const P_SCULPT: usize = 7;
pub const P_BRUSH: usize = 8;
pub const P_RADIUS: usize = 9;
pub const P_STRENGTH: usize = 10;
pub const P_FALLOFF: usize = 11;
pub const P_SYMMETRY: usize = 12;
pub const P_TERRACE_STEPS: usize = 13;

impl SculptDoc {
    pub fn samples(&self) -> usize {
        self.resolution + 1
    }

    /// A document over a base height layer. `base` holds normalised heights;
    /// a missing or short list is padded with zeros.
    pub fn new(resolution: usize, size: f32, scale: f32, base: Vec<f32>) -> Self {
        let resolution = resolution.clamp(1, 255) as usize;
        let samples = resolution + 1;
        let mut heights = base;
        heights.resize(samples * samples, 0.0);
        Self {
            resolution,
            size: size.max(0.01),
            scale: scale.max(0.01),
            layers: vec![Layer {
                name: "Base".to_string(),
                heights,
                opacity: 1.0,
                blend: BlendMode::Add,
                mask: false,
                visible: true,
            }],
            active: 0,
            brush: Brush::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            in_stroke: false,
        }
    }

    /// Build the document of a Heightfield node: decode its layer blob, or
    /// start a fresh Base layer from the node's noise parameters. Brush
    /// settings always come from the node parameters.
    pub fn from_values(p: &Values) -> Self {
        let size = p.f(0).max(0.05);
        let resolution = p.iv(1).clamp(1, 255) as usize;
        let scale = p.f(2).max(0.01);
        let blob = p.string(P_SCULPT);
        let mut doc = match Self::decode(blob) {
            Some(doc) if doc.resolution == resolution => doc,
            _ => {
                let base = Self::noise_base(p, resolution, size, scale);
                Self::new(resolution, size, scale, base)
            }
        };
        doc.brush = Brush {
            kind: BrushKind::from_index(p.ev(P_BRUSH)),
            radius: p.f(P_RADIUS).clamp(0.01, 1_000.0),
            strength: p.f(P_STRENGTH).clamp(0.0, 1.0),
            falloff: p.f(P_FALLOFF).clamp(0.0, 1.0),
            symmetry: p.ev(P_SYMMETRY).min(SYMMETRY_NAMES.len() - 1),
            terrace_steps: p.iv(P_TERRACE_STEPS).clamp(1, 64) as u32,
            seed: p.iv(5).max(0) as u32 + 1,
        };
        doc
    }

    /// The node's noise heightfield as a normalised base layer.
    fn noise_base(p: &Values, resolution: usize, size: f32, scale: f32) -> Vec<f32> {
        let geometry = crate::sop_labs::heightfield(
            size,
            resolution as u32,
            p.f(2),
            p.f(3),
            p.iv(4).max(1) as u32,
            p.iv(5).max(0) as u32,
            p.bv(6),
        );
        let samples = resolution + 1;
        let mut base = vec![0.0f32; samples * samples];
        for (index, point) in geometry
            .positions
            .iter()
            .take(samples * samples)
            .enumerate()
        {
            base[index] = point.y / scale;
        }
        base
    }

    /// World X of sample column `ix`.
    pub fn world_x(&self, ix: usize) -> f32 {
        (ix as f32 / self.resolution as f32 - 0.5) * self.size
    }

    /// World Z of sample row `iz`.
    pub fn world_z(&self, iz: usize) -> f32 {
        (iz as f32 / self.resolution as f32 - 0.5) * self.size
    }

    /// Index of the sample nearest to a world X and Z.
    pub fn nearest(&self, x: f32, z: f32) -> (usize, usize) {
        let samples = self.samples();
        let ix = ((x / self.size + 0.5) * self.resolution as f32)
            .round()
            .clamp(0.0, (samples - 1) as f32) as usize;
        let iz = ((z / self.size + 0.5) * self.resolution as f32)
            .round()
            .clamp(0.0, (samples - 1) as f32) as usize;
        (ix, iz)
    }

    /// Baked height of the sample nearest to a world X and Z, in world units.
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        let (ix, iz) = self.nearest(x, z);
        self.baked()[iz * self.samples() + ix] * self.scale
    }

    /// The scene-level height of a heightfield: the top visible, non-mask
    /// layer that is not the base decides how tall the terrain looks. Layers
    /// are normalised heights, so the bake is in normalised units too.
    pub fn baked(&self) -> Vec<f32> {
        let mut out = self.layers[0].heights.clone();
        for layer in &self.layers[1..] {
            if layer.mask || !layer.visible || layer.opacity <= 0.0 {
                continue;
            }
            for (slot, value) in out.iter_mut().zip(&layer.heights) {
                *slot = layer.blend.apply(*slot, *value, layer.opacity);
            }
        }
        out
    }

    /// Mask coverage 0..1 at every sample: 0 when no mask layer exists,
    /// otherwise the strongest visible mask layer. The cooked geometry carries
    /// it as a `mask` attribute and a violet tint in the Scene View.
    pub fn mask_coverage(&self) -> Vec<f32> {
        let count = self.samples() * self.samples();
        if self.mask_index().is_none() {
            return vec![0.0; count];
        }
        (0..count).map(|index| self.mask_value(index)).collect()
    }

    /// Move a layer up (+1, toward the top of the stack) or down (-1). The
    /// base layer stays at index 0; the active layer follows the move.
    pub fn move_layer(&mut self, index: usize, delta: isize) -> bool {
        let len = self.layers.len();
        if index == 0 || index >= len {
            return false;
        }
        let target = index as isize + delta;
        if target < 1 || target >= len as isize {
            return false;
        }
        let target = target as usize;
        self.layers.swap(index, target);
        if self.active == index {
            self.active = target;
        } else if self.active == target {
            self.active = index;
        }
        true
    }

    /// The cooked geometry: a real grid on the XZ plane with a `height`
    /// attribute, UVs and the heightfield attached for the terrain nodes. The
    /// sculpted layers displace the grid itself; the mask layer adds a `mask`
    /// attribute and tints the masked region violet so both are visible in the
    /// Scene View and in the Heightfield output.
    pub fn to_geometry(&self) -> crate::geometry::Geometry {
        let samples = self.samples() as u32;
        let field = Heightfield::from_heights(
            samples,
            samples,
            samples - 1,
            Vec2::splat(self.size),
            self.scale,
            self.baked(),
        );
        let mut geometry = field.to_geometry(0);
        let coverage = self.mask_coverage();
        let mask_colour = Vec3::new(0.86, 0.32, 0.72);
        for (color, cover) in geometry.colors.iter_mut().zip(&coverage) {
            if *cover > 0.01 {
                let amount = (cover * 0.62).clamp(0.0, 0.62);
                *color = color.lerp(mask_colour, amount);
            }
        }
        geometry
            .attributes
            .floats
            .insert("mask".to_string(), coverage);
        geometry
    }

    /// Add a named height layer on top of the stack and make it active.
    pub fn add_layer(&mut self, name: &str, blend: BlendMode, opacity: f32) -> usize {
        let samples = self.samples();
        self.layers.push(Layer {
            name: name.to_string(),
            heights: vec![0.0; samples * samples],
            opacity: opacity.clamp(0.0, 1.0),
            blend,
            mask: false,
            visible: true,
        });
        self.active = self.layers.len() - 1;
        self.active
    }

    /// Add the mask layer, or return the existing one.
    pub fn ensure_mask(&mut self) -> usize {
        if let Some(index) = self.layers.iter().position(|layer| layer.mask) {
            return index;
        }
        let samples = self.samples();
        self.layers.push(Layer {
            name: "Mask".to_string(),
            heights: vec![0.0; samples * samples],
            opacity: 1.0,
            blend: BlendMode::Mix,
            mask: true,
            visible: true,
        });
        self.layers.len() - 1
    }

    pub fn mask_index(&self) -> Option<usize> {
        self.layers.iter().position(|layer| layer.mask)
    }

    /// Mask coverage at a sample: the strongest visible mask layer, or 1 when
    /// there is no mask layer.
    pub fn mask_value(&self, index: usize) -> f32 {
        let mut coverage: Option<f32> = None;
        for layer in &self.layers {
            if !layer.mask || !layer.visible {
                continue;
            }
            let value =
                (layer.heights.get(index).copied().unwrap_or(0.0) * layer.opacity).clamp(0.0, 1.0);
            coverage = Some(coverage.map_or(value, |current: f32| current.max(value)));
        }
        coverage.unwrap_or(1.0)
    }

    /// Start a stroke: record one undo step for the whole stroke.
    pub fn begin_stroke(&mut self) {
        if self.in_stroke {
            return;
        }
        self.undo.push(Snapshot {
            layers: self.layers.clone(),
            active: self.active,
        });
        if self.undo.len() > 32 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.in_stroke = true;
    }

    pub fn end_stroke(&mut self) {
        self.in_stroke = false;
    }

    pub fn in_stroke(&self) -> bool {
        self.in_stroke
    }

    pub fn undo(&mut self) -> bool {
        let Some(snapshot) = self.undo.pop() else {
            return false;
        };
        self.redo.push(Snapshot {
            layers: self.layers.clone(),
            active: self.active,
        });
        self.layers = snapshot.layers;
        self.active = snapshot.active.min(self.layers.len() - 1);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(snapshot) = self.redo.pop() else {
            return false;
        };
        self.undo.push(Snapshot {
            layers: self.layers.clone(),
            active: self.active,
        });
        self.layers = snapshot.layers;
        self.active = snapshot.active.min(self.layers.len() - 1);
        true
    }

    /// Forget the stroke history, so a document rebuilt from a stored layer
    /// stack starts with no undo steps.
    pub fn clear_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.in_stroke = false;
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Apply one dab of the active brush at world X and Z (plus its mirrored
    /// copies for the symmetry mode).
    pub fn dab(&mut self, x: f32, z: f32) {
        let mut points = vec![(x, z)];
        if self.brush.symmetry & 1 != 0 {
            points.push((-x, z));
        }
        if self.brush.symmetry & 2 != 0 {
            points.push((x, -z));
        }
        if self.brush.symmetry & 3 == 3 {
            points.push((-x, -z));
        }
        if self.brush.kind == BrushKind::Mask {
            self.dab_mask(&points);
        } else {
            self.dab_height(&points);
        }
    }

    /// Brush weight profile at normalised distance `t` (0 centre, 1 edge).
    pub fn profile(&self, t: f32) -> f32 {
        let t = (1.0 - t).clamp(0.0, 1.0);
        let smooth = t * t * (3.0 - 2.0 * t);
        1.0 - self.brush.falloff + self.brush.falloff * smooth
    }

    fn dab_height(&mut self, points: &[(f32, f32)]) {
        let samples = self.samples();
        let radius = self.brush.radius.max(1e-3);
        let spacing = self.size / self.resolution as f32;
        let cells = (radius / spacing).ceil() as isize + 1;
        let layer_index = if self.layers.get(self.active).is_some_and(|l| l.mask) {
            0
        } else {
            self.active.min(self.layers.len() - 1)
        };
        let source = self.layers[layer_index].heights.clone();
        for &(px, pz) in points {
            let centre = self.nearest(px, pz);
            let (cx, cz) = (centre.0 as isize, centre.1 as isize);
            let flatten_target = source[centre.1 * samples + centre.0];
            for dz in -cells..=cells {
                let iz = cz + dz;
                if iz < 0 || iz >= samples as isize {
                    continue;
                }
                for dx in -cells..=cells {
                    let ix = cx + dx;
                    if ix < 0 || ix >= samples as isize {
                        continue;
                    }
                    let (ix, iz) = (ix as usize, iz as usize);
                    let wx = self.world_x(ix);
                    let wz = self.world_z(iz);
                    let distance = ((wx - px).powi(2) + (wz - pz).powi(2)).sqrt();
                    if distance >= radius {
                        continue;
                    }
                    let index = iz * samples + ix;
                    let weight = self.profile(distance / radius)
                        * self.brush.strength
                        * self.mask_value(index);
                    if weight <= 0.0 {
                        continue;
                    }
                    // Smooth and Flatten read their target from the snapshot
                    // taken before this dab; every brush writes onto the live
                    // layer so overlapping dabs accumulate.
                    let before = source[index];
                    let h = self.layers[layer_index].heights[index];
                    let next = match self.brush.kind {
                        BrushKind::Draw => h + weight * DRAW_LIFT,
                        BrushKind::Smooth => {
                            let mut total = 0.0f32;
                            let mut count = 0.0f32;
                            for (ox, oz) in [
                                (-1, 0),
                                (1, 0),
                                (0, -1),
                                (0, 1),
                                (-1, -1),
                                (1, -1),
                                (-1, 1),
                                (1, 1),
                            ] {
                                let nx = ix as isize + ox;
                                let nz = iz as isize + oz;
                                if nx < 0
                                    || nz < 0
                                    || nx >= samples as isize
                                    || nz >= samples as isize
                                {
                                    continue;
                                }
                                total += source[nz as usize * samples + nx as usize];
                                count += 1.0;
                            }
                            let average = if count > 0.0 { total / count } else { before };
                            h + (average - h) * weight
                        }
                        BrushKind::Flatten => h + (flatten_target - h) * weight,
                        BrushKind::Erase => h * (1.0 - weight),
                        BrushKind::Terrace => {
                            let steps = self.brush.terrace_steps.max(1) as f32;
                            let step = 1.0 / steps;
                            let quantised = (h / step).round() * step;
                            h + (quantised - h) * weight
                        }
                        BrushKind::Noise => {
                            let noise = value_noise(ix as u32, iz as u32, self.brush.seed);
                            h + weight * (noise * 2.0 - 1.0) * NOISE_LIFT
                        }
                        BrushKind::Mask => h,
                    };
                    self.layers[layer_index].heights[index] = next.clamp(-4.0, 4.0);
                }
            }
        }
    }

    fn dab_mask(&mut self, points: &[(f32, f32)]) {
        let layer_index = self.ensure_mask();
        let samples = self.samples();
        let radius = self.brush.radius.max(1e-3);
        let spacing = self.size / self.resolution as f32;
        let cells = (radius / spacing).ceil() as isize + 1;
        for &(px, pz) in points {
            let centre = self.nearest(px, pz);
            let (cx, cz) = (centre.0 as isize, centre.1 as isize);
            for dz in -cells..=cells {
                let iz = cz + dz;
                if iz < 0 || iz >= samples as isize {
                    continue;
                }
                for dx in -cells..=cells {
                    let ix = cx + dx;
                    if ix < 0 || ix >= samples as isize {
                        continue;
                    }
                    let (ix, iz) = (ix as usize, iz as usize);
                    let wx = self.world_x(ix);
                    let wz = self.world_z(iz);
                    let distance = ((wx - px).powi(2) + (wz - pz).powi(2)).sqrt();
                    if distance >= radius {
                        continue;
                    }
                    let weight = self.profile(distance / radius) * self.brush.strength;
                    if weight <= 0.0 {
                        continue;
                    }
                    let slot = &mut self.layers[layer_index].heights[iz * samples + ix];
                    *slot = slot.max(weight.clamp(0.0, 1.0));
                }
            }
        }
    }

    /// A readable first line plus the full layer stack, stored in the
    /// Heightfield node "Sculpt layers" parameter.
    pub fn encode(&self) -> String {
        let samples = self.samples();
        let mut out = format!(
            "Terrain sculpt 1 {} layers {}x{}\n",
            self.layers.len(),
            samples,
            samples
        );
        out.push_str(&format!(
            "grid {} {:.4} {:.4} {}\n",
            self.resolution, self.size, self.scale, self.active
        ));
        for layer in &self.layers {
            out.push_str(&format!(
                "layer {} {} {} {:.4} {}\n",
                layer.mask as u8,
                layer.visible as u8,
                layer.blend as usize,
                layer.opacity,
                layer.name
            ));
            for row in layer.heights.chunks(samples) {
                for (column, value) in row.iter().enumerate() {
                    if column > 0 {
                        out.push(' ');
                    }
                    out.push_str(&format!("{value:.4}"));
                }
                out.push('\n');
            }
        }
        out
    }

    pub fn decode(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let header = lines.next()?;
        if !header.starts_with("Terrain sculpt ") {
            return None;
        }
        let grid = lines.next()?;
        let grid: Vec<&str> = grid.split_whitespace().collect();
        if grid.len() != 5 || grid[0] != "grid" {
            return None;
        }
        let resolution: usize = grid[1].parse().ok()?;
        let size: f32 = grid[2].parse().ok()?;
        let scale: f32 = grid[3].parse().ok()?;
        let active: usize = grid[4].parse().ok()?;
        if resolution == 0 || resolution > 255 || size <= 0.0 || scale <= 0.0 {
            return None;
        }
        let samples = resolution + 1;
        let mut layers = Vec::new();
        loop {
            let Some(header) = lines.next() else {
                break;
            };
            let parts: Vec<&str> = header.splitn(6, ' ').collect();
            if parts.len() != 6 || parts[0] != "layer" {
                return None;
            }
            let mask = parts[1] == "1";
            let visible = parts[2] == "1";
            let blend = BlendMode::from_index(parts[3].parse().ok()?);
            let opacity: f32 = parts[4].parse().ok()?;
            let name = parts[5].to_string();
            let mut heights = Vec::with_capacity(samples * samples);
            while heights.len() < samples * samples {
                let row = lines.next()?;
                for token in row.split_whitespace() {
                    heights.push(token.parse::<f32>().ok()?);
                }
            }
            if heights.len() != samples * samples {
                return None;
            }
            layers.push(Layer {
                name,
                heights,
                opacity,
                blend,
                mask,
                visible,
            });
        }
        if layers.is_empty() || !layers[0].heights.iter().all(|value| value.is_finite()) {
            return None;
        }
        if layers
            .iter()
            .any(|layer| !layer.heights.iter().all(|value| value.is_finite()))
        {
            return None;
        }
        let active = active.min(layers.len().saturating_sub(1));
        Some(Self {
            resolution,
            size,
            scale,
            layers,
            active,
            brush: Brush::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            in_stroke: false,
        })
    }
}

/// Deterministic hash noise in 0..1 for a Noise brush dab.
fn value_noise(x: u32, z: u32, seed: u32) -> f32 {
    let mut hash =
        x.wrapping_mul(0x9E37_79B1) ^ z.wrapping_mul(0x85EB_CA6B) ^ seed.wrapping_mul(0xC2B2_AE35);
    hash ^= hash >> 15;
    hash = hash.wrapping_mul(0x2C1B_3C6D);
    hash ^= hash >> 12;
    hash = hash.wrapping_mul(0x297A_2D39);
    hash ^= hash >> 15;
    (hash & 0x00FF_FFFF) as f32 / 0x0100_0000 as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(resolution: usize, base: Vec<f32>) -> SculptDoc {
        SculptDoc::new(resolution, 8.0, 1.0, base)
    }

    fn stroke(doc: &mut SculptDoc, points: &[(f32, f32)]) {
        doc.begin_stroke();
        for &(x, z) in points {
            doc.dab(x, z);
        }
        doc.end_stroke();
    }

    #[test]
    fn draw_stroke_raises_only_points_inside_the_radius_with_the_right_falloff() {
        let mut doc = doc(32, Vec::new());
        doc.brush = Brush {
            kind: BrushKind::Draw,
            radius: 2.0,
            strength: 1.0,
            falloff: 1.0,
            symmetry: 0,
            terrace_steps: 5,
            seed: 1,
        };
        stroke(&mut doc, &[(0.0, 0.0)]);
        let baked = doc.baked();
        let samples = doc.samples();
        let centre = baked[16 * samples + 16];
        assert!(
            (centre - DRAW_LIFT).abs() < 1e-5,
            "the centre rises by one full dab: {centre}"
        );
        // World grid spacing is 0.25: the sample at x = 1.0 sits at half the
        // radius, the one at x = 1.25 at 0.625, and x = 2.0 sits on the edge.
        let half = baked[16 * samples + 20];
        let edge = baked[16 * samples + 24];
        let outside = baked[16 * samples + 25];
        let smooth_half = 0.5f32 * 0.5 * (3.0 - 2.0 * 0.5);
        assert!(
            (half - DRAW_LIFT * smooth_half).abs() < 1e-4,
            "halfway out the smooth falloff is 0.5: {half}"
        );
        let far = baked[16 * samples + 23];
        assert!(
            far > 0.0 && far < half && far < DRAW_LIFT * 0.2,
            "the lift falls off toward the edge: {far}"
        );
        assert_eq!(edge, 0.0, "the point on the radius edge is untouched");
        assert_eq!(outside, 0.0, "points outside the radius are untouched");
        // Every diagonal sample outside the circle also stays flat.
        for iz in 0..samples {
            for ix in 0..samples {
                let x = doc.world_x(ix);
                let z = doc.world_z(iz);
                if (x * x + z * z).sqrt() >= 2.0 {
                    assert_eq!(baked[iz * samples + ix], 0.0, "outside sample {ix},{iz}");
                }
            }
        }
        // A hard falloff raises every inside point by the same amount.
        let mut hard = doc.clone();
        hard.layers[0].heights.iter_mut().for_each(|h| *h = 0.0);
        hard.brush.falloff = 0.0;
        stroke(&mut hard, &[(0.0, 0.0)]);
        let hard_baked = hard.baked();
        assert!((hard_baked[16 * samples + 23] - DRAW_LIFT).abs() < 1e-5);
        assert!((hard_baked[16 * samples + 20] - DRAW_LIFT).abs() < 1e-5);
        assert_eq!(hard_baked[16 * samples + 24], 0.0);
        // Symmetry mirrors the dab across the axes.
        let mut mirrored = doc.clone();
        mirrored.layers[0].heights.iter_mut().for_each(|h| *h = 0.0);
        mirrored.brush.symmetry = 3;
        stroke(&mut mirrored, &[(0.75, 0.5)]);
        let mirrored_baked = mirrored.baked();
        let at = |x: f32, z: f32| {
            let (ix, iz) = mirrored.nearest(x, z);
            mirrored_baked[iz * mirrored.samples() + ix]
        };
        assert!(at(0.75, 0.5) > 0.05);
        assert!((at(0.75, 0.5) - at(-0.75, 0.5)).abs() < 1e-5, "X mirror");
        assert!((at(0.75, 0.5) - at(0.75, -0.5)).abs() < 1e-5, "Z mirror");
        assert!((at(0.75, 0.5) - at(-0.75, -0.5)).abs() < 1e-5, "XZ mirror");
        assert_eq!(at(-0.75, -0.5), at(-0.75, -0.5));
    }

    #[test]
    fn mask_layer_restricts_a_second_stroke() {
        let mut doc = doc(32, Vec::new());
        doc.brush = Brush {
            kind: BrushKind::Mask,
            radius: 1.2,
            strength: 1.0,
            falloff: 0.5,
            symmetry: 0,
            terrace_steps: 5,
            seed: 1,
        };
        stroke(&mut doc, &[(-2.0, 0.0)]);
        let mask = doc
            .mask_index()
            .expect("the Mask brush creates the mask layer");
        assert!(doc.layers[mask].mask);
        let at = |doc: &SculptDoc, x: f32, z: f32| {
            let (ix, iz) = doc.nearest(x, z);
            doc.baked()[iz * doc.samples() + ix]
        };
        let mask_at = |doc: &SculptDoc, x: f32, z: f32| {
            let (ix, iz) = doc.nearest(x, z);
            doc.mask_value(iz * doc.samples() + ix)
        };
        assert_eq!(
            mask_at(&doc, -2.0, 0.0),
            1.0,
            "the mask centre is fully painted"
        );
        assert_eq!(
            mask_at(&doc, 2.0, 0.0),
            0.0,
            "far from the mask stroke is unpainted"
        );
        assert_eq!(at(&doc, 2.0, 0.0), 0.0);
        // A raised layer painted with a wide hard Draw stroke across the whole
        // grid only rises where the mask allows it.
        let layer = doc.add_layer("Raised", BlendMode::Add, 1.0);
        assert_eq!(layer, 2, "Base, Mask and the new Raised layer");
        assert_eq!(doc.active, layer);
        doc.brush = Brush {
            kind: BrushKind::Draw,
            radius: 4.0,
            strength: 1.0,
            falloff: 0.0,
            symmetry: 0,
            terrace_steps: 5,
            seed: 1,
        };
        stroke(&mut doc, &[(-2.0, 0.0), (0.0, 0.0), (1.5, 0.0)]);
        assert!(
            (at(&doc, -2.0, 0.0) - DRAW_LIFT * 3.0).abs() < 1e-4,
            "the masked area takes every dab: {}",
            at(&doc, -2.0, 0.0)
        );
        assert_eq!(
            at(&doc, 2.0, 0.0),
            0.0,
            "the unmasked area of the second stroke stays flat"
        );
        assert_eq!(at(&doc, 0.5, 0.0), 0.0, "no mask, no lift");
        let partial = at(&doc, -3.0, 0.0);
        assert!(
            partial > 0.0 && partial < DRAW_LIFT * 3.0,
            "the soft mask edge lets a partial lift through: {partial}"
        );
    }

    #[test]
    fn terrace_quantises_to_the_right_step_count() {
        // A base layer that rises linearly from 0 to 1 along X.
        let resolution = 32;
        let mut base = Vec::with_capacity(33 * 33);
        for _ in 0..33 {
            for ix in 0..33 {
                base.push(ix as f32 / 32.0);
            }
        }
        let mut doc = doc(resolution, base);
        doc.brush = Brush {
            kind: BrushKind::Terrace,
            radius: 5.0,
            strength: 1.0,
            falloff: 0.0,
            symmetry: 0,
            terrace_steps: 4,
            seed: 1,
        };
        let before = doc.baked();
        assert!(
            before
                .iter()
                .any(|h| (h / 0.25 - (h / 0.25).round()).abs() > 0.1),
            "the ramp starts unquantised"
        );
        // The brush covers x from -6.25 to 3.75, so the ramp columns 3..=28
        // (heights 0.09 to 0.875) sit inside it.
        stroke(&mut doc, &[(-1.25, 0.0)]);
        let baked = doc.baked();
        let samples = doc.samples();
        let step = 1.0 / 4.0;
        let mut levels: Vec<i32> = Vec::new();
        for ix in 3..=28 {
            let h = baked[16 * samples + ix];
            let level = (h / step).round() as i32;
            assert!(
                (h - level as f32 * step).abs() < 1e-4,
                "column {ix} quantises to a step: {h}"
            );
            if !levels.contains(&level) {
                levels.push(level);
            }
        }
        levels.sort_unstable();
        assert_eq!(
            levels,
            vec![0, 1, 2, 3, 4],
            "four steps give five terrace levels across the ramp"
        );
        assert_eq!(
            baked[16 * samples + 31],
            before[16 * samples + 31],
            "the ramp outside the brush keeps its original height"
        );
        // Two steps quantise the same ramp to half as many levels.
        let mut two = doc.clone();
        two.brush.terrace_steps = 2;
        two.undo.clear();
        stroke(&mut two, &[(-1.25, 0.0)]);
        let baked = two.baked();
        let mut levels: Vec<i32> = Vec::new();
        for ix in 3..=28 {
            let level = (baked[16 * samples + ix] / 0.5).round() as i32;
            if !levels.contains(&level) {
                levels.push(level);
            }
        }
        levels.sort_unstable();
        assert_eq!(levels, vec![0, 1, 2], "two steps give three levels");
    }

    #[test]
    fn undo_restores_the_first_stroke_in_one_step() {
        let mut doc = doc(32, Vec::new());
        doc.brush = Brush {
            kind: BrushKind::Draw,
            radius: 1.0,
            strength: 1.0,
            falloff: 0.5,
            symmetry: 0,
            terrace_steps: 5,
            seed: 1,
        };
        stroke(&mut doc, &[(-2.5, 0.0)]);
        let after_first = doc.baked();
        stroke(&mut doc, &[(2.5, 0.0)]);
        let after_second = doc.baked();
        let (ix, iz) = doc.nearest(2.5, 0.0);
        let second = iz * doc.samples() + ix;
        assert!(
            after_second[second] > 0.05,
            "the second stroke raised its point"
        );
        assert_eq!(doc.undo_depth(), 2, "one undo step per stroke");
        assert!(doc.undo());
        let undone = doc.baked();
        assert_eq!(undone[second], 0.0, "one undo removes the second stroke");
        assert_eq!(
            undone, after_first,
            "the first stroke stays exactly as it was"
        );
        // A second undo removes the first stroke too, and redo puts it back.
        assert!(doc.undo());
        assert_eq!(doc.baked()[second], 0.0);
        assert!(doc.baked().iter().all(|&h| h == 0.0));
        assert!(doc.redo());
        assert_eq!(doc.baked(), after_first);
        assert!(doc.redo());
        assert_eq!(doc.baked(), after_second);
        assert!(!doc.redo());
        // Dabs inside one stroke share one undo step.
        let depth = doc.undo_depth();
        doc.begin_stroke();
        doc.dab(0.0, 2.5);
        doc.dab(0.0, 2.0);
        doc.dab(0.0, 1.5);
        doc.end_stroke();
        assert_eq!(
            doc.undo_depth(),
            depth + 1,
            "a multi-dab stroke is one step"
        );
        assert!(doc.undo());
        assert_eq!(doc.baked(), after_second);
    }

    #[test]
    fn layer_opacity_and_blend_modes_shape_the_bake() {
        let resolution = 4;
        let samples = resolution + 1;
        let count = samples * samples;
        let mut doc = doc(resolution, vec![0.5; count]);
        let layer = doc.add_layer("Shape", BlendMode::Add, 0.5);
        doc.layers[layer].heights = vec![0.2; count];
        let baked = doc.baked();
        assert!(
            (baked[0] - 0.6).abs() < 1e-6,
            "Add at half opacity: {}",
            baked[0]
        );
        doc.layers[layer].opacity = 1.0;
        assert!((doc.baked()[0] - 0.7).abs() < 1e-6, "Add at full opacity");
        doc.layers[layer].blend = BlendMode::Multiply;
        doc.layers[layer].opacity = 1.0;
        doc.layers[layer].heights = vec![0.5; count];
        assert!((doc.baked()[0] - 0.25).abs() < 1e-6, "Multiply by 0.5");
        doc.layers[layer].opacity = 0.5;
        assert!(
            (doc.baked()[0] - 0.375).abs() < 1e-6,
            "Multiply fades toward the height below: {}",
            doc.baked()[0]
        );
        doc.layers[layer].blend = BlendMode::Max;
        doc.layers[layer].heights = vec![0.8; count];
        assert!(
            (doc.baked()[0] - 0.5).abs() < 1e-6,
            "Max keeps the taller height"
        );
        doc.layers[layer].opacity = 1.0;
        assert!((doc.baked()[0] - 0.8).abs() < 1e-6, "Max takes the layer");
        doc.layers[layer].blend = BlendMode::Mix;
        doc.layers[layer].heights = vec![0.2; count];
        doc.layers[layer].opacity = 0.5;
        assert!((doc.baked()[0] - 0.35).abs() < 1e-6, "Mix halfway");
        // A hidden layer and an opacity of zero both leave the bake alone.
        doc.layers[layer].visible = false;
        assert!((doc.baked()[0] - 0.5).abs() < 1e-6);
        doc.layers[layer].visible = true;
        doc.layers[layer].opacity = 0.0;
        assert!((doc.baked()[0] - 0.5).abs() < 1e-6);
        // A mask layer never adds height to the bake.
        let mask = doc.ensure_mask();
        doc.layers[mask].heights = vec![1.0; count];
        assert!((doc.baked()[0] - 0.5).abs() < 1e-6);
        assert_eq!(doc.mask_value(0), 1.0);
    }

    #[test]
    fn erase_smooth_flatten_and_noise_brushes_change_the_active_layer() {
        let resolution = 16;
        let samples = resolution + 1;
        let count = samples * samples;
        let mut doc = doc(resolution, vec![0.4; count]);
        doc.brush = Brush {
            kind: BrushKind::Erase,
            radius: 1.5,
            strength: 1.0,
            falloff: 0.0,
            symmetry: 0,
            terrace_steps: 5,
            seed: 1,
        };
        stroke(&mut doc, &[(0.0, 0.0)]);
        let baked = doc.baked();
        assert!(
            baked[8 * samples + 8] < 1e-6,
            "Erase lowers the centre to zero"
        );
        assert!((baked[0] - 0.4).abs() < 1e-6, "far samples stay put");
        // Flatten pulls a spike down to the height under the brush centre.
        let mut spike = doc.clone();
        spike.layers[0].heights[8 * samples + 9] = 1.0;
        spike.brush.kind = BrushKind::Flatten;
        spike.brush.radius = 1.5;
        spike.brush.strength = 1.0;
        stroke(&mut spike, &[(0.0, 0.0)]);
        let flat = spike.baked();
        assert!(
            flat[8 * samples + 9] < 0.45,
            "Flatten pulls the spike toward the centre: {}",
            flat[8 * samples + 9]
        );
        // Smooth averages a lone spike with its neighbours.
        let mut smooth = doc.clone();
        smooth.layers[0].heights[8 * samples + 8] = 1.0;
        smooth.brush.kind = BrushKind::Smooth;
        smooth.brush.radius = 1.5;
        smooth.brush.strength = 1.0;
        smooth.brush.falloff = 0.0;
        let before = smooth.baked()[8 * samples + 8];
        stroke(&mut smooth, &[(0.0, 0.0)]);
        let after = smooth.baked()[8 * samples + 8];
        assert!(
            after < before - 0.05,
            "Smooth lowers the spike: {before} -> {after}"
        );
        // Noise is deterministic and varies over the grid.
        let mut noisy = doc.clone();
        noisy.brush.kind = BrushKind::Noise;
        noisy.brush.radius = 3.0;
        noisy.brush.strength = 1.0;
        noisy.brush.falloff = 0.0;
        stroke(&mut noisy, &[(0.0, 0.0)]);
        let first = noisy.baked();
        let mut twin = doc.clone();
        twin.brush = noisy.brush;
        stroke(&mut twin, &[(0.0, 0.0)]);
        assert_eq!(first, twin.baked(), "Noise is deterministic");
        let differing = (0..count)
            .filter(|&i| (first[i] - 0.4).abs() > 1e-4)
            .count();
        assert!(differing > 20, "Noise changes many samples: {differing}");
        let spread = first[8 * samples + 5] - first[8 * samples + 11];
        assert!(
            spread.abs() > 0.01,
            "Noise varies across the grid: {spread}"
        );
    }

    #[test]
    fn encode_decode_round_trips_the_layer_stack() {
        let mut doc = doc(16, vec![0.25; 17 * 17]);
        doc.brush.kind = BrushKind::Draw;
        doc.brush.radius = 1.5;
        stroke(&mut doc, &[(0.5, -0.5)]);
        let ridge = doc.add_layer("Ridge Layer", BlendMode::Max, 0.75);
        doc.layers[ridge].heights[40] = 0.9;
        doc.ensure_mask();
        doc.active = ridge;
        let text = doc.encode();
        assert!(
            text.starts_with("Terrain sculpt 1 3 layers 17x17"),
            "{}",
            &text[..40.min(text.len())]
        );
        let back = SculptDoc::decode(&text).expect("the blob decodes");
        assert_eq!(back.layers.len(), 3);
        assert!(
            back.layers[0]
                .heights
                .iter()
                .zip(&doc.layers[0].heights)
                .all(|(a, b)| (a - b).abs() < 1e-4),
            "heights survive the round trip at 4 decimals"
        );
        assert_eq!(back.layers[1].name, "Ridge Layer");
        assert_eq!(back.layers[1].blend, BlendMode::Max);
        assert!((back.layers[1].opacity - 0.75).abs() < 1e-4);
        assert_eq!(back.layers[2].name, "Mask");
        assert!(back.layers[2].mask);
        assert_eq!(back.active, ridge);
        assert!(
            back.baked()
                .iter()
                .zip(doc.baked())
                .all(|(a, b)| (a - b).abs() < 1e-4),
            "the baked heights survive the round trip"
        );
        assert!(SculptDoc::decode("not a sculpt blob").is_none());
    }

    #[test]
    fn sculpted_heightfield_flows_into_erosion_noise_and_remap() {
        use crate::nodes::{self, NodeKind, Value};

        // A Heightfield node with a sculpted blob instead of plain noise.
        let mut doc = SculptDoc::new(24, 10.0, 1.2, Vec::new());
        doc.brush = Brush {
            kind: BrushKind::Draw,
            radius: 2.5,
            strength: 1.0,
            falloff: 0.6,
            symmetry: 0,
            terrace_steps: 5,
            seed: 1,
        };
        stroke(&mut doc, &[(-1.5, 0.0), (0.0, 0.0), (1.5, 0.0)]);
        let mut values = nodes::defaults(NodeKind::Heightfield);
        values.0[0] = Value::Float(10.0);
        values.0[1] = Value::Int(24);
        values.0[2] = Value::Float(1.2);
        values.0[P_SCULPT] = Value::Text(doc.encode());
        let field = nodes::evaluate(NodeKind::Heightfield, &[None], &values);
        assert_eq!(
            field.point_count(),
            25 * 25,
            "real grid of the sculpt resolution"
        );
        assert_eq!(
            field.heightfield.as_ref().map(|f| f.sample_count()),
            Some(25 * 25)
        );
        let height = &field.attributes.floats["height"];
        assert_eq!(height.len(), field.point_count());
        for (index, point) in field.positions.iter().enumerate() {
            assert!(
                (height[index] - point.y).abs() < 1e-4,
                "the height attribute matches the grid at {index}"
            );
        }
        let field_back = SculptDoc::from_values(&values);
        assert!(
            (field_back.to_geometry().positions[12 * 25 + 12].y - field.positions[12 * 25 + 12].y)
                .abs()
                < 1e-4,
            "the node blob round-trips through SculptDoc::from_values"
        );
        let peak = height.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            peak > 0.1,
            "the Draw stroke raised the sculpted grid: {peak}"
        );

        // Erosion: the Erode node reads the grid and lowers the peak.
        let mut erode = nodes::defaults(NodeKind::Erode);
        erode.0[0] = Value::Int(24);
        erode.0[1] = Value::Float(0.6);
        erode.0[2] = Value::Float(0.02);
        let eroded = nodes::evaluate(NodeKind::Erode, &[Some(&field)], &erode);
        assert_eq!(eroded.point_count(), field.point_count());
        assert!(
            eroded.heightfield.is_some(),
            "erosion keeps the heightfield"
        );
        let eroded_peak = eroded
            .attributes
            .floats
            .get("height")
            .and_then(|values| values.iter().copied().reduce(f32::max))
            .unwrap_or(0.0);
        assert!(
            eroded_peak < peak,
            "erosion moves material off the peak: {eroded_peak} vs {peak}"
        );

        // Noise: Attribute Noise reads and writes the height attribute.
        let mut noise = nodes::defaults(NodeKind::AttributeNoise);
        noise.0[0] = Value::Text("height".to_string());
        noise.0[1] = Value::Float(1.0);
        noise.0[2] = Value::Float(0.4);
        if noise.0.len() > 3 {
            noise.0[3] = Value::Int(7);
        }
        let noisy = nodes::evaluate(NodeKind::AttributeNoise, &[Some(&field)], &noise);
        let noisy_height = &noisy.attributes.floats["height"];
        let changed = noisy_height
            .iter()
            .zip(height.iter())
            .filter(|(a, b)| (**a - **b).abs() > 1e-4)
            .count();
        assert!(
            changed > 50,
            "Attribute Noise changes the height attribute: {changed}"
        );

        // Remap: Attribute Remap maps the height attribute to a new range.
        let mut remap = nodes::defaults(NodeKind::AttributeRemap);
        remap.0[2] = Value::Text("height".to_string());
        remap.0[4] = Value::Float(0.0);
        remap.0[5] = Value::Float(peak);
        remap.0[6] = Value::Float(0.0);
        remap.0[7] = Value::Float(1.0);
        let remapped = nodes::evaluate(NodeKind::AttributeRemap, &[Some(&field)], &remap);
        let remapped_height = &remapped.attributes.floats["height"];
        assert_eq!(remapped_height.len(), height.len());
        for value in remapped_height {
            assert!(
                (0.0..=1.0).contains(value),
                "remapped height stays in range: {value}"
            );
        }
        let top = remapped_height
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((top - 1.0).abs() < 1e-3, "the peak remaps to 1: {top}");
        let flat = remapped.heightfield.as_ref().map(|field| {
            field
                .heights
                .iter()
                .copied()
                .reduce(f32::max)
                .unwrap_or(0.0)
        });
        assert!(
            flat.is_some(),
            "the heightfield rides along the remap chain"
        );
    }

    #[test]
    fn layer_order_visibility_and_mask_reach_the_cooked_surface() {
        let mut doc = doc(24, Vec::new());
        let flat = doc.clone();
        let upper = doc.add_layer("Upper", BlendMode::Add, 1.0);
        doc.brush.kind = BrushKind::Draw;
        doc.brush.radius = 3.0;
        doc.brush.strength = 1.0;
        doc.brush.falloff = 0.0;
        stroke(&mut doc, &[(0.0, 0.0)]);
        assert_eq!(flat.baked(), vec![0.0; flat.samples() * flat.samples()]);
        let raised = doc.baked();
        assert!(raised.iter().cloned().fold(f32::NEG_INFINITY, f32::max) > 0.05);
        // The cooked surface is a real displaced grid, not a flat sheet.
        let geometry = doc.to_geometry();
        let height = &geometry.attributes.floats["height"];
        assert_eq!(height.len(), geometry.point_count());
        let high = height.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        let low = height.iter().cloned().fold(f32::INFINITY, f32::min);
        assert!(
            high - low > 0.05,
            "the sculpted relief displaces the grid: {low}..{high}"
        );
        // Layer order changes the bake: with Mix an upper layer replaces the
        // lower one, so moving the lower Add layer above it changes the result.
        let mut ordered = doc.clone();
        let mix = ordered.add_layer("Mix", BlendMode::Mix, 1.0);
        ordered.layers[mix]
            .heights
            .iter_mut()
            .for_each(|h| *h = 0.25);
        let before = ordered.baked();
        assert!(ordered.move_layer(mix, -1), "the mix layer moves down");
        let after = ordered.baked();
        let samples = ordered.samples();
        let centre = ordered.nearest(0.0, 0.0);
        let slot = centre.1 * samples + centre.0;
        assert!(
            (before[slot] - 0.25).abs() < 1e-5 && after[slot] > before[slot] + 0.02,
            "layer order changes the baked height: {} -> {}",
            before[slot],
            after[slot]
        );
        // Hiding the top layer removes its contribution.
        let top = ordered.layers.len() - 1;
        ordered.layers[top].visible = false;
        let hidden = ordered.baked();
        assert!(
            hidden[slot] < after[slot] - 0.02,
            "an invisible layer is skipped"
        );
        // Mask coverage: no mask layer means zero coverage and no tint; a
        // painted mask adds the attribute and tints the masked samples.
        let plain = doc.to_geometry();
        assert!(plain.attributes.floats["mask"].iter().all(|v| *v == 0.0));
        let mut masked = doc.clone();
        masked.ensure_mask();
        masked.brush.kind = BrushKind::Mask;
        masked.brush.radius = 2.0;
        masked.brush.strength = 1.0;
        masked.brush.falloff = 0.0;
        stroke(&mut masked, &[(2.0, 2.0)]);
        let cooked = masked.to_geometry();
        let mask = &cooked.attributes.floats["mask"];
        assert_eq!(mask.len(), cooked.point_count());
        assert!(
            mask.iter().cloned().fold(0.0f32, f32::max) > 0.5,
            "the mask layer has coverage"
        );
        let (ix, iz) = masked.nearest(2.0, 2.0);
        let slot = iz * masked.samples() + ix;
        let color = cooked.colors[slot];
        assert!(
            color.x > color.y && color.z > color.y,
            "the masked sample is tinted violet: {color:?}"
        );
        // Out-of-order moves are refused and the base never leaves index 0.
        assert!(!masked.move_layer(0, 1));
        assert!(!masked.move_layer(1, -1));
    }
}
