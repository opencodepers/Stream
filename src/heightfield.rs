//! Heightfields: a 2D grid of heights with terrain operators on the CPU.
//!
//! A [`Heightfield`] is a row-major grid of heights in unit space, scaled to
//! world Y by `height_scale`. It lives on [`Geometry`] as an optional payload so
//! heightfield operators can chain in the SOP graph and convert to a triangle
//! mesh, point attributes or a point cloud for instancing. Every operator is
//! deterministic for a seed and parallelises independent rows across threads
//! where that is cheap.

use std::collections::HashMap;

use glam::{Vec2, Vec3};
use noise::NoiseFn;
use serde::{Deserialize, Serialize};

use crate::geometry::{Geometry, MAX_POINTS};

/// Largest grid width or depth the heightfield operators accept.
pub const MAX_RESOLUTION: u32 = 1024;

/// A 2D grid of heights with world size and height scale.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heightfield {
    /// Samples along X.
    pub width: u32,
    /// Samples along Z.
    pub depth: u32,
    /// Nominal square grid resolution (samples per side).
    pub resolution: u32,
    /// World extent on X and Z, centred on the origin.
    pub world_size: Vec2,
    /// Multiplier from stored heights to world Y.
    pub height_scale: f32,
    /// Row-major heights in unit space, `width * depth` values.
    pub heights: Vec<f32>,
}

impl Default for Heightfield {
    fn default() -> Self {
        Self::new(65, Vec2::splat(10.0), 1.0)
    }
}

impl Heightfield {
    /// A flat square heightfield of `resolution` samples per side.
    pub fn new(resolution: u32, world_size: Vec2, height_scale: f32) -> Self {
        let resolution = resolution.clamp(2, MAX_RESOLUTION);
        let count = (resolution as usize) * (resolution as usize);
        Self {
            width: resolution,
            depth: resolution,
            resolution,
            world_size: world_size.max(Vec2::splat(0.001)),
            height_scale: height_scale.max(0.0),
            heights: vec![0.0; count],
        }
    }

    /// A heightfield from explicit dimensions and heights.
    pub fn from_heights(
        width: u32,
        depth: u32,
        resolution: u32,
        world_size: Vec2,
        height_scale: f32,
        mut heights: Vec<f32>,
    ) -> Self {
        let width = width.clamp(2, MAX_RESOLUTION);
        let depth = depth.clamp(2, MAX_RESOLUTION);
        let count = (width as usize) * (depth as usize);
        heights.resize(count, 0.0);
        Self {
            width,
            depth,
            resolution: resolution.clamp(2, MAX_RESOLUTION),
            world_size: world_size.max(Vec2::splat(0.001)),
            height_scale: height_scale.max(0.0),
            heights,
        }
    }

    pub fn sample_count(&self) -> usize {
        self.heights.len()
    }

    /// World spacing between two neighbouring samples on X and Z.
    pub fn spacing(&self) -> (f32, f32) {
        let sx = self.world_size.x / (self.width.saturating_sub(1)).max(1) as f32;
        let sz = self.world_size.y / (self.depth.saturating_sub(1)).max(1) as f32;
        (sx.max(1e-6), sz.max(1e-6))
    }

    /// Stored unit height at a grid cell, clamped to the grid.
    #[allow(dead_code)]
    pub fn height(&self, x: usize, z: usize) -> f32 {
        let x = x.min(self.width as usize - 1);
        let z = z.min(self.depth as usize - 1);
        self.heights[z * self.width as usize + x]
    }

    /// World height at a grid cell.
    #[allow(dead_code)]
    pub fn world_height(&self, x: usize, z: usize) -> f32 {
        self.height(x, z) * self.height_scale
    }

    /// Bilinear sample of the stored height at `u`, `v` in `0..=1`.
    pub fn sample(&self, u: f32, v: f32) -> f32 {
        let w = self.width as usize;
        let d = self.depth as usize;
        let fx = u.clamp(0.0, 1.0) * (w - 1) as f32;
        let fz = v.clamp(0.0, 1.0) * (d - 1) as f32;
        let x0 = (fx.floor() as usize).min(w - 2);
        let z0 = (fz.floor() as usize).min(d - 2);
        let tx = fx - x0 as f32;
        let tz = fz - z0 as f32;
        let h00 = self.heights[z0 * w + x0];
        let h10 = self.heights[z0 * w + x0 + 1];
        let h01 = self.heights[(z0 + 1) * w + x0];
        let h11 = self.heights[(z0 + 1) * w + x0 + 1];
        let near = h00 + (h10 - h00) * tx;
        let far = h01 + (h11 - h01) * tx;
        near + (far - near) * tz
    }

    /// Bilinear world height at world coordinates `x`, `z`.
    #[allow(dead_code)]
    pub fn sample_world(&self, x: f32, z: f32) -> f32 {
        let u = x / self.world_size.x + 0.5;
        let v = z / self.world_size.y + 0.5;
        self.sample(u, v) * self.height_scale
    }

    /// World-space unit normal from the height gradient at `u`, `v`.
    pub fn normal_at(&self, u: f32, v: f32) -> Vec3 {
        let w = self.width as usize;
        let d = self.depth as usize;
        let (sx, sz) = self.spacing();
        let fx = u.clamp(0.0, 1.0) * (w - 1) as f32;
        let fz = v.clamp(0.0, 1.0) * (d - 1) as f32;
        let x0 = (fx.floor() as usize).min(w - 2);
        let z0 = (fz.floor() as usize).min(d - 2);
        let tx = fx - x0 as f32;
        let tz = fz - z0 as f32;
        let h00 = self.heights[z0 * w + x0];
        let h10 = self.heights[z0 * w + x0 + 1];
        let h01 = self.heights[(z0 + 1) * w + x0];
        let h11 = self.heights[(z0 + 1) * w + x0 + 1];
        let dhdx = (h10 - h00) * (1.0 - tz) + (h11 - h01) * tz;
        let dhdz = (h01 - h00) * (1.0 - tx) + (h11 - h10) * tx;
        let gx = dhdx * self.height_scale / sx;
        let gz = dhdz * self.height_scale / sz;
        Vec3::new(-gx, 1.0, -gz).normalize_or(Vec3::Y)
    }

    /// Lowest and highest stored unit height.
    pub fn range(&self) -> (f32, f32) {
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        for value in &self.heights {
            low = low.min(*value);
            high = high.max(*value);
        }
        if self.heights.is_empty() {
            (0.0, 0.0)
        } else {
            (low, high)
        }
    }

    /// Mean absolute height difference between neighbouring cells.
    #[allow(dead_code)]
    pub fn roughness(&self) -> f32 {
        let w = self.width as usize;
        let d = self.depth as usize;
        let mut sum = 0.0f32;
        let mut count = 0usize;
        for z in 0..d {
            for x in 0..w {
                let center = self.heights[z * w + x];
                if x + 1 < w {
                    sum += (self.heights[z * w + x + 1] - center).abs();
                    count += 1;
                }
                if z + 1 < d {
                    sum += (self.heights[(z + 1) * w + x] - center).abs();
                    count += 1;
                }
            }
        }
        if count == 0 { 0.0 } else { sum / count as f32 }
    }

    /// Convert to a triangle mesh with positions, normals, UVs, `height`
    /// attribute and height-based vertex colours. `lod` skips `2^lod` samples
    /// per side to make a lower detail mesh.
    pub fn to_geometry(&self, lod: u32) -> Geometry {
        let step = 1u32 << lod.min(4);
        let w = self.width;
        let d = self.depth;
        let cols = ((w - 1) / step + 1) as usize;
        let rows = ((d - 1) / step + 1) as usize;
        let mut geo = Geometry::with_capacity(cols * rows, (cols - 1) * (rows - 1) * 2);
        let (low, high) = self.range();
        let low_world = low * self.height_scale;
        let high_world = high * self.height_scale;
        let span = (high_world - low_world).max(1e-6);
        let mut uv = Vec::with_capacity(cols * rows);
        let mut heights = Vec::with_capacity(cols * rows);
        for j in 0..rows {
            let v = (j as u32 * step) as f32 / (d - 1).max(1) as f32;
            for i in 0..cols {
                let u = (i as u32 * step) as f32 / (w - 1).max(1) as f32;
                let h = self.sample(u, v);
                let world_y = h * self.height_scale;
                let position = Vec3::new(
                    (u - 0.5) * self.world_size.x,
                    world_y,
                    (v - 0.5) * self.world_size.y,
                );
                let normal = self.normal_at(u, v);
                let color = height_color((world_y - low_world) / span);
                geo.add_point(position, normal, color, 1.0);
                uv.push(Vec3::new(u, v, 0.0));
                heights.push(world_y);
            }
        }
        let stride = cols as u32;
        for j in 0..rows.saturating_sub(1) as u32 {
            for i in 0..cols.saturating_sub(1) as u32 {
                let a = j * stride + i;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                geo.add_tri(a, c, d);
                geo.add_tri(a, d, b);
            }
        }
        geo.attributes.vectors.insert("uv".to_string(), uv);
        geo.attributes.floats.insert("height".to_string(), heights);
        geo.heightfield = Some(self.clone());
        geo
    }

    /// Slope mask: 0 on flat ground, near 1 on a vertical cliff.
    pub fn slope_mask(&self) -> Vec<f32> {
        let w = self.width as usize;
        let d = self.depth as usize;
        let (sx, sz) = self.spacing();
        parallel_rows(d, w, |z, row| {
            for (x, slot) in row.iter_mut().enumerate() {
                let xl = x.saturating_sub(1);
                let xr = (x + 1).min(w - 1);
                let zl = z.saturating_sub(1);
                let zr = (z + 1).min(d - 1);
                let dx = (self.heights[z * w + xr] - self.heights[z * w + xl]) * self.height_scale
                    / ((xr - xl).max(1) as f32 * sx);
                let dz = (self.heights[zr * w + x] - self.heights[zl * w + x]) * self.height_scale
                    / ((zr - zl).max(1) as f32 * sz);
                let ny = 1.0 / (1.0 + dx * dx + dz * dz).sqrt();
                *slot = (1.0 - ny).clamp(0.0, 1.0);
            }
        })
    }

    /// Height mask: remaps world height from `min_height..max_height` to 0..1.
    pub fn height_mask(&self, min_height: f32, max_height: f32) -> Vec<f32> {
        let span = max_height - min_height;
        let span = if span.abs() < 1e-6 { 1e-6 } else { span };
        self.heights
            .iter()
            .map(|h| ((h * self.height_scale - min_height) / span).clamp(0.0, 1.0))
            .collect()
    }

    /// Curvature mask: 0.5 on flat ground, above 0.5 on convex ridges and
    /// below 0.5 in concave valleys.
    pub fn curvature_mask(&self, scale: f32) -> Vec<f32> {
        let w = self.width as usize;
        let d = self.depth as usize;
        let (sx, sz) = self.spacing();
        let cell = 0.5 * (sx + sz);
        parallel_rows(d, w, |z, row| {
            for (x, slot) in row.iter_mut().enumerate() {
                let xl = x.saturating_sub(1);
                let xr = (x + 1).min(w - 1);
                let zl = z.saturating_sub(1);
                let zr = (z + 1).min(d - 1);
                let center = self.heights[z * w + x];
                let average = 0.25
                    * (self.heights[z * w + xl]
                        + self.heights[z * w + xr]
                        + self.heights[zl * w + x]
                        + self.heights[zr * w + x]);
                let curvature = (center - average) * self.height_scale / cell;
                *slot = (0.5 + 0.5 * curvature * scale).clamp(0.0, 1.0);
            }
        })
    }

    /// Convert to a geometry and write `values` as a float attribute `name`.
    pub fn geometry_with_mask(&self, name: &str, values: &[f32]) -> Geometry {
        let mut geo = self.to_geometry(0);
        let name = name.trim();
        if !name.is_empty() {
            let mut column = values.to_vec();
            column.resize(geo.point_count(), 0.0);
            geo.attributes.floats.insert(name.to_string(), column);
        }
        geo
    }
}

/// Height ramp used by the viewport's height-based terrain shading.
pub fn height_color(t: f32) -> Vec3 {
    const STOPS: [(f32, [f32; 3]); 6] = [
        (0.0, [0.05, 0.14, 0.06]),
        (0.25, [0.08, 0.22, 0.07]),
        (0.50, [0.16, 0.26, 0.10]),
        (0.72, [0.28, 0.22, 0.14]),
        (0.88, [0.30, 0.28, 0.26]),
        (1.0, [0.62, 0.64, 0.66]),
    ];
    if t <= 0.0 {
        return Vec3::from_array(STOPS[0].1);
    }
    let t = t.clamp(0.0, 1.0);
    for window in STOPS.windows(2) {
        let (a_t, a) = window[0];
        let (b_t, b) = window[1];
        if t <= b_t {
            let k = (t - a_t) / (b_t - a_t).max(1e-6);
            return Vec3::from_array(a).lerp(Vec3::from_array(b), k);
        }
    }
    Vec3::from_array(STOPS[STOPS.len() - 1].1)
}

/// Fill `rows * cols` values by row, splitting rows across threads when the
/// grid is large enough to pay for it.
fn parallel_rows<T: Send + Default + Clone>(
    rows: usize,
    cols: usize,
    fill: impl Fn(usize, &mut [T]) + Sync,
) -> Vec<T> {
    let mut out = vec![T::default(); rows * cols];
    #[cfg(target_arch = "wasm32")]
    {
        // The browser build has no threads: fill every row on the main thread.
        for (row, slots) in out.chunks_mut(cols).enumerate() {
            fill(row, slots);
        }
        out
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let threads = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(1)
            .clamp(1, 8)
            .min(rows.max(1));
        if threads <= 1 || rows * cols < 4096 {
            for (row, slots) in out.chunks_mut(cols).enumerate() {
                fill(row, slots);
            }
            return out;
        }
        let rows_per = rows.div_ceil(threads);
        let fill = &fill;
        std::thread::scope(|scope| {
            for (chunk_index, chunk) in out.chunks_mut(rows_per * cols).enumerate() {
                let start = chunk_index * rows_per;
                scope.spawn(move || {
                    for (offset, slots) in chunk.chunks_mut(cols).enumerate() {
                        fill(start + offset, slots);
                    }
                });
            }
        });
        out
    }
}

// ---- noise --------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoisePattern {
    Perlin,
    Simplex,
    Worley,
}

impl NoisePattern {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => NoisePattern::Simplex,
            2 => NoisePattern::Worley,
            _ => NoisePattern::Perlin,
        }
    }
}

enum NoiseSource {
    Perlin(noise::Perlin),
    Simplex(noise::OpenSimplex),
    Worley(noise::Worley),
}

impl NoiseSource {
    fn new(pattern: NoisePattern, seed: u32) -> Self {
        match pattern {
            NoisePattern::Perlin => NoiseSource::Perlin(noise::Perlin::new(seed)),
            NoisePattern::Simplex => NoiseSource::Simplex(noise::OpenSimplex::new(seed)),
            NoisePattern::Worley => NoiseSource::Worley(
                noise::Worley::new(seed)
                    .set_distance_function(noise::core::worley::distance_functions::euclidean)
                    .set_return_type(noise::core::worley::ReturnType::Distance),
            ),
        }
    }

    fn sample(&self, x: f64, y: f64) -> f32 {
        match self {
            NoiseSource::Perlin(noise) => ((noise.get([x, y]) as f32) * 0.5 + 0.5).clamp(0.0, 1.0),
            NoiseSource::Simplex(noise) => ((noise.get([x, y]) as f32) * 0.5 + 0.5).clamp(0.0, 1.0),
            NoiseSource::Worley(noise) => 1.0 - (noise.get([x, y]) as f32).clamp(0.0, 1.0),
        }
    }
}

/// Fractal noise heightfield. Perlin and Simplex are centred on 0.5, Worley
/// peaks at its feature points. Octaves add finer detail with `lacunarity` and
/// `gain`.
#[allow(clippy::too_many_arguments)]
pub fn noise_field(
    resolution: u32,
    world_size: Vec2,
    height_scale: f32,
    pattern: NoisePattern,
    frequency: f32,
    octaves: u32,
    lacunarity: f32,
    gain: f32,
    seed: u32,
    offset: Vec2,
) -> Heightfield {
    let mut field = Heightfield::new(resolution, world_size, height_scale);
    let w = field.width as usize;
    let d = field.depth as usize;
    let octaves = octaves.clamp(1, 8);
    let frequency = frequency.max(0.0001);
    let lacunarity = lacunarity.clamp(1.0, 8.0);
    let gain = gain.clamp(0.0, 1.0);
    let world = field.world_size;
    let heights = parallel_rows(d, w, |z, row| {
        let source = NoiseSource::new(pattern, seed);
        let v = z as f32 / (d - 1).max(1) as f32;
        for (x, slot) in row.iter_mut().enumerate() {
            let u = x as f32 / (w - 1).max(1) as f32;
            let mut sum = 0.0f32;
            let mut amplitude = 1.0f32;
            let mut step = frequency;
            for _ in 0..octaves {
                let px = ((u - 0.5) * world.x * step + offset.x) as f64;
                let py = ((v - 0.5) * world.y * step + offset.y) as f64;
                sum += source.sample(px, py) * amplitude;
                amplitude *= gain;
                step *= lacunarity;
            }
            *slot = sum;
        }
    });
    field.heights = heights;
    field
}

// ---- shapes -------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    Cone,
    Ridge,
    Island,
    Ramp,
}

impl ShapeKind {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => ShapeKind::Ridge,
            2 => ShapeKind::Island,
            3 => ShapeKind::Ramp,
            _ => ShapeKind::Cone,
        }
    }
}

/// A base terrain shape centred on `center`, in world units. Cone and island
/// use `radius` as their reach; ridge and ramp use it as their half width or
/// half length and turn with `angle_degrees`.
#[allow(clippy::too_many_arguments)]
pub fn shape_field(
    resolution: u32,
    world_size: Vec2,
    height_scale: f32,
    shape: ShapeKind,
    center: Vec2,
    radius: f32,
    falloff: f32,
    angle_degrees: f32,
) -> Heightfield {
    let mut field = Heightfield::new(resolution, world_size, height_scale);
    let w = field.width as usize;
    let d = field.depth as usize;
    let radius = radius.max(0.001);
    let falloff = falloff.clamp(0.05, 8.0);
    let angle = angle_degrees.to_radians();
    let (sin_a, cos_a) = angle.sin_cos();
    let world = field.world_size;
    let heights = parallel_rows(d, w, |z, row| {
        let v = z as f32 / (d - 1).max(1) as f32;
        let pz = (v - 0.5) * world.y - center.y;
        for (x, slot) in row.iter_mut().enumerate() {
            let u = x as f32 / (w - 1).max(1) as f32;
            let px = (u - 0.5) * world.x - center.x;
            let along = px * cos_a + pz * sin_a;
            let across = -px * sin_a + pz * cos_a;
            let distance = (px * px + pz * pz).sqrt();
            *slot = match shape {
                ShapeKind::Cone => (1.0 - distance / radius).clamp(0.0, 1.0),
                ShapeKind::Ridge => {
                    let profile = (1.0 - across.abs() / radius).clamp(0.0, 1.0);
                    profile.powf(falloff)
                }
                ShapeKind::Island => {
                    let t = (distance / radius).clamp(0.0, 1.0);
                    (1.0 - t * t).powf(falloff).clamp(0.0, 1.0)
                }
                ShapeKind::Ramp => {
                    let t = (along / (2.0 * radius) + 0.5).clamp(0.0, 1.0);
                    t.powf(falloff)
                }
            };
        }
    });
    field.heights = heights;
    field
}

// ---- blur and adjust ----------------------------------------------------------

/// Separable box blur blended with the input by `strength`.
pub fn blur(field: &Heightfield, radius: u32, iterations: u32, strength: f32) -> Heightfield {
    let mut out = field.clone();
    let w = field.width as usize;
    let d = field.depth as usize;
    let radius = radius.clamp(1, 64) as usize;
    let strength = strength.clamp(0.0, 1.0);
    let span = (radius * 2 + 1) as f32;
    for _ in 0..iterations.clamp(1, 64) {
        let heights = out.heights.clone();
        let horizontal = parallel_rows(d, w, |z, row| {
            for (x, slot) in row.iter_mut().enumerate() {
                let mut sum = 0.0f32;
                for k in 0..=radius * 2 {
                    let xx = (x + k).saturating_sub(radius).min(w - 1);
                    sum += heights[z * w + xx];
                }
                let center = heights[z * w + x];
                *slot = center + (sum / span - center) * strength;
            }
        });
        out.heights = parallel_rows(d, w, |z, row| {
            for (x, slot) in row.iter_mut().enumerate() {
                let mut sum = 0.0f32;
                for k in 0..=radius * 2 {
                    let zz = (z + k).saturating_sub(radius).min(d - 1);
                    sum += horizontal[zz * w + x];
                }
                let center = horizontal[z * w + x];
                *slot = center + (sum / span - center) * strength;
            }
        });
    }
    out
}

/// Remap heights from one range to another, scale, offset, invert and clamp.
#[allow(clippy::too_many_arguments)]
pub fn adjust(
    field: &Heightfield,
    from_min: f32,
    from_max: f32,
    to_min: f32,
    to_max: f32,
    multiply: f32,
    add: f32,
    clamp_min: f32,
    clamp_max: f32,
    invert: bool,
) -> Heightfield {
    let mut out = field.clone();
    let from_span = from_max - from_min;
    let from_span = if from_span.abs() < 1e-6 {
        1e-6
    } else {
        from_span
    };
    let low = clamp_min.min(clamp_max);
    let high = clamp_min.max(clamp_max);
    for height in &mut out.heights {
        let t = (*height - from_min) / from_span;
        let mut value = to_min + t * (to_max - to_min);
        value = value * multiply + add;
        if invert {
            value = 1.0 - value;
        }
        *height = value.clamp(low, high);
    }
    out
}

// ---- erosion ------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn new(seed: u32) -> Self {
        Rng((seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03)
    }

    fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 32) as u32
    }

    fn next_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / 16_777_216.0
    }
}

fn bilinear_at(field: &Heightfield, x: f32, z: f32) -> f32 {
    let w = field.width as usize;
    let d = field.depth as usize;
    let x = x.clamp(0.0, (w - 1) as f32);
    let z = z.clamp(0.0, (d - 1) as f32);
    let x0 = (x.floor() as usize).min(w - 2);
    let z0 = (z.floor() as usize).min(d - 2);
    let tx = x - x0 as f32;
    let tz = z - z0 as f32;
    let h00 = field.heights[z0 * w + x0];
    let h10 = field.heights[z0 * w + x0 + 1];
    let h01 = field.heights[(z0 + 1) * w + x0];
    let h11 = field.heights[(z0 + 1) * w + x0 + 1];
    let near = h00 + (h10 - h00) * tx;
    let far = h01 + (h11 - h01) * tx;
    near + (far - near) * tz
}

/// Distribute `amount` across cells under a circular brush centred at `x`, `z`
/// in grid coordinates. Weights are normalised so the total change is `amount`.
fn brush_cells(w: usize, d: usize, x: f32, z: f32, radius: f32, mut apply: impl FnMut(usize, f32)) {
    let radius = radius.max(0.5);
    let extent = radius.ceil() as i32;
    let cx = x.floor() as i32;
    let cz = z.floor() as i32;
    let mut cells: Vec<(usize, f32)> = Vec::with_capacity(16);
    let mut total = 0.0f32;
    for dz in -extent..=extent {
        let zz = cz + dz;
        if zz < 0 || zz >= d as i32 {
            continue;
        }
        for dx in -extent..=extent {
            let xx = cx + dx;
            if xx < 0 || xx >= w as i32 {
                continue;
            }
            let distance = ((xx as f32 - x).powi(2) + (zz as f32 - z).powi(2)).sqrt();
            if distance <= radius {
                let weight = (radius - distance).max(0.0);
                if weight > 0.0 {
                    cells.push((zz as usize * w + xx as usize, weight));
                    total += weight;
                }
            }
        }
    }
    if total <= 0.0 {
        return;
    }
    for (index, weight) in cells {
        apply(index, weight / total);
    }
}

/// Deterministic droplet hydraulic erosion. Droplets pick up sediment on
/// downhills, deposit it when the slope eases and evaporate over `max_steps`.
#[allow(clippy::too_many_arguments)]
pub fn hydraulic_erode(
    field: &Heightfield,
    particles: u32,
    max_steps: u32,
    inertia: f32,
    sediment_capacity: f32,
    erode_rate: f32,
    deposit_rate: f32,
    evaporation: f32,
    gravity: f32,
    brush_radius: f32,
    seed: u32,
) -> Heightfield {
    let mut out = field.clone();
    let w = out.width as usize;
    let d = out.depth as usize;
    if w < 3 || d < 3 {
        return out;
    }
    let particles = particles.clamp(1, 500_000);
    let max_steps = max_steps.clamp(1, 512);
    let inertia = inertia.clamp(0.0, 1.0);
    let sediment_capacity = sediment_capacity.max(0.0);
    let erode_rate = erode_rate.clamp(0.0, 1.0);
    let deposit_rate = deposit_rate.clamp(0.0, 1.0);
    let evaporation = evaporation.clamp(0.0, 1.0);
    let gravity = gravity.max(0.0);
    let brush_radius = brush_radius.clamp(0.5, 16.0);
    let mut rng = Rng::new(seed);
    let max_x = (w - 1) as f32;
    let max_z = (d - 1) as f32;
    for _ in 0..particles {
        let mut x = rng.next_f32() * max_x;
        let mut z = rng.next_f32() * max_z;
        let mut dir_x = 0.0f32;
        let mut dir_z = 0.0f32;
        let mut speed = 1.0f32;
        let mut water = 1.0f32;
        let mut sediment = 0.0f32;
        for _ in 0..max_steps {
            let old_height = bilinear_at(&out, x, z);
            let grad_x = (bilinear_at(&out, x + 1.0, z) - bilinear_at(&out, x - 1.0, z)) * 0.5;
            let grad_z = (bilinear_at(&out, x, z + 1.0) - bilinear_at(&out, x, z - 1.0)) * 0.5;
            dir_x = dir_x * inertia - grad_x * (1.0 - inertia);
            dir_z = dir_z * inertia - grad_z * (1.0 - inertia);
            let length = (dir_x * dir_x + dir_z * dir_z).sqrt();
            if length < 1e-6 {
                let angle = rng.next_f32() * std::f32::consts::TAU;
                dir_x = angle.cos();
                dir_z = angle.sin();
            } else {
                dir_x /= length;
                dir_z /= length;
            }
            let next_x = x + dir_x;
            let next_z = z + dir_z;
            if next_x < 1.0 || next_x > max_x - 1.0 || next_z < 1.0 || next_z > max_z - 1.0 {
                break;
            }
            x = next_x;
            z = next_z;
            let new_height = bilinear_at(&out, x, z);
            let delta = new_height - old_height;
            let capacity = (-delta * speed * water * sediment_capacity * 0.1).max(0.0001);
            if sediment > capacity || delta > 0.0 {
                let amount = if delta > 0.0 {
                    delta.min(sediment)
                } else {
                    ((sediment - capacity) * deposit_rate)
                        .max(0.0)
                        .min(sediment)
                };
                if amount > 0.0 {
                    let mut deposits: Vec<(usize, f32)> = Vec::new();
                    brush_cells(w, d, x, z, brush_radius, |index, weight| {
                        deposits.push((index, amount * weight));
                    });
                    let mut deposited = 0.0f32;
                    for (index, add) in deposits {
                        if add <= 0.0 {
                            continue;
                        }
                        let px = index % w;
                        let pz = index / w;
                        let mut cap = f32::NEG_INFINITY;
                        if px > 0 {
                            cap = cap.max(out.heights[index - 1]);
                        }
                        if px + 1 < w {
                            cap = cap.max(out.heights[index + 1]);
                        }
                        if pz > 0 {
                            cap = cap.max(out.heights[index - w]);
                        }
                        if pz + 1 < d {
                            cap = cap.max(out.heights[index + w]);
                        }
                        if !cap.is_finite() {
                            cap = out.heights[index];
                        }
                        let room = (cap - out.heights[index]).max(0.0);
                        let added = add.min(room);
                        out.heights[index] += added;
                        deposited += added;
                    }
                    sediment -= deposited;
                }
            } else {
                let amount = ((capacity - sediment) * erode_rate).max(0.0).min(-delta);
                if amount > 0.0 {
                    let mut removed = 0.0f32;
                    brush_cells(w, d, x, z, brush_radius, |index, weight| {
                        let take = (amount * weight).min(out.heights[index].max(0.0));
                        out.heights[index] -= take;
                        removed += take;
                    });
                    sediment += removed;
                }
            }
            speed = (speed * speed + (old_height - new_height) * gravity)
                .max(0.0)
                .sqrt()
                .min(8.0);
            water *= 1.0 - evaporation;
            if water < 1e-4 {
                break;
            }
        }
    }
    out
}

/// Talus limits for axis and diagonal neighbour steps in stored height units.
fn talus_limits(field: &Heightfield, talus_degrees: f32) -> (f32, f32, f32) {
    let tan = talus_degrees.clamp(0.1, 89.9).to_radians().tan();
    let (sx, sz) = field.spacing();
    let scale = field.height_scale.max(1e-6);
    (
        tan * sx / scale,
        tan * sz / scale,
        tan * (sx * sx + sz * sz).sqrt() / scale,
    )
}

/// Thermal erosion: material slides from every cell to any neighbour whose
/// drop exceeds the talus angle. Mass is conserved and the result settles at
/// or below the talus slope.
pub fn thermal_erode(
    field: &Heightfield,
    talus_degrees: f32,
    iterations: u32,
    rate: f32,
) -> Heightfield {
    let mut out = field.clone();
    let w = out.width as usize;
    let d = out.depth as usize;
    let (limit_x, limit_z, limit_d) = talus_limits(&out, talus_degrees);
    let rate = rate.clamp(0.0, 1.0) * 0.5;
    let neighbors = [
        (-1i32, 0i32, limit_x),
        (1, 0, limit_x),
        (0, -1, limit_z),
        (0, 1, limit_z),
        (-1, -1, limit_d),
        (1, -1, limit_d),
        (-1, 1, limit_d),
        (1, 1, limit_d),
    ];
    for _ in 0..iterations.clamp(1, 512) {
        for z in 0..d {
            for x in 0..w {
                let idx = z * w + x;
                for (dx, dz, limit) in neighbors {
                    let nx = x as i32 + dx;
                    let nz = z as i32 + dz;
                    if nx < 0 || nz < 0 || nx >= w as i32 || nz >= d as i32 {
                        continue;
                    }
                    let nidx = nz as usize * w + nx as usize;
                    let drop = out.heights[idx] - out.heights[nidx];
                    if drop > limit {
                        let amount = (drop - limit) * rate;
                        out.heights[idx] -= amount;
                        out.heights[nidx] += amount;
                    }
                }
            }
        }
    }
    out
}

/// Slump: large-scale mass wasting toward the single lowest neighbour when
/// its drop exceeds the talus angle. Mass is conserved.
pub fn slump(field: &Heightfield, talus_degrees: f32, iterations: u32, rate: f32) -> Heightfield {
    let mut out = field.clone();
    let w = out.width as usize;
    let d = out.depth as usize;
    let (limit_x, limit_z, limit_d) = talus_limits(&out, talus_degrees);
    let rate = rate.clamp(0.0, 1.0) * 0.5;
    let neighbors = [
        (-1i32, 0i32, limit_x),
        (1, 0, limit_x),
        (0, -1, limit_z),
        (0, 1, limit_z),
        (-1, -1, limit_d),
        (1, -1, limit_d),
        (-1, 1, limit_d),
        (1, 1, limit_d),
    ];
    for _ in 0..iterations.clamp(1, 512) {
        for z in 0..d {
            for x in 0..w {
                let idx = z * w + x;
                let mut lowest: Option<(usize, f32)> = None;
                for (dx, dz, limit) in neighbors {
                    let nx = x as i32 + dx;
                    let nz = z as i32 + dz;
                    if nx < 0 || nz < 0 || nx >= w as i32 || nz >= d as i32 {
                        continue;
                    }
                    let nidx = nz as usize * w + nx as usize;
                    let excess = out.heights[idx] - out.heights[nidx] - limit;
                    if excess > 0.0 && lowest.is_none_or(|(_, best)| excess > best) {
                        lowest = Some((nidx, excess));
                    }
                }
                if let Some((nidx, excess)) = lowest {
                    let amount = excess * rate;
                    out.heights[idx] -= amount;
                    out.heights[nidx] += amount;
                }
            }
        }
    }
    out
}

// ---- layers -------------------------------------------------------------------

/// Add heightfield layers together. Each layer is resampled to the highest
/// resolution and its world heights are summed.
pub fn merge_layers(parts: &[&Geometry]) -> Option<Geometry> {
    let fields: Vec<&Heightfield> = parts
        .iter()
        .map(|geometry| geometry.heightfield.as_ref())
        .collect::<Option<Vec<_>>>()?;
    let first = fields.first()?;
    if fields.len() == 1 {
        return Some(parts[0].clone());
    }
    let resolution = fields
        .iter()
        .map(|field| field.width.max(field.depth))
        .max()
        .unwrap_or(first.resolution);
    let height_scale = fields
        .iter()
        .map(|field| field.height_scale)
        .fold(0.0f32, f32::max)
        .max(1e-6);
    let mut target = Heightfield::from_heights(
        resolution,
        resolution,
        resolution,
        first.world_size,
        height_scale,
        vec![0.0; (resolution as usize) * (resolution as usize)],
    );
    let w = target.width as usize;
    let d = target.depth as usize;
    for z in 0..d {
        let v = z as f32 / (d - 1).max(1) as f32;
        for x in 0..w {
            let u = x as f32 / (w - 1).max(1) as f32;
            let mut sum = 0.0f32;
            for field in &fields {
                sum += field.sample(u, v) * field.height_scale;
            }
            target.heights[z * w + x] = sum / height_scale;
        }
    }
    Some(target.to_geometry(0))
}

// ---- scatter ------------------------------------------------------------------

fn sample_mask(mask: &[f32], w: usize, d: usize, u: f32, v: f32) -> f32 {
    let fx = u.clamp(0.0, 1.0) * (w - 1) as f32;
    let fz = v.clamp(0.0, 1.0) * (d - 1) as f32;
    let x0 = (fx.floor() as usize).min(w - 2);
    let z0 = (fz.floor() as usize).min(d - 2);
    let tx = fx - x0 as f32;
    let tz = fz - z0 as f32;
    let m00 = mask[z0 * w + x0];
    let m10 = mask[z0 * w + x0 + 1];
    let m01 = mask[(z0 + 1) * w + x0];
    let m11 = mask[(z0 + 1) * w + x0 + 1];
    let near = m00 + (m10 - m00) * tx;
    let far = m01 + (m11 - m01) * tx;
    near + (far - near) * tz
}

/// Scatter points on a heightfield where the density `mask` lies inside
/// `min_mask..max_mask`. Points are weighted by the mask, keep at least
/// `min_spacing` apart in world XZ and are deterministic for `seed`.
#[allow(clippy::too_many_arguments)]
pub fn scatter_points(
    field: &Heightfield,
    mask: &[f32],
    min_mask: f32,
    max_mask: f32,
    count: usize,
    min_spacing: f32,
    seed: u32,
    point_scale: f32,
) -> Geometry {
    let mut points = Geometry::new();
    let w = field.width as usize;
    let d = field.depth as usize;
    if w < 2 || d < 2 || mask.len() != w * d || count == 0 {
        return points;
    }
    let count = count.min(MAX_POINTS);
    let low = min_mask.min(max_mask);
    let high = min_mask.max(max_mask);
    let spacing = min_spacing.max(0.0);
    let cell = spacing.max(1e-3);
    let mut buckets: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
    let mut rng = Rng::new(seed);
    let max_attempts = count.saturating_mul(32).max(count);
    let (h_low, h_high) = field.range();
    let h_span = (h_high - h_low).max(1e-6);
    let mut attempts = 0usize;
    while points.point_count() < count && attempts < max_attempts {
        attempts += 1;
        let u = rng.next_f32();
        let v = rng.next_f32();
        let value = sample_mask(mask, w, d, u, v);
        if !value.is_finite() || value < low || value > high {
            continue;
        }
        let weight = value.clamp(0.0, 1.0);
        if weight <= 0.0 || rng.next_f32() > weight {
            continue;
        }
        let wx = (u - 0.5) * field.world_size.x;
        let wz = (v - 0.5) * field.world_size.y;
        if spacing > 0.0 {
            let cx = (wx / cell).floor() as i32;
            let cz = (wz / cell).floor() as i32;
            let mut blocked = false;
            'neighbours: for dz in -1..=1 {
                for dx in -1..=1 {
                    if let Some(bucket) = buckets.get(&(cx + dx, cz + dz)) {
                        for &index in bucket {
                            let position = points.positions[index as usize];
                            let ox = position.x - wx;
                            let oz = position.z - wz;
                            if ox * ox + oz * oz < spacing * spacing {
                                blocked = true;
                                break 'neighbours;
                            }
                        }
                    }
                }
            }
            if blocked {
                continue;
            }
        }
        let height = field.sample(u, v);
        let world_y = height * field.height_scale;
        let normal = field.normal_at(u, v);
        let color = height_color((height - h_low) / h_span);
        let position = Vec3::new(wx, world_y, wz);
        let index = points.add_point(position, normal, color, point_scale.max(0.001));
        let slope = (1.0 - normal.y).clamp(0.0, 1.0);
        let total = points.point_count();
        points.attributes.set_float("mask", total, &[index], value);
        points.attributes.set_float("slope", total, &[index], slope);
        points
            .attributes
            .set_float("height", total, &[index], world_y);
        if spacing > 0.0 && attempts <= max_attempts {
            let key = ((wx / cell).floor() as i32, (wz / cell).floor() as i32);
            buckets.entry(key).or_default().push(index);
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Graph;
    use crate::nodes::{self, NodeKind, Value, Values};

    fn evaluate_node(kind: NodeKind, input: Option<&Geometry>, params: &[Value]) -> Geometry {
        let mut values = nodes::defaults(kind);
        for (index, value) in params.iter().enumerate() {
            if index < values.0.len() {
                values.0[index] = value.clone();
            }
        }
        nodes::evaluate(kind, &[input], &values)
    }

    #[test]
    fn noise_is_deterministic_and_differs_between_seeds() {
        let first = noise_field(
            33,
            Vec2::splat(10.0),
            1.0,
            NoisePattern::Perlin,
            1.0,
            4,
            2.0,
            0.5,
            7,
            Vec2::ZERO,
        );
        let again = noise_field(
            33,
            Vec2::splat(10.0),
            1.0,
            NoisePattern::Perlin,
            1.0,
            4,
            2.0,
            0.5,
            7,
            Vec2::ZERO,
        );
        assert_eq!(first, again, "same seed must produce the same field");
        let other = noise_field(
            33,
            Vec2::splat(10.0),
            1.0,
            NoisePattern::Perlin,
            1.0,
            4,
            2.0,
            0.5,
            8,
            Vec2::ZERO,
        );
        assert_ne!(
            first.heights, other.heights,
            "a new seed must change the field"
        );

        for pattern in [
            NoisePattern::Perlin,
            NoisePattern::Simplex,
            NoisePattern::Worley,
        ] {
            let field = noise_field(
                17,
                Vec2::splat(10.0),
                1.0,
                pattern,
                1.0,
                3,
                2.0,
                0.5,
                3,
                Vec2::ZERO,
            );
            let (low, high) = field.range();
            assert!(high - low > 0.05, "{pattern:?} noise must vary");
        }
    }

    #[test]
    fn noise_octaves_add_detail() {
        let one = noise_field(
            65,
            Vec2::splat(10.0),
            1.0,
            NoisePattern::Perlin,
            0.5,
            1,
            2.0,
            0.5,
            5,
            Vec2::ZERO,
        );
        let many = noise_field(
            65,
            Vec2::splat(10.0),
            1.0,
            NoisePattern::Perlin,
            0.5,
            5,
            2.0,
            0.5,
            5,
            Vec2::ZERO,
        );
        assert!(
            many.roughness() > one.roughness() * 1.20,
            "octaves must add fine detail: {} vs {}",
            many.roughness(),
            one.roughness()
        );
    }

    #[test]
    fn shapes_make_cone_ridge_island_and_ramp() {
        let cone = shape_field(
            33,
            Vec2::splat(10.0),
            2.0,
            ShapeKind::Cone,
            Vec2::ZERO,
            4.0,
            1.0,
            0.0,
        );
        assert!((cone.world_height(16, 16) - 2.0).abs() < 1e-4);
        assert!(cone.world_height(1, 16) < 1e-4);
        assert!(cone.height(4, 16) > cone.height(2, 16));

        let ridge = shape_field(
            33,
            Vec2::splat(10.0),
            1.0,
            ShapeKind::Ridge,
            Vec2::ZERO,
            3.0,
            1.0,
            0.0,
        );
        assert!(ridge.height(16, 16) > 0.99);
        assert!(ridge.height(16, 1) < 0.05);

        let island = shape_field(
            33,
            Vec2::splat(10.0),
            1.0,
            ShapeKind::Island,
            Vec2::ZERO,
            4.0,
            1.0,
            0.0,
        );
        assert!(island.height(16, 16) > 0.99);
        assert!(island.height(0, 0) < 0.05);

        let ramp = shape_field(
            33,
            Vec2::splat(10.0),
            1.0,
            ShapeKind::Ramp,
            Vec2::ZERO,
            4.0,
            1.0,
            0.0,
        );
        assert!(ramp.height(0, 16) < 0.10);
        assert!(ramp.height(32, 16) > 0.90);
        assert!(ramp.height(16, 16) > 0.45 && ramp.height(16, 16) < 0.55);
    }

    #[test]
    fn blur_and_adjust_change_heights() {
        let noise = noise_field(
            33,
            Vec2::splat(10.0),
            1.0,
            NoisePattern::Perlin,
            2.0,
            1,
            2.0,
            0.5,
            9,
            Vec2::ZERO,
        );
        let blurred = blur(&noise, 2, 2, 1.0);
        assert!(
            blurred.roughness() < noise.roughness(),
            "blur must smooth the field"
        );
        assert_eq!(blurred.heights.len(), noise.heights.len());

        let adjusted = adjust(&noise, 0.0, 1.0, 0.0, 2.0, 0.5, 0.25, 0.0, 1.0, false);
        for (before, after) in noise.heights.iter().zip(&adjusted.heights) {
            let expected = ((before * 2.0) * 0.5 + 0.25).clamp(0.0, 1.0);
            assert!((expected - after).abs() < 1e-5, "{expected} vs {after}");
        }
        let inverted = adjust(&noise, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, true);
        for (before, after) in noise.heights.iter().zip(&inverted.heights) {
            assert!((1.0 - before - after).abs() < 1e-5);
        }
        let clamped = adjust(&noise, 0.0, 1.0, 0.0, 1.0, 1.0, 5.0, 0.0, 1.0, false);
        assert!(
            clamped
                .heights
                .iter()
                .all(|value| (*value - 1.0).abs() < 1e-6)
        );
    }

    #[test]
    fn hydraulic_erosion_lowers_peaks_fills_valleys_and_is_stable() {
        let noise = noise_field(
            49,
            Vec2::splat(10.0),
            1.0,
            NoisePattern::Perlin,
            0.8,
            3,
            2.0,
            0.5,
            12,
            Vec2::ZERO,
        );
        let before = noise.clone();
        let eroded = hydraulic_erode(&before, 3000, 32, 0.08, 4.0, 0.2, 0.5, 0.01, 4.0, 3.0, 5);
        let (low_before, high_before) = before.range();
        let (low_after, high_after) = eroded.range();
        assert!(
            high_after < high_before - 1e-4,
            "erosion must lower peaks: {high_after} vs {high_before}"
        );
        let mut sorted = before.heights.clone();
        sorted.sort_by(f32::total_cmp);
        let threshold = sorted[sorted.len() / 4];
        let mut valley_cells = 0usize;
        let mut raised = 0usize;
        for (before_height, after_height) in before.heights.iter().zip(&eroded.heights) {
            if *before_height <= threshold {
                valley_cells += 1;
                if *after_height > *before_height + 1e-3 {
                    raised += 1;
                }
            }
        }
        assert!(
            valley_cells > 0 && raised * 3 > valley_cells,
            "erosion must fill valleys: {raised}/{valley_cells} low cells gained height"
        );
        let range_change = (high_after - low_after) - (high_before - low_before);
        assert!(
            range_change.abs() > 0.02,
            "erosion must change the height range, got {range_change}"
        );
        let rough_change = eroded.roughness() - before.roughness();
        assert!(
            rough_change.abs() > 0.002,
            "erosion must change roughness, got {rough_change}"
        );
        let repeated = hydraulic_erode(&before, 3000, 32, 0.08, 4.0, 0.2, 0.5, 0.01, 4.0, 3.0, 5);
        assert_eq!(
            eroded.heights, repeated.heights,
            "seed must be deterministic"
        );
        let twice = hydraulic_erode(&eroded, 3000, 32, 0.08, 4.0, 0.2, 0.5, 0.01, 4.0, 3.0, 5);
        assert!(twice.heights.iter().all(|value| value.is_finite()));
        assert!(
            twice.range().1 <= eroded.range().1 + 1e-3,
            "a second pass must not raise the peak"
        );
        assert!(
            twice.range().1 - twice.range().0 <= eroded.range().1 - eroded.range().0 + 0.05,
            "a second pass must stay stable"
        );
    }

    fn steep_cone() -> Heightfield {
        shape_field(
            41,
            Vec2::splat(4.0),
            3.0,
            ShapeKind::Cone,
            Vec2::ZERO,
            2.0,
            1.0,
            0.0,
        )
    }

    fn assert_respects_talus(field: &Heightfield, talus_degrees: f32) {
        let w = field.width as usize;
        let d = field.depth as usize;
        let (limit_x, limit_z, limit_d) = talus_limits(field, talus_degrees);
        let tolerance = 1.05;
        for z in 0..d {
            for x in 0..w {
                let center = field.heights[z * w + x];
                let checks = [
                    (x as i32 - 1, z as i32, limit_x),
                    (x as i32 + 1, z as i32, limit_x),
                    (x as i32, z as i32 - 1, limit_z),
                    (x as i32, z as i32 + 1, limit_z),
                    (x as i32 - 1, z as i32 - 1, limit_d),
                    (x as i32 + 1, z as i32 + 1, limit_d),
                ];
                for (nx, nz, limit) in checks {
                    if nx < 0 || nz < 0 || nx >= w as i32 || nz >= d as i32 {
                        continue;
                    }
                    let drop = center - field.heights[nz as usize * w + nx as usize];
                    assert!(
                        drop <= limit * tolerance + 1e-4,
                        "drop {drop} exceeds talus limit {} at ({x},{z})",
                        limit * tolerance
                    );
                }
            }
        }
    }

    #[test]
    fn thermal_erosion_and_slump_respect_the_talus_angle() {
        let cone = steep_cone();
        let (limit_x, _, _) = talus_limits(&cone, 30.0);
        let raw_drop = cone.height(20, 20) - cone.height(21, 20);
        assert!(
            raw_drop > limit_x,
            "the steep cone must start above the talus angle"
        );
        for (name, result) in [
            ("thermal", thermal_erode(&cone, 30.0, 500, 0.5)),
            ("slump", slump(&cone, 30.0, 500, 0.5)),
        ] {
            let before: f32 = cone.heights.iter().sum();
            let after: f32 = result.heights.iter().sum();
            assert!(
                (before - after).abs() < 1e-2,
                "{name} must conserve mass: {before} vs {after}"
            );
            assert_respects_talus(&result, 30.0);
            assert!(
                result.range().1 < cone.range().1,
                "{name} must lower the cone peak"
            );
        }
    }

    #[test]
    fn mask_by_slope_is_low_on_flat_ground_and_high_on_a_cliff() {
        let flat = Heightfield::new(17, Vec2::splat(10.0), 1.0);
        let flat_mask = flat.slope_mask();
        assert!(
            flat_mask.iter().all(|value| *value < 1e-4),
            "flat ground must have a near zero slope mask"
        );

        let mut cliff = Heightfield::new(17, Vec2::splat(2.0), 1.0);
        for z in 0..17 {
            for x in 0..17 {
                if x >= 8 {
                    cliff.heights[z * 17 + x] = 1.0;
                }
            }
        }
        let cliff_mask = cliff.slope_mask();
        let edge = cliff_mask[8 * 17 + 8];
        assert!(edge > 0.5, "cliff slope mask must be high, got {edge}");
        assert!(cliff_mask[8 * 17] < 1e-4, "the lower flat must stay flat");
        assert!(
            cliff_mask.iter().all(|value| (0.0..=1.0).contains(value)),
            "slope mask must stay in 0..1"
        );

        let height = cliff.height_mask(0.25, 0.75);
        assert_eq!(height[0], 0.0);
        assert_eq!(height[8 * 17 + 8], 1.0);
        let curvature = cliff.curvature_mask(1.0);
        assert_eq!(curvature.len(), 17 * 17);
        assert!(curvature.iter().all(|value| (0.0..=1.0).contains(value)));
    }

    #[test]
    fn heightfield_to_mesh_has_correct_counts_normals_and_uvs() {
        let noise = noise_field(
            17,
            Vec2::splat(8.0),
            1.5,
            NoisePattern::Perlin,
            1.2,
            3,
            2.0,
            0.5,
            4,
            Vec2::ZERO,
        );
        let mesh = noise.to_geometry(0);
        assert_eq!(mesh.point_count(), 17 * 17);
        assert_eq!(mesh.tri_count(), 16 * 16 * 2);
        assert_eq!(mesh.normals.len(), mesh.point_count());
        for normal in &mesh.normals {
            assert!(
                (normal.length() - 1.0).abs() < 1e-4,
                "normal must be unit length, got {}",
                normal.length()
            );
        }
        let uv = mesh.attributes.vectors.get("uv").expect("uv attribute");
        assert_eq!(uv.len(), mesh.point_count());
        assert!((uv[0].x - 0.0).abs() < 1e-5 && (uv[0].y - 0.0).abs() < 1e-5);
        assert!((uv[uv.len() - 1].x - 1.0).abs() < 1e-5);
        assert!((uv[uv.len() - 1].y - 1.0).abs() < 1e-5);
        assert_eq!(mesh.attributes.floats["height"].len(), mesh.point_count());
        assert!(mesh.colors.iter().any(|color| *color != mesh.colors[0]));

        let lod = noise.to_geometry(2);
        assert_eq!(lod.point_count(), 5 * 5);
        assert_eq!(lod.tri_count(), 4 * 4 * 2);
        for normal in &lod.normals {
            assert!((normal.length() - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn scatter_respects_the_mask_min_spacing_and_seed() {
        let cone = steep_cone();
        let mask = cone.slope_mask();
        let points = scatter_points(&cone, &mask, 0.05, 0.30, 80, 0.25, 4, 1.0);
        assert!(points.point_count() > 10, "scatter must place points");
        assert!(points.point_count() <= 80);
        for (index, position) in points.positions.iter().enumerate() {
            let value = points
                .attributes
                .float("mask", index)
                .expect("mask attribute");
            assert!(
                (0.05..=0.30).contains(&value),
                "point mask {value} outside the selected range"
            );
            let u = position.x / cone.world_size.x + 0.5;
            let v = position.z / cone.world_size.y + 0.5;
            let expected = cone.sample(u, v) * cone.height_scale;
            assert!((position.y - expected).abs() < 1e-4);
            let _ = position;
        }
        for a in 0..points.point_count() {
            for b in a + 1..points.point_count() {
                let pa = points.positions[a];
                let pb = points.positions[b];
                let distance = ((pa.x - pb.x).powi(2) + (pa.z - pb.z).powi(2)).sqrt();
                assert!(
                    distance >= 0.25 - 1e-4,
                    "points {a} and {b} are {distance} apart, below min spacing"
                );
            }
        }
        let again = scatter_points(&cone, &mask, 0.05, 0.30, 80, 0.25, 4, 1.0);
        assert_eq!(
            points.positions, again.positions,
            "scatter must be deterministic"
        );
        let other = scatter_points(&cone, &mask, 0.05, 0.30, 80, 0.25, 5, 1.0);
        assert_ne!(
            points.positions, other.positions,
            "a new seed must move points"
        );

        let steep = scatter_points(&cone, &mask, 0.30, 1.0, 40, 0.15, 1, 1.0);
        assert!(
            !steep.positions.is_empty()
                && steep
                    .attributes
                    .floats
                    .get("mask")
                    .is_some_and(|column| column.iter().all(|value| *value >= 0.30)),
            "scatter must respect a high slope threshold"
        );
    }

    #[test]
    fn terrain_nodes_chain_from_noise_through_erosion_mesh_and_scatter() {
        let noise = evaluate_node(
            NodeKind::HeightfieldNoise,
            None,
            &[
                Value::Enum(0),
                Value::Int(33),
                Value::Float(10.0),
                Value::Float(1.0),
                Value::Float(1.1),
                Value::Int(4),
                Value::Float(2.0),
                Value::Float(0.5),
                Value::Int(3),
                Value::Vec3(Vec3::ZERO),
            ],
        );
        assert!(
            noise.heightfield.is_some(),
            "noise node emits a heightfield"
        );
        let shape = evaluate_node(
            NodeKind::HeightfieldPattern,
            Some(&noise),
            &[
                Value::Enum(2),
                Value::Int(33),
                Value::Float(10.0),
                Value::Float(1.5),
                Value::Vec3(Vec3::ZERO),
                Value::Float(4.5),
                Value::Float(1.0),
                Value::Float(0.0),
            ],
        );
        assert!(
            shape.heightfield.is_some(),
            "pattern node emits a heightfield"
        );
        let merged = nodes::evaluate(
            NodeKind::Merge,
            &[Some(&noise), Some(&shape)],
            &Values(vec![Value::Int(2)]),
        );
        assert!(merged.heightfield.is_some());
        let merged_field = merged.heightfield.clone().expect("merged heightfield");
        assert!(merged_field.range().1 >= noise.heightfield.as_ref().unwrap().range().1);
        let layers = merge_layers(&[&noise, &shape]).expect("merge layers");
        assert!(layers.heightfield.is_some());

        let eroded = evaluate_node(
            NodeKind::HeightfieldHydraulicErosion,
            Some(&noise),
            &[
                Value::Int(1500),
                Value::Int(24),
                Value::Float(0.08),
                Value::Float(4.0),
                Value::Float(0.3),
                Value::Float(0.3),
                Value::Float(0.01),
                Value::Float(4.0),
                Value::Float(3.0),
                Value::Int(2),
            ],
        );
        let eroded_field = eroded.heightfield.clone().expect("eroded heightfield");
        assert!(eroded_field.range().1 - eroded_field.range().0 > 0.0);

        let mesh = evaluate_node(NodeKind::HeightfieldToMesh, Some(&eroded), &[Value::Int(1)]);
        assert_eq!(mesh.point_count(), 17 * 17);
        assert_eq!(mesh.tri_count(), 16 * 16 * 2);

        let mask = evaluate_node(
            NodeKind::HeightfieldMaskSlope,
            Some(&eroded),
            &[Value::Text("mask".to_string()), Value::Bool(false)],
        );
        assert_eq!(mask.attributes.floats["mask"].len(), mask.point_count());
        let scattered = evaluate_node(
            NodeKind::ScatterOnHeightfield,
            Some(&mask),
            &[
                Value::Enum(3),
                Value::Float(0.0),
                Value::Float(0.4),
                Value::Int(40),
                Value::Float(0.3),
                Value::Int(1),
                Value::Float(1.0),
                Value::Text("mask".to_string()),
            ],
        );
        assert!(scattered.point_count() > 0);
        assert!(scattered.tri_count() == 0);
        let tree = crate::geometry::box_mesh(Vec3::new(0.2, 0.4, 0.2), 1);
        let instanced = nodes::copy_to_points(Some(&tree), Some(&scattered), true, true, 1.0);
        assert_eq!(
            instanced.tri_count(),
            tree.tri_count() * scattered.point_count(),
            "scatter must feed Copy to Points"
        );

        let blurred = evaluate_node(
            NodeKind::HeightfieldBlur,
            Some(&noise),
            &[Value::Int(2), Value::Int(1), Value::Float(0.8)],
        );
        assert!(blurred.heightfield.is_some());
        let adjusted = evaluate_node(
            NodeKind::HeightfieldAdjust,
            Some(&noise),
            &[
                Value::Float(0.0),
                Value::Float(1.0),
                Value::Float(0.0),
                Value::Float(1.0),
                Value::Float(0.8),
                Value::Float(0.1),
                Value::Float(0.0),
                Value::Float(1.0),
                Value::Bool(false),
            ],
        );
        assert!(adjusted.heightfield.is_some());
        let height_mask = evaluate_node(
            NodeKind::HeightfieldMaskHeight,
            Some(&noise),
            &[
                Value::Float(0.2),
                Value::Float(0.8),
                Value::Bool(false),
                Value::Text("mask".to_string()),
            ],
        );
        assert_eq!(
            height_mask.attributes.floats["mask"].len(),
            height_mask.point_count()
        );
        let curvature_mask = evaluate_node(
            NodeKind::HeightfieldMaskCurvature,
            Some(&noise),
            &[
                Value::Float(1.0),
                Value::Bool(false),
                Value::Text("mask".to_string()),
            ],
        );
        assert_eq!(
            curvature_mask.attributes.floats["mask"].len(),
            curvature_mask.point_count()
        );

        let thermal = evaluate_node(
            NodeKind::HeightfieldThermalErosion,
            Some(&noise),
            &[Value::Float(30.0), Value::Int(24), Value::Float(0.5)],
        );
        let slumped = evaluate_node(
            NodeKind::HeightfieldSlump,
            Some(&noise),
            &[Value::Float(30.0), Value::Int(24), Value::Float(0.5)],
        );
        assert!(thermal.heightfield.is_some());
        assert!(slumped.heightfield.is_some());
        assert!(thermal.heightfield != noise.heightfield);
        assert!(slumped.heightfield != noise.heightfield);
    }

    #[test]
    fn a_scene_file_parses_and_evaluates_the_terrain_nodes() {
        let text = r#"{
            "app": "stream",
            "version": 2,
            "nodes": [
                {"title": "terrain", "kind": "HeightfieldNoise", "params": [
                    {"Enum": 0}, {"Int": 17}, {"Float": 8.0}, {"Float": 1.0},
                    {"Float": 1.0}, {"Int": 3}, {"Float": 2.0}, {"Float": 0.5},
                    {"Int": 4}, {"Vec3": [0.0, 0.0, 0.0]}
                ], "pos": [0.0, 0.0]},
                {"title": "hydraulic", "kind": "HeightfieldHydraulicErosion", "params": [
                    {"Int": 500}, {"Int": 16}, {"Float": 0.08}, {"Float": 4.0},
                    {"Float": 0.3}, {"Float": 0.3}, {"Float": 0.01}, {"Float": 4.0},
                    {"Float": 3.0}, {"Int": 1}
                ], "pos": [220.0, 0.0]},
                {"title": "mesh", "kind": "HeightfieldToMesh", "params": [
                    {"Int": 0}
                ], "pos": [440.0, 0.0]}
            ],
            "edges": [
                {"from": 0, "to": 1, "slot": 0},
                {"from": 1, "to": 2, "slot": 0}
            ],
            "display": 2
        }"#;
        let (mut graph, _) = Graph::from_scene_json(text).expect("scene parses");
        let geometry = graph.evaluate().expect("scene evaluates");
        assert_eq!(geometry.point_count(), 17 * 17);
        assert_eq!(geometry.tri_count(), 16 * 16 * 2);
        assert!(geometry.heightfield.is_some());
        let kind = NodeKind::HeightfieldNoise;
        assert_eq!(nodes::def(kind).label, "Heightfield Noise");
        assert!(nodes::def(kind).params.len() >= 10);
    }
}
