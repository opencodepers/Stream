//! Sparse pyro solver: smoke and fire on a sparse block grid.
//!
//! The solver keeps density, temperature, fuel and velocity in 8 x 8 x 8 cell
//! blocks that are allocated only where smoke exists, so a small plume in a
//! large domain costs a few blocks instead of the whole grid. Each substep
//! injects the source, advects the fields (semi-Lagrangian), adds buoyancy,
//! wind and curl-noise turbulence, burns fuel above the ignition temperature,
//! cools and dissipates the fields, and removes divergence with a Jacobi
//! pressure projection.
//!
//! The source comes from a signed distance field of the input geometry, from
//! the first scalar field of an input volume, or from a default sphere when
//! there is no input. The output geometry carries three dense [`VolumeData`]
//! fields (density, temperature, fuel) plus detail attributes. The
//! `Volume Visualize` node turns that into a render contract read by the
//! volume renderer.

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;

use crate::geometry::Geometry;
use crate::geometry_types::VolumeData;
use crate::nodes::Values;

// ---- parameters -----------------------------------------------------------------

/// Parameter indices of the Pyro SOP node.
pub const Y_FRAME: usize = 0;
pub const Y_VOXEL: usize = 1;
pub const Y_CONTAINER: usize = 2;
pub const Y_BUOYANCY: usize = 3;
pub const Y_DISSIPATION: usize = 4;
pub const Y_COOLING: usize = 5;
pub const Y_TURBULENCE: usize = 6;
pub const Y_TURB_FREQ: usize = 7;
pub const Y_FUEL: usize = 8;
pub const Y_BURN_TEMP: usize = 9;
pub const Y_BURN_RATE: usize = 10;
pub const Y_DIVERGENCE: usize = 11;
pub const Y_WIND: usize = 12;
pub const Y_SOURCE_RADIUS: usize = 13;
pub const Y_START: usize = 14;
pub const Y_END: usize = 15;
pub const Y_FPS: usize = 16;
pub const Y_SUBSTEPS: usize = 17;
pub const Y_SEED: usize = 18;

/// Parameter indices of the Volume Visualize SOP node.
pub const V_FIELD: usize = 0;
pub const V_OPACITY: usize = 1;
pub const V_DENSITY_SCALE: usize = 2;
pub const V_TEMPERATURE_SCALE: usize = 3;
pub const V_FIRE_INTENSITY: usize = 4;
pub const V_DISPLAY: usize = 5;

/// Volume Visualize field menu, in enum order.
pub const FIELD_NAMES: [&str; 5] = ["Fire", "Smoke", "Density", "Temperature", "Fuel"];
/// Volume Visualize display menu, in enum order.
pub const DISPLAY_NAMES: [&str; 3] = ["Volume", "Box", "Slice"];

/// Solver parameters read from the Pyro node.
#[derive(Clone, Debug, PartialEq)]
pub struct PyroConfig {
    /// Target frame; the solver runs from `start_frame` to this frame.
    pub frame: i32,
    pub voxel: f32,
    pub container: Vec3,
    pub buoyancy: f32,
    pub dissipation: f32,
    pub cooling: f32,
    pub turbulence: f32,
    pub turbulence_freq: f32,
    pub fuel: f32,
    pub burn_temp: f32,
    pub burn_rate: f32,
    pub divergence_iters: usize,
    pub wind: Vec3,
    pub source_radius: f32,
    pub start_frame: i32,
    pub end_frame: i32,
    pub fps: f32,
    pub substeps: u32,
    pub seed: u32,
}

impl PyroConfig {
    pub fn from_values(p: &Values) -> Self {
        let container = p.v(Y_CONTAINER);
        let container = Vec3::new(
            container.x.abs().clamp(0.4, 6.0),
            container.y.abs().clamp(0.4, 6.0),
            container.z.abs().clamp(0.4, 6.0),
        );
        let start_frame = p.iv(Y_START).max(1);
        let end_frame = p.iv(Y_END).max(start_frame);
        Self {
            frame: p.iv(Y_FRAME).clamp(start_frame, end_frame),
            voxel: p.f(Y_VOXEL).clamp(0.05, 0.6),
            container,
            buoyancy: p.f(Y_BUOYANCY).clamp(0.0, 30.0),
            dissipation: p.f(Y_DISSIPATION).clamp(0.0, 5.0),
            cooling: p.f(Y_COOLING).clamp(0.0, 20.0),
            turbulence: p.f(Y_TURBULENCE).clamp(0.0, 10.0),
            turbulence_freq: p.f(Y_TURB_FREQ).clamp(0.1, 10.0),
            fuel: p.f(Y_FUEL).clamp(0.0, 10.0),
            burn_temp: p.f(Y_BURN_TEMP).clamp(0.1, 10.0),
            burn_rate: p.f(Y_BURN_RATE).clamp(0.0, 20.0),
            divergence_iters: p.iv(Y_DIVERGENCE).clamp(1, 64) as usize,
            wind: p.v(Y_WIND),
            source_radius: p.f(Y_SOURCE_RADIUS).clamp(0.05, 2.0),
            start_frame,
            end_frame,
            fps: p.f(Y_FPS).clamp(1.0, 240.0),
            substeps: p.iv(Y_SUBSTEPS).clamp(1, 4) as u32,
            seed: p.iv(Y_SEED).max(0) as u32,
        }
    }

    /// Cell counts along X, Y and Z: `container / voxel`, clamped to 8..48.
    pub fn dims(&self) -> [usize; 3] {
        let h = self.voxel.max(0.05);
        [
            ((self.container.x / h).round() as i32).clamp(8, 48) as usize,
            ((self.container.y / h).round() as i32).clamp(8, 48) as usize,
            ((self.container.z / h).round() as i32).clamp(8, 48) as usize,
        ]
    }
}

/// The simulation domain: cell-centred grid of `dims` cells of size `h`,
/// centred on X and Z and resting on the floor y = 0.
#[derive(Clone, Copy, Debug)]
struct Domain {
    origin: Vec3,
    h: f32,
    dims: [usize; 3],
}

impl Domain {
    fn new(config: &PyroConfig) -> Self {
        let dims = config.dims();
        let h = config.voxel.max(0.05);
        let origin = Vec3::new(
            -(dims[0] as f32) * h * 0.5,
            0.0,
            -(dims[2] as f32) * h * 0.5,
        );
        Self { origin, h, dims }
    }

    fn size(&self) -> Vec3 {
        Vec3::new(
            self.dims[0] as f32 * self.h,
            self.dims[1] as f32 * self.h,
            self.dims[2] as f32 * self.h,
        )
    }

    fn max(&self) -> Vec3 {
        self.origin + self.size()
    }

    /// World position of the centre of cell `(i, j, k)`.
    fn centre(&self, i: usize, j: usize, k: usize) -> Vec3 {
        self.origin + Vec3::new(i as f32 + 0.5, j as f32 + 0.5, k as f32 + 0.5) * self.h
    }

    /// Cells whose centres fall inside the world box `min..max`, as
    /// `(start, end_exclusive)` spans per axis. `None` when the box misses the
    /// domain.
    fn cell_span(&self, min: Vec3, max: Vec3) -> Option<[(usize, usize); 3]> {
        let span = |lo_world: f32, hi_world: f32, origin: f32, cells: usize| {
            let lo = ((lo_world - origin) / self.h - 0.5).ceil() as i32;
            let hi = ((hi_world - origin) / self.h - 0.5).floor() as i32;
            let last = cells as i32 - 1;
            if last < 0 {
                return None;
            }
            let lo = lo.clamp(0, last);
            let hi = hi.clamp(-1, last);
            if hi < lo {
                None
            } else {
                Some((lo as usize, hi as usize + 1))
            }
        };
        Some([
            span(min.x, max.x, self.origin.x, self.dims[0])?,
            span(min.y, max.y, self.origin.y, self.dims[1])?,
            span(min.z, max.z, self.origin.z, self.dims[2])?,
        ])
    }
}

// ---- sparse blocks --------------------------------------------------------------

const BLOCK: usize = 8;
const BLOCK_CELLS: usize = BLOCK * BLOCK * BLOCK;

const DENSITY_EPS: f32 = 1e-4;
const TEMP_EPS: f32 = 1e-4;
const FUEL_EPS: f32 = 1e-4;
const VEL_EPS: f32 = 1e-4;
const ACTIVE_EPS: f32 = 1e-5;

const MAX_DENSITY: f32 = 8.0;
const MAX_TEMPERATURE: f32 = 20.0;
const MAX_FUEL: f32 = 8.0;
/// Empty cells around the smoke that carry its velocity into the pressure solve.
const VELOCITY_HALO: i32 = 2;
/// Heat added per unit of burned fuel.
const HEAT_RELEASE: f32 = 3.0;
/// Smoke density added per unit of burned fuel.
const SMOKE_YIELD: f32 = 1.8;
/// Small smoke density injected with the fuel so a young plume is visible.
const SOURCE_SMOKE: f32 = 0.10;

#[derive(Clone, Copy, Debug)]
enum Field {
    Density,
    Temperature,
    Fuel,
}

fn local_index(lx: usize, ly: usize, lz: usize) -> usize {
    (lz * BLOCK + ly) * BLOCK + lx
}

/// One 8 x 8 x 8 block of cells.
#[derive(Clone)]
struct Block {
    density: Vec<f32>,
    temperature: Vec<f32>,
    fuel: Vec<f32>,
    velocity: Vec<Vec3>,
}

impl Block {
    fn new() -> Self {
        Self {
            density: vec![0.0; BLOCK_CELLS],
            temperature: vec![0.0; BLOCK_CELLS],
            fuel: vec![0.0; BLOCK_CELLS],
            velocity: vec![Vec3::ZERO; BLOCK_CELLS],
        }
    }

    fn scalar(&self, field: Field, c: usize) -> f32 {
        match field {
            Field::Density => self.density[c],
            Field::Temperature => self.temperature[c],
            Field::Fuel => self.fuel[c],
        }
    }

    fn mass(&self, c: usize) -> f32 {
        self.density[c] + self.temperature[c] + self.fuel[c]
    }
}

/// Sparse cell grid: blocks live in a `BTreeMap` so every walk is in a fixed
/// order and the solver is deterministic.
#[derive(Clone)]
struct SparseGrid {
    dims: [usize; 3],
    blocks: BTreeMap<(i32, i32, i32), Box<Block>>,
}

impl SparseGrid {
    fn new(dims: [usize; 3]) -> Self {
        Self {
            dims,
            blocks: BTreeMap::new(),
        }
    }

    fn block_bounds(&self) -> [i32; 3] {
        [
            self.dims[0].div_ceil(BLOCK) as i32,
            self.dims[1].div_ceil(BLOCK) as i32,
            self.dims[2].div_ceil(BLOCK) as i32,
        ]
    }

    fn in_bounds(&self, i: i32, j: i32, k: i32) -> bool {
        i >= 0
            && j >= 0
            && k >= 0
            && (i as usize) < self.dims[0]
            && (j as usize) < self.dims[1]
            && (k as usize) < self.dims[2]
    }

    /// Scalar value of one cell; 0 outside the domain or outside live blocks.
    fn scalar_at(&self, field: Field, i: i32, j: i32, k: i32) -> f32 {
        if !self.in_bounds(i, j, k) {
            return 0.0;
        }
        let key = (
            (i as usize / BLOCK) as i32,
            (j as usize / BLOCK) as i32,
            (k as usize / BLOCK) as i32,
        );
        let Some(block) = self.blocks.get(&key) else {
            return 0.0;
        };
        block.scalar(
            field,
            local_index(i as usize % BLOCK, j as usize % BLOCK, k as usize % BLOCK),
        )
    }

    /// Combined density, temperature and fuel of one cell; 0 when the cell is
    /// outside the domain or outside live blocks.
    fn mass_at(&self, i: usize, j: usize, k: usize) -> f32 {
        if i >= self.dims[0] || j >= self.dims[1] || k >= self.dims[2] {
            return 0.0;
        }
        let key = ((i / BLOCK) as i32, (j / BLOCK) as i32, (k / BLOCK) as i32);
        let Some(block) = self.blocks.get(&key) else {
            return 0.0;
        };
        block.mass(local_index(i % BLOCK, j % BLOCK, k % BLOCK))
    }

    fn velocity_at(&self, i: i32, j: i32, k: i32) -> Vec3 {
        if !self.in_bounds(i, j, k) {
            return Vec3::ZERO;
        }
        let key = (
            (i as usize / BLOCK) as i32,
            (j as usize / BLOCK) as i32,
            (k as usize / BLOCK) as i32,
        );
        let Some(block) = self.blocks.get(&key) else {
            return Vec3::ZERO;
        };
        block.velocity[local_index(i as usize % BLOCK, j as usize % BLOCK, k as usize % BLOCK)]
    }

    /// Trilinear sample of a cell-centred scalar at a world position. Reads
    /// zero outside the domain.
    fn sample_scalar(&self, field: Field, p: Vec3, domain: &Domain) -> f32 {
        let gx = (p.x - domain.origin.x) / domain.h - 0.5;
        let gy = (p.y - domain.origin.y) / domain.h - 0.5;
        let gz = (p.z - domain.origin.z) / domain.h - 0.5;
        let x0 = gx.floor() as i32;
        let y0 = gy.floor() as i32;
        let z0 = gz.floor() as i32;
        let fx = gx - x0 as f32;
        let fy = gy - y0 as f32;
        let fz = gz - z0 as f32;
        let get = |i: i32, j: i32, k: i32| self.scalar_at(field, i, j, k);
        let c00 = get(x0, y0, z0) * (1.0 - fx) + get(x0 + 1, y0, z0) * fx;
        let c10 = get(x0, y0 + 1, z0) * (1.0 - fx) + get(x0 + 1, y0 + 1, z0) * fx;
        let c01 = get(x0, y0, z0 + 1) * (1.0 - fx) + get(x0 + 1, y0, z0 + 1) * fx;
        let c11 = get(x0, y0 + 1, z0 + 1) * (1.0 - fx) + get(x0 + 1, y0 + 1, z0 + 1) * fx;
        let c0 = c00 * (1.0 - fy) + c10 * fy;
        let c1 = c01 * (1.0 - fy) + c11 * fy;
        c0 * (1.0 - fz) + c1 * fz
    }

    /// Trilinear sample of the cell-centred velocity at a world position.
    fn sample_velocity(&self, p: Vec3, domain: &Domain) -> Vec3 {
        let gx = (p.x - domain.origin.x) / domain.h - 0.5;
        let gy = (p.y - domain.origin.y) / domain.h - 0.5;
        let gz = (p.z - domain.origin.z) / domain.h - 0.5;
        let x0 = gx.floor() as i32;
        let y0 = gy.floor() as i32;
        let z0 = gz.floor() as i32;
        let fx = gx - x0 as f32;
        let fy = gy - y0 as f32;
        let fz = gz - z0 as f32;
        let get = |i: i32, j: i32, k: i32| self.velocity_at(i, j, k);
        let c00 = get(x0, y0, z0) * (1.0 - fx) + get(x0 + 1, y0, z0) * fx;
        let c10 = get(x0, y0 + 1, z0) * (1.0 - fx) + get(x0 + 1, y0 + 1, z0) * fx;
        let c01 = get(x0, y0, z0 + 1) * (1.0 - fx) + get(x0 + 1, y0, z0 + 1) * fx;
        let c11 = get(x0, y0 + 1, z0 + 1) * (1.0 - fx) + get(x0 + 1, y0 + 1, z0 + 1) * fx;
        let c0 = c00 * (1.0 - fy) + c10 * fy;
        let c1 = c01 * (1.0 - fy) + c11 * fy;
        c0 * (1.0 - fz) + c1 * fz
    }

    /// Write one cell, allocating its block on demand. A block that ends up
    /// with no mass is removed again by [`Self::prune`].
    fn write_cell(&mut self, i: usize, j: usize, k: usize, d: f32, t: f32, f: f32, v: Vec3) {
        if i >= self.dims[0] || j >= self.dims[1] || k >= self.dims[2] {
            return;
        }
        let key = ((i / BLOCK) as i32, (j / BLOCK) as i32, (k / BLOCK) as i32);
        let block = self
            .blocks
            .entry(key)
            .or_insert_with(|| Box::new(Block::new()));
        let c = local_index(i % BLOCK, j % BLOCK, k % BLOCK);
        block.density[c] = d;
        block.temperature[c] = t;
        block.fuel[c] = f;
        block.velocity[c] = v;
    }

    /// Write a velocity into a cell, allocating a velocity-only block when the
    /// cell has no block yet and the velocity is not negligible.
    fn write_velocity(&mut self, i: usize, j: usize, k: usize, v: Vec3) {
        if i >= self.dims[0] || j >= self.dims[1] || k >= self.dims[2] {
            return;
        }
        let key = ((i / BLOCK) as i32, (j / BLOCK) as i32, (k / BLOCK) as i32);
        let c = local_index(i % BLOCK, j % BLOCK, k % BLOCK);
        match self.blocks.get_mut(&key) {
            Some(block) => block.velocity[c] = v,
            None => {
                if v.length_squared() > VEL_EPS * VEL_EPS {
                    let mut block = Box::new(Block::new());
                    block.velocity[c] = v;
                    self.blocks.insert(key, block);
                }
            }
        }
    }

    /// Drop every block that holds no smoke, heat, fuel or motion.
    fn prune(&mut self) {
        let dims = self.dims;
        self.blocks.retain(|key, block| {
            for lz in 0..BLOCK {
                let k = key.2 as usize * BLOCK + lz;
                if k >= dims[2] {
                    continue;
                }
                for ly in 0..BLOCK {
                    let j = key.1 as usize * BLOCK + ly;
                    if j >= dims[1] {
                        continue;
                    }
                    for lx in 0..BLOCK {
                        let i = key.0 as usize * BLOCK + lx;
                        if i >= dims[0] {
                            continue;
                        }
                        let c = local_index(lx, ly, lz);
                        if block.mass(c) > ACTIVE_EPS
                            || block.velocity[c].length_squared() > VEL_EPS * VEL_EPS
                        {
                            return true;
                        }
                    }
                }
            }
            false
        });
    }
}

// ---- source ---------------------------------------------------------------------

/// Strength per cell (0..1) of the emitter, grouped in blocks with the same
/// local indexing as the solver grid.
type SourceMap = BTreeMap<(i32, i32, i32), Vec<f32>>;

fn put_source(map: &mut SourceMap, i: usize, j: usize, k: usize, value: f32) {
    let key = ((i / BLOCK) as i32, (j / BLOCK) as i32, (k / BLOCK) as i32);
    let entry = map.entry(key).or_insert_with(|| vec![0.0f32; BLOCK_CELLS]);
    entry[local_index(i % BLOCK, j % BLOCK, k % BLOCK)] = value;
}

/// Signed distance to one triangle.
fn signed_distance_to_triangle(p: Vec3, tri: &[Vec3; 3]) -> f32 {
    let closest = closest_point_on_triangle(p, tri[0], tri[1], tri[2]);
    (p - closest).length()
}

/// Closest point on the triangle `a`, `b`, `c` (Ericson, Real-Time Collision
/// Detection).
fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let sum = va + vb + vc;
    if sum.abs() < 1e-12 {
        return a;
    }
    let denom = 1.0 / sum;
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

/// Möller-Trumbore ray/triangle test. Hits on shared edges are skipped so a
/// closed mesh gives an exact inside/outside parity.
fn ray_hits_triangle(origin: Vec3, direction: Vec3, tri: &[Vec3; 3]) -> bool {
    let (a, b, c) = (tri[0], tri[1], tri[2]);
    let e1 = b - a;
    let e2 = c - a;
    let h = direction.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-9 {
        return false;
    }
    let inv = 1.0 / det;
    let s = origin - a;
    let u = inv * s.dot(h);
    if !(1e-6..=1.0 - 1e-6).contains(&u) {
        return false;
    }
    let q = s.cross(e1);
    let v = inv * direction.dot(q);
    if v < 1e-6 || u + v > 1.0 - 1e-6 {
        return false;
    }
    let t = inv * e2.dot(q);
    t > 1e-6
}

/// True when `point` is inside the closed triangle mesh (odd ray crossings).
fn point_inside_mesh(point: Vec3, triangles: &[[Vec3; 3]]) -> bool {
    // An off-axis direction avoids grazing axis-aligned box edges.
    let direction = Vec3::new(0.933, 0.311, 0.182).normalize();
    let mut crossings = 0u32;
    for tri in triangles {
        if ray_hits_triangle(point, direction, tri) {
            crossings += 1;
        }
    }
    crossings % 2 == 1
}

fn triangle_list(geometry: &Geometry) -> Vec<[Vec3; 3]> {
    let mut triangles = Vec::new();
    for tri in geometry.indices.chunks_exact(3) {
        let (Some(&a), Some(&b), Some(&c)) = (
            geometry.positions.get(tri[0] as usize),
            geometry.positions.get(tri[1] as usize),
            geometry.positions.get(tri[2] as usize),
        ) else {
            continue;
        };
        if (b - a).cross(c - a).length_squared() < 1e-14 {
            continue;
        }
        triangles.push([a, b, c]);
    }
    triangles
}

/// Signed distance of the mesh on a dense grid of `counts` cells of size
/// `voxel` starting at `origin`: negative inside, positive outside. Cell
/// `(x, y, z)` stores the value at its centre.
pub fn source_sdf(geometry: &Geometry, origin: Vec3, voxel: f32, counts: [usize; 3]) -> Vec<f32> {
    let triangles = triangle_list(geometry);
    let voxel = voxel.max(1e-6);
    let mut out = vec![0.0f32; counts[0] * counts[1] * counts[2]];
    if triangles.is_empty() {
        return out;
    }
    for z in 0..counts[2] {
        for y in 0..counts[1] {
            for x in 0..counts[0] {
                let centre =
                    origin + Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5) * voxel;
                let mut closest = f32::INFINITY;
                for tri in &triangles {
                    closest = closest.min(signed_distance_to_triangle(centre, tri));
                }
                let inside = point_inside_mesh(centre, &triangles);
                out[(z * counts[1] + y) * counts[0] + x] = if inside { -closest } else { closest };
            }
        }
    }
    out
}

/// Build the emitter strength map of the source, plus a short label for the
/// detail attribute.
fn build_source(
    config: &PyroConfig,
    domain: &Domain,
    input: Option<&Geometry>,
) -> (SourceMap, &'static str) {
    let mut map = SourceMap::new();
    if let Some(geometry) = input {
        if !geometry.volumes.is_empty() {
            let volume = geometry
                .volumes
                .iter()
                .find(|volume| volume.name == "source" || volume.name == "density")
                .unwrap_or(&geometry.volumes[0]);
            let peak = volume
                .values
                .iter()
                .copied()
                .fold(0.0f32, f32::max)
                .max(1e-6);
            let min = volume.world_min();
            let max = volume.world_max();
            if let Some(spans) = domain.cell_span(min, max) {
                for k in spans[2].0..spans[2].1 {
                    for j in spans[1].0..spans[1].1 {
                        for i in spans[0].0..spans[0].1 {
                            let value =
                                (volume.sample(domain.centre(i, j, k)) / peak).clamp(0.0, 1.0);
                            if value > 0.002 {
                                put_source(&mut map, i, j, k, value);
                            }
                        }
                    }
                }
            }
            return (map, "Volume");
        }
        let triangles = triangle_list(geometry);
        if !triangles.is_empty() {
            let bounds = geometry.bounds();
            let radius = config.source_radius;
            let min = bounds.min - Vec3::splat(radius);
            let max = bounds.max + Vec3::splat(radius);
            if let Some(spans) = domain.cell_span(min, max) {
                for k in spans[2].0..spans[2].1 {
                    for j in spans[1].0..spans[1].1 {
                        for i in spans[0].0..spans[0].1 {
                            let centre = domain.centre(i, j, k);
                            let mut closest = f32::INFINITY;
                            for tri in &triangles {
                                closest = closest.min(signed_distance_to_triangle(centre, tri));
                            }
                            let inside = point_inside_mesh(centre, &triangles);
                            let strength = if inside {
                                1.0
                            } else {
                                (1.0 - closest / radius.max(1e-4)).clamp(0.0, 1.0)
                            };
                            if strength > 0.002 {
                                put_source(&mut map, i, j, k, strength);
                            }
                        }
                    }
                }
            }
            return (map, "Geometry SDF");
        }
    }
    // Default emitter: a soft sphere above the floor.
    let size = domain.size();
    let radius = config
        .source_radius
        .min(size.x * 0.45)
        .min(size.z * 0.45)
        .min(size.y * 0.45)
        .max(domain.h * 0.6);
    let center = Vec3::new(0.0, (0.55f32.min(size.y * 0.45)).max(domain.h * 0.5), 0.0);
    let min = center - Vec3::splat(radius);
    let max = center + Vec3::splat(radius);
    if let Some(spans) = domain.cell_span(min, max) {
        for k in spans[2].0..spans[2].1 {
            for j in spans[1].0..spans[1].1 {
                for i in spans[0].0..spans[0].1 {
                    let centre = domain.centre(i, j, k);
                    let distance = centre.distance(center);
                    let strength = ((1.0 - distance / radius) * 2.5).clamp(0.0, 1.0);
                    if strength > 0.002 {
                        put_source(&mut map, i, j, k, strength);
                    }
                }
            }
        }
    }
    (map, "Sphere")
}

// ---- solver ---------------------------------------------------------------------

/// Summary of one solved frame, used by tests and the detail attributes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PyroStats {
    /// Sum of the cell density values.
    pub total_density: f32,
    /// Highest cell temperature.
    pub max_temperature: f32,
    /// Sum of the cell fuel values.
    pub total_fuel: f32,
    /// Cells with fuel above 0.01 that are at or above the ignition point.
    pub burning_cells: usize,
    /// Allocated sparse blocks.
    pub active_blocks: usize,
    /// Cells inside live blocks that hold density, temperature or fuel.
    pub active_cells: usize,
    /// Cells a dense grid of the same domain would have.
    pub dense_cells: usize,
    /// Height of the density centre of mass.
    pub peak_y: f32,
}

/// Solved pyro state at one frame.
#[derive(Clone)]
pub struct PyroState {
    pub frame: i32,
    domain: Domain,
    grid: SparseGrid,
    source_strength: SourceMap,
    source_kind: &'static str,
    config: PyroConfig,
}

impl PyroState {
    /// Density sampled trilinearly at a world position.
    pub fn density_at(&self, position: Vec3) -> f32 {
        self.grid
            .sample_scalar(Field::Density, position, &self.domain)
    }

    /// Temperature sampled trilinearly at a world position.
    pub fn temperature_at(&self, position: Vec3) -> f32 {
        self.grid
            .sample_scalar(Field::Temperature, position, &self.domain)
    }

    /// Fuel sampled trilinearly at a world position.
    pub fn fuel_at(&self, position: Vec3) -> f32 {
        self.grid.sample_scalar(Field::Fuel, position, &self.domain)
    }

    /// Which kind of source emitted the smoke: `Sphere`, `Geometry SDF` or
    /// `Volume`.
    pub fn source_kind(&self) -> &'static str {
        self.source_kind
    }

    /// The simulation domain: world min corner, voxel size and cell counts.
    pub fn domain(&self) -> (Vec3, f32, [usize; 3]) {
        (self.domain.origin, self.domain.h, self.domain.dims)
    }

    /// Aggregate numbers for the frame.
    pub fn stats(&self) -> PyroStats {
        let mut stats = PyroStats {
            dense_cells: self.domain.dims[0] * self.domain.dims[1] * self.domain.dims[2],
            ..PyroStats::default()
        };
        let dims = self.domain.dims;
        let mut weighted_y = 0.0f32;
        for (key, block) in &self.grid.blocks {
            let mut block_mass = false;
            for lz in 0..BLOCK {
                let k = key.2 as usize * BLOCK + lz;
                if k >= dims[2] {
                    continue;
                }
                for ly in 0..BLOCK {
                    let j = key.1 as usize * BLOCK + ly;
                    if j >= dims[1] {
                        continue;
                    }
                    for lx in 0..BLOCK {
                        let i = key.0 as usize * BLOCK + lx;
                        if i >= dims[0] {
                            continue;
                        }
                        let c = local_index(lx, ly, lz);
                        let density = block.density[c];
                        let temperature = block.temperature[c];
                        let fuel = block.fuel[c];
                        stats.total_density += density;
                        stats.total_fuel += fuel;
                        stats.max_temperature = stats.max_temperature.max(temperature);
                        if density.max(temperature).max(fuel) > ACTIVE_EPS {
                            stats.active_cells += 1;
                            block_mass = true;
                        }
                        if density > ACTIVE_EPS {
                            weighted_y += density * self.domain.centre(i, j, k).y;
                        }
                        if self.config.burn_rate > 0.0
                            && fuel > 0.01
                            && temperature >= self.config.burn_temp
                        {
                            stats.burning_cells += 1;
                        }
                    }
                }
            }
            if block_mass {
                stats.active_blocks += 1;
            }
        }
        if stats.total_density > 1e-6 {
            stats.peak_y = weighted_y / stats.total_density;
        }
        stats
    }
}

/// Inject fuel, heat and a little smoke into the source cells.
fn inject_source(
    grid: &mut SparseGrid,
    source: &SourceMap,
    config: &PyroConfig,
    domain: &Domain,
    dt: f32,
) {
    if config.fuel <= 0.0 {
        return;
    }
    let flame = config.burn_temp * 1.5;
    let heat_rate = 1.0 - (-5.0 * dt).exp();
    for (&key, strengths) in source {
        for lz in 0..BLOCK {
            let k = key.2 as usize * BLOCK + lz;
            if k >= domain.dims[2] {
                continue;
            }
            for ly in 0..BLOCK {
                let j = key.1 as usize * BLOCK + ly;
                if j >= domain.dims[1] {
                    continue;
                }
                for lx in 0..BLOCK {
                    let i = key.0 as usize * BLOCK + lx;
                    if i >= domain.dims[0] {
                        continue;
                    }
                    let c = local_index(lx, ly, lz);
                    let strength = strengths[c];
                    if strength <= 0.002 {
                        continue;
                    }
                    let current = grid
                        .blocks
                        .get(&key)
                        .map(|block| {
                            (
                                block.density[c],
                                block.temperature[c],
                                block.fuel[c],
                                block.velocity[c],
                            )
                        })
                        .unwrap_or((0.0, 0.0, 0.0, Vec3::ZERO));
                    let (mut density, mut temperature, mut fuel, velocity) = current;
                    fuel = (fuel + config.fuel * strength * dt).min(MAX_FUEL);
                    density =
                        (density + SOURCE_SMOKE * config.fuel * strength * dt).min(MAX_DENSITY);
                    let target = flame * strength.min(1.0);
                    if target > temperature {
                        temperature += (target - temperature) * heat_rate;
                    }
                    temperature = temperature.min(MAX_TEMPERATURE);
                    grid.write_cell(i, j, k, density, temperature, fuel, velocity);
                }
            }
        }
    }
}

/// Semi-Lagrangian advection of every field. Target cells are the cells of
/// every block touching a live block, so smoke can cross block borders.
fn advect(grid: &SparseGrid, domain: &Domain, dt: f32) -> SparseGrid {
    let mut out = SparseGrid::new(grid.dims);
    let [bx_count, by_count, bz_count] = grid.block_bounds();
    let mut candidates: BTreeSet<(i32, i32, i32)> = BTreeSet::new();
    for &(bx, by, bz) in grid.blocks.keys() {
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let nx = bx + dx;
                    let ny = by + dy;
                    let nz = bz + dz;
                    if nx >= 0
                        && ny >= 0
                        && nz >= 0
                        && nx < bx_count
                        && ny < by_count
                        && nz < bz_count
                    {
                        candidates.insert((nx, ny, nz));
                    }
                }
            }
        }
    }
    let min = domain.origin;
    let max = domain.max();
    for key in candidates {
        for lz in 0..BLOCK {
            let k = key.2 as usize * BLOCK + lz;
            if k >= domain.dims[2] {
                continue;
            }
            for ly in 0..BLOCK {
                let j = key.1 as usize * BLOCK + ly;
                if j >= domain.dims[1] {
                    continue;
                }
                for lx in 0..BLOCK {
                    let i = key.0 as usize * BLOCK + lx;
                    if i >= domain.dims[0] {
                        continue;
                    }
                    let centre = domain.centre(i, j, k);
                    let velocity = grid.sample_velocity(centre, domain);
                    // Keep the backtrace inside one cell so a block and its
                    // neighbours always cover the upstream sample.
                    let travel = velocity * dt;
                    let limit = domain.h * 0.9;
                    let travel = if travel.length() > limit {
                        travel.normalize() * limit
                    } else {
                        travel
                    };
                    let source = (centre - travel).clamp(min, max);
                    let density = grid.sample_scalar(Field::Density, source, domain);
                    let temperature = grid.sample_scalar(Field::Temperature, source, domain);
                    let fuel = grid.sample_scalar(Field::Fuel, source, domain);
                    if density > DENSITY_EPS || temperature > TEMP_EPS || fuel > FUEL_EPS {
                        let advected_velocity = grid.sample_velocity(source, domain);
                        out.write_cell(i, j, k, density, temperature, fuel, advected_velocity);
                    }
                }
            }
        }
    }
    out
}

/// Smooth potential field for curl-noise turbulence. The noise force is the
/// curl of this potential, so it is divergence-free by construction.
fn turbulence_potential(p: Vec3, freq: f32, time: f32, seed: f32) -> Vec3 {
    Vec3::new(
        ((p.y * freq * 1.3 + time * 1.7 + seed * 0.71).sin()
            + (p.z * freq * 1.9 - time * 1.1 + seed * 1.37).cos())
            * 0.5,
        ((p.z * freq * 1.1 + time * 1.3 + seed * 2.13).sin()
            + (p.x * freq * 1.7 - time * 0.9 + seed * 0.53).cos())
            * 0.5,
        ((p.x * freq * 1.5 + time * 0.9 + seed * 1.71).sin()
            + (p.y * freq * 2.1 - time * 1.4 + seed * 2.91).cos())
            * 0.5,
    )
}

/// Divergence-free turbulence force direction, scaled to about unit length.
fn curl_noise(p: Vec3, freq: f32, time: f32, seed: u32) -> Vec3 {
    let freq = freq.max(0.05);
    let eps = (0.35 / freq).max(1e-3);
    let s = seed as f32;
    let sample = |point: Vec3| turbulence_potential(point, freq, time, s);
    let dx = (sample(p + Vec3::X * eps) - sample(p - Vec3::X * eps)) / (2.0 * eps);
    let dy = (sample(p + Vec3::Y * eps) - sample(p - Vec3::Y * eps)) / (2.0 * eps);
    let dz = (sample(p + Vec3::Z * eps) - sample(p - Vec3::Z * eps)) / (2.0 * eps);
    let curl = Vec3::new(dz.y - dy.z, dx.z - dz.x, dy.x - dx.y);
    (curl * (0.35 / freq)).clamp_length_max(1.0)
}

/// Combustion, cooling, dissipation and forces on every live cell.
fn apply_forces_and_combustion(
    grid: &mut SparseGrid,
    config: &PyroConfig,
    domain: &Domain,
    dt: f32,
    time: f32,
    max_speed: f32,
) {
    let keys: Vec<(i32, i32, i32)> = grid.blocks.keys().copied().collect();
    let dims = domain.dims;
    let cool = (-config.cooling * dt).exp();
    let density_decay = (-config.dissipation * dt).exp();
    let fuel_decay = (-config.dissipation * 0.5 * dt).exp();
    let burn_fraction = 1.0 - (-config.burn_rate * dt).exp();
    for key in keys {
        let Some(block) = grid.blocks.get_mut(&key) else {
            continue;
        };
        for lz in 0..BLOCK {
            let k = key.2 as usize * BLOCK + lz;
            if k >= dims[2] {
                continue;
            }
            for ly in 0..BLOCK {
                let j = key.1 as usize * BLOCK + ly;
                if j >= dims[1] {
                    continue;
                }
                for lx in 0..BLOCK {
                    let i = key.0 as usize * BLOCK + lx;
                    if i >= dims[0] {
                        continue;
                    }
                    let c = local_index(lx, ly, lz);
                    let mut density = block.density[c];
                    let mut temperature = block.temperature[c];
                    let mut fuel = block.fuel[c];
                    if density.max(temperature).max(fuel) <= 1e-6 {
                        block.velocity[c] = Vec3::ZERO;
                        continue;
                    }
                    if fuel > 0.0 && temperature >= config.burn_temp && burn_fraction > 0.0 {
                        let burn = (fuel * burn_fraction).min(fuel);
                        fuel -= burn;
                        temperature += burn * HEAT_RELEASE;
                        density += burn * SMOKE_YIELD;
                    }
                    temperature = (temperature * cool).min(MAX_TEMPERATURE);
                    density = (density * density_decay).min(MAX_DENSITY);
                    fuel = (fuel * fuel_decay).min(MAX_FUEL);
                    if temperature < TEMP_EPS {
                        temperature = 0.0;
                    }
                    if density < DENSITY_EPS {
                        density = 0.0;
                    }
                    if fuel < FUEL_EPS {
                        fuel = 0.0;
                    }
                    block.density[c] = density;
                    block.temperature[c] = temperature;
                    block.fuel[c] = fuel;

                    let centre = domain.centre(i, j, k);
                    let mut velocity = block.velocity[c];
                    velocity.y += dt * config.buoyancy * temperature;
                    velocity += config.wind * dt;
                    if config.turbulence > 0.0 {
                        let curl = curl_noise(centre, config.turbulence_freq, time, config.seed);
                        velocity += curl * (config.turbulence * 2.5 * dt);
                    }
                    velocity *= (1.0 - 0.35 * dt).max(0.0);
                    let speed = velocity.length();
                    if speed > max_speed && speed > 1e-6 {
                        velocity *= max_speed / speed;
                    }
                    if velocity.length_squared() < VEL_EPS * VEL_EPS {
                        velocity = Vec3::ZERO;
                    }
                    block.velocity[c] = velocity;
                }
            }
        }
    }
}

/// Give the empty cells around the smoke a share of its velocity.
///
/// The pressure solve needs room around the smoke to move air out of the way
/// of a rising plume. Without the halo the smoke is boxed in by zero velocity
/// and the projection kills its upward motion. Velocity-only cells are cleared
/// and rebuilt each substep from the smoke cells within [`VELOCITY_HALO`]
/// cells, so the halo never grows past the smoke.
fn halo_velocity(grid: &mut SparseGrid, domain: &Domain, halo: i32, max_speed: f32) {
    let dims = domain.dims;
    let keys: Vec<(i32, i32, i32)> = grid.blocks.keys().copied().collect();
    let mut sources: Vec<(usize, usize, usize, Vec3)> = Vec::new();
    for key in &keys {
        let Some(block) = grid.blocks.get_mut(key) else {
            continue;
        };
        for lz in 0..BLOCK {
            let k = key.2 as usize * BLOCK + lz;
            if k >= dims[2] {
                continue;
            }
            for ly in 0..BLOCK {
                let j = key.1 as usize * BLOCK + ly;
                if j >= dims[1] {
                    continue;
                }
                for lx in 0..BLOCK {
                    let i = key.0 as usize * BLOCK + lx;
                    if i >= dims[0] {
                        continue;
                    }
                    let c = local_index(lx, ly, lz);
                    if block.mass(c) > ACTIVE_EPS {
                        let v = block.velocity[c];
                        if v.length_squared() > VEL_EPS * VEL_EPS {
                            sources.push((i, j, k, v));
                        }
                    } else {
                        block.velocity[c] = Vec3::ZERO;
                    }
                }
            }
        }
    }
    if sources.is_empty() {
        return;
    }
    let mut spread: BTreeMap<(usize, usize, usize), (Vec3, f32)> = BTreeMap::new();
    for &(i, j, k, v) in &sources {
        for dz in -halo..=halo {
            for dy in -halo..=halo {
                for dx in -halo..=halo {
                    let distance = dx.abs().max(dy.abs()).max(dz.abs());
                    if distance == 0 {
                        continue;
                    }
                    let ni = i as i32 + dx;
                    let nj = j as i32 + dy;
                    let nk = k as i32 + dz;
                    if ni < 0
                        || nj < 0
                        || nk < 0
                        || ni as usize >= dims[0]
                        || nj as usize >= dims[1]
                        || nk as usize >= dims[2]
                    {
                        continue;
                    }
                    let (ni, nj, nk) = (ni as usize, nj as usize, nk as usize);
                    if grid.mass_at(ni, nj, nk) > ACTIVE_EPS {
                        continue;
                    }
                    let weight = 0.5f32.powi(distance);
                    let entry = spread.entry((ni, nj, nk)).or_insert((Vec3::ZERO, 0.0));
                    entry.0 += v * weight;
                    entry.1 += weight;
                }
            }
        }
    }
    for ((i, j, k), (sum, weight)) in spread {
        let mut v = sum / weight.max(1e-6);
        let speed = v.length();
        if speed > max_speed && speed > 1e-6 {
            v *= max_speed / speed;
        }
        if v.length_squared() > VEL_EPS * VEL_EPS {
            grid.write_cell(i, j, k, 0.0, 0.0, 0.0, v);
        }
    }
}

/// Remove divergence from the velocity field with a Jacobi pressure solve.
///
/// Divergence uses backward differences and the pressure gradient uses
/// forward differences, so `div(gradient(p))` is exactly the 7-point Laplacian
/// the Jacobi sweep relaxes. Returns `(max |divergence| before, after)` over
/// the live cells.
fn project_velocity(
    grid: &mut SparseGrid,
    domain: &Domain,
    iterations: usize,
    max_speed: f32,
) -> (f32, f32) {
    let dims = domain.dims;
    let (nx, ny, nz) = (dims[0], dims[1], dims[2]);
    let h = domain.h;
    let mut cells: Vec<(usize, usize, usize)> = Vec::new();
    for (&key, block) in &grid.blocks {
        for lz in 0..BLOCK {
            let k = key.2 as usize * BLOCK + lz;
            if k >= nz {
                continue;
            }
            for ly in 0..BLOCK {
                let j = key.1 as usize * BLOCK + ly;
                if j >= ny {
                    continue;
                }
                for lx in 0..BLOCK {
                    let i = key.0 as usize * BLOCK + lx;
                    if i >= nx {
                        continue;
                    }
                    let c = local_index(lx, ly, lz);
                    if block.mass(c) > ACTIVE_EPS
                        || block.velocity[c].length_squared() > VEL_EPS * VEL_EPS
                    {
                        cells.push((i, j, k));
                    }
                }
            }
        }
    }
    if cells.is_empty() {
        return (0.0, 0.0);
    }
    let divergence = |grid: &SparseGrid, i: usize, j: usize, k: usize| -> f32 {
        let v = grid.velocity_at(i as i32, j as i32, k as i32);
        let vx = grid.velocity_at(i as i32 - 1, j as i32, k as i32);
        let vy = grid.velocity_at(i as i32, j as i32 - 1, k as i32);
        let vz = grid.velocity_at(i as i32, j as i32, k as i32 - 1);
        ((v.x - vx.x) + (v.y - vy.y) + (v.z - vz.z)) / h
    };
    let mut divs = Vec::with_capacity(cells.len());
    let mut before = 0.0f32;
    for &(i, j, k) in &cells {
        let value = divergence(grid, i, j, k);
        before = before.max(value.abs());
        divs.push(value);
    }
    let flat = |i: usize, j: usize, k: usize| (k * ny + j) * nx + i;
    let total = nx * ny * nz;
    // Successive over-relaxation (Gauss-Seidel order, updated in place): many
    // fewer sweeps than Jacobi for the same divergence drop.
    const OMEGA: f32 = 1.7;
    let mut pressure = vec![0.0f32; total];
    let stride_y = nx;
    let stride_z = nx * ny;
    for _ in 0..iterations.max(1) {
        for (ci, &(i, j, k)) in cells.iter().enumerate() {
            let index = flat(i, j, k);
            let mut sum = 0.0f32;
            let mut diagonal = 0.0f32;
            // Forward neighbours always contribute (outside the domain reads
            // zero pressure). A backward neighbour outside the domain has no
            // gradient update, so it adds no term: the stencil matches
            // div(gradient) exactly at the domain walls too.
            if i + 1 < nx {
                sum += pressure[index + 1];
            }
            diagonal += 1.0;
            if i > 0 {
                sum += pressure[index - 1];
                diagonal += 1.0;
            }
            if j + 1 < ny {
                sum += pressure[index + stride_y];
            }
            diagonal += 1.0;
            if j > 0 {
                sum += pressure[index - stride_y];
                diagonal += 1.0;
            }
            if k + 1 < nz {
                sum += pressure[index + stride_z];
            }
            diagonal += 1.0;
            if k > 0 {
                sum += pressure[index - stride_z];
                diagonal += 1.0;
            }
            let target = (sum - h * h * divs[ci]) / diagonal.max(1.0);
            pressure[index] += OMEGA * (target - pressure[index]);
        }
    }
    // Subtract the pressure gradient. Every backward neighbour of an active
    // cell must receive the gradient too, otherwise its velocity stays at the
    // old value and the divergence at the active cell cannot reach zero. So
    // the update walks the active cells and their in-domain face neighbours.
    let mut update_set: BTreeSet<(usize, usize, usize)> = BTreeSet::new();
    for &(i, j, k) in &cells {
        update_set.insert((i, j, k));
        if i > 0 {
            update_set.insert((i - 1, j, k));
        }
        if i + 1 < nx {
            update_set.insert((i + 1, j, k));
        }
        if j > 0 {
            update_set.insert((i, j - 1, k));
        }
        if j + 1 < ny {
            update_set.insert((i, j + 1, k));
        }
        if k > 0 {
            update_set.insert((i, j, k - 1));
        }
        if k + 1 < nz {
            update_set.insert((i, j, k + 1));
        }
    }
    for (i, j, k) in update_set {
        let index = flat(i, j, k);
        let here = pressure[index];
        let px = if i + 1 < nx { pressure[index + 1] } else { 0.0 };
        let py = if j + 1 < ny {
            pressure[index + stride_y]
        } else {
            0.0
        };
        let pz = if k + 1 < nz {
            pressure[index + stride_z]
        } else {
            0.0
        };
        let mut velocity = grid.velocity_at(i as i32, j as i32, k as i32);
        velocity.x -= (px - here) / h;
        velocity.y -= (py - here) / h;
        velocity.z -= (pz - here) / h;
        let speed = velocity.length();
        if speed > max_speed && speed > 1e-6 {
            velocity *= max_speed / speed;
        }
        if velocity.length_squared() < VEL_EPS * VEL_EPS {
            velocity = Vec3::ZERO;
        }
        grid.write_velocity(i, j, k, velocity);
    }
    let mut after = 0.0f32;
    for &(i, j, k) in &cells {
        after = after.max(divergence(grid, i, j, k).abs());
    }
    (before, after)
}

/// One substep: inject, advect, add forces and combustion, then project.
fn step_substep(state: &mut PyroState, config: &PyroConfig, dt: f32, time: f32) {
    let domain = state.domain;
    inject_source(&mut state.grid, &state.source_strength, config, &domain, dt);
    let mut grid = advect(&state.grid, &domain, dt);
    let max_speed = 0.9 * domain.h / dt.max(1e-6);
    apply_forces_and_combustion(&mut grid, config, &domain, dt, time, max_speed);
    halo_velocity(&mut grid, &domain, VELOCITY_HALO, max_speed);
    project_velocity(&mut grid, &domain, config.divergence_iters, max_speed);
    grid.prune();
    state.grid = grid;
}

/// Solve to the configured target frame and return the state.
///
/// `start_frame` is the first simulated frame: the state starts empty just
/// before it, so a target of `start_frame` is one frame of simulation.
pub fn solve_state(config: &PyroConfig, input: Option<&Geometry>) -> PyroState {
    let domain = Domain::new(config);
    let (source_strength, source_kind) = build_source(config, &domain, input);
    let start = config.start_frame.max(1);
    let end = config.end_frame.max(start);
    let target = config.frame.clamp(start, end);
    let mut state = PyroState {
        frame: start - 1,
        domain,
        grid: SparseGrid::new(domain.dims),
        source_strength,
        source_kind,
        config: config.clone(),
    };
    let substeps = config.substeps.clamp(1, 4) as usize;
    let fps = config.fps.max(1.0);
    let dt = 1.0 / (fps * substeps as f32);
    while state.frame < target {
        let next_frame = state.frame + 1;
        for step in 0..substeps {
            let time = (next_frame as f32 - 1.0 + (step + 1) as f32 / substeps as f32) / fps;
            step_substep(&mut state, config, dt, time);
        }
        state.frame = next_frame;
    }
    state.frame = target;
    state
}

/// Run one substep's forces and return `(max |divergence| before projection,
/// after projection)`. Used by tests to prove the pressure solve works.
pub fn projection_diagnostics(config: &PyroConfig, input: Option<&Geometry>) -> (f32, f32) {
    let domain = Domain::new(config);
    let (source_strength, source_kind) = build_source(config, &domain, input);
    let mut state = PyroState {
        frame: config.start_frame - 1,
        domain,
        grid: SparseGrid::new(domain.dims),
        source_strength,
        source_kind,
        config: config.clone(),
    };
    let substeps = config.substeps.clamp(1, 4) as usize;
    let fps = config.fps.max(1.0);
    let dt = 1.0 / (fps * substeps as f32);
    let max_speed = 0.9 * domain.h / dt.max(1e-6);
    let mut result = (0.0, 0.0);
    for step in 0..2 {
        let time = (step + 1) as f32 * dt;
        inject_source(
            &mut state.grid,
            &state.source_strength,
            &state.config,
            &domain,
            dt,
        );
        let mut grid = advect(&state.grid, &domain, dt);
        apply_forces_and_combustion(&mut grid, &state.config, &domain, dt, time, max_speed);
        halo_velocity(&mut grid, &domain, VELOCITY_HALO, max_speed);
        result = project_velocity(&mut grid, &domain, config.divergence_iters, max_speed);
        grid.prune();
        state.grid = grid;
    }
    result
}

// ---- geometry -------------------------------------------------------------------

/// Gather the three fields onto the node grid of a volume primitive. The
/// node count is `resolution + 1` per axis.
fn gather_volumes(state: &PyroState) -> [VolumeData; 3] {
    let domain = state.domain;
    let dims = domain.dims;
    let nodes = [dims[0] + 1, dims[1] + 1, dims[2] + 1];
    let total = nodes[0] * nodes[1] * nodes[2];
    let mut density = vec![0.0f32; total];
    let mut temperature = vec![0.0f32; total];
    let mut fuel = vec![0.0f32; total];
    for z in 0..nodes[2] {
        for y in 0..nodes[1] {
            for x in 0..nodes[0] {
                let position = domain.origin + Vec3::new(x as f32, y as f32, z as f32) * domain.h;
                let index = (z * nodes[1] + y) * nodes[0] + x;
                density[index] = state
                    .grid
                    .sample_scalar(Field::Density, position, &domain)
                    .max(0.0);
                temperature[index] = state
                    .grid
                    .sample_scalar(Field::Temperature, position, &domain)
                    .max(0.0);
                fuel[index] = state
                    .grid
                    .sample_scalar(Field::Fuel, position, &domain)
                    .max(0.0);
            }
        }
    }
    let make = |name: &str, values: Vec<f32>| VolumeData {
        name: name.to_string(),
        shape: "Box".to_string(),
        origin: domain.origin,
        voxel_size: Vec3::splat(domain.h),
        resolution: [dims[0] as u32, dims[1] as u32, dims[2] as u32],
        values,
        display: "Box".to_string(),
    };
    [
        make("density", density),
        make("temperature", temperature),
        make("fuel", fuel),
    ]
}

/// Build the Pyro node output: three volume payloads plus detail attributes.
pub fn state_geometry(state: &PyroState) -> Geometry {
    let mut out = Geometry::new();
    out.volumes = gather_volumes(state).into();
    let stats = state.stats();
    let floats = &mut out.detail_attributes.floats;
    floats.insert("pyro_frame".to_string(), vec![state.frame as f32]);
    floats.insert("pyro_density".to_string(), vec![stats.total_density]);
    floats.insert("pyro_temperature".to_string(), vec![stats.max_temperature]);
    floats.insert("pyro_fuel".to_string(), vec![stats.total_fuel]);
    floats.insert(
        "pyro_burning_cells".to_string(),
        vec![stats.burning_cells as f32],
    );
    floats.insert(
        "pyro_active_blocks".to_string(),
        vec![stats.active_blocks as f32],
    );
    floats.insert(
        "pyro_active_cells".to_string(),
        vec![stats.active_cells as f32],
    );
    floats.insert(
        "pyro_dense_cells".to_string(),
        vec![stats.dense_cells as f32],
    );
    floats.insert("pyro_peak_y".to_string(), vec![stats.peak_y]);
    out.detail_attributes.strings.insert(
        "pyro_source".to_string(),
        vec![state.source_kind.to_string()],
    );
    out
}

/// Pyro SOP node evaluation: solve the sparse smoke and fire simulation and
/// return the volume geometry.
pub fn solve_geometry(input: Option<&Geometry>, p: &Values) -> Geometry {
    let config = PyroConfig::from_values(p);
    let state = solve_state(&config, input);
    state_geometry(&state)
}

// ---- Volume Visualize -----------------------------------------------------------

/// Volume Visualize SOP node evaluation: keep the volume payloads and write
/// the render contract the viewport and the still renderer read.
pub fn visualize_geometry(input: Option<&Geometry>, p: &Values) -> Geometry {
    let mut out = Geometry::new();
    let field = FIELD_NAMES.get(p.ev(V_FIELD)).copied().unwrap_or("Fire");
    let display = DISPLAY_NAMES
        .get(p.ev(V_DISPLAY))
        .copied()
        .unwrap_or("Volume");
    let opacity = p.f(V_OPACITY).clamp(0.0, 10.0);
    let density_scale = p.f(V_DENSITY_SCALE).clamp(0.0, 10.0);
    let temperature_scale = p.f(V_TEMPERATURE_SCALE).clamp(0.0, 10.0);
    let fire_intensity = p.f(V_FIRE_INTENSITY).clamp(0.0, 20.0);
    let has_volumes = input.is_some_and(|geometry| !geometry.volumes.is_empty());
    if let Some(geometry) = input {
        if has_volumes {
            out.volumes = geometry.volumes.clone();
            // Keep the solver and source readbacks so the viewport badge and
            // the file export still see them after the visualizer.
            out.detail_attributes = geometry.detail_attributes.clone();
            let render_volume = display == "Volume";
            for (index, volume) in out.volumes.iter_mut().enumerate() {
                volume.display = if render_volume {
                    "Volume".to_string()
                } else if index == 0 {
                    display.to_string()
                } else {
                    "Box".to_string()
                };
            }
        }
    }
    let render_volume = has_volumes && display == "Volume";
    out.detail_attributes.floats.insert(
        "volume_render".to_string(),
        vec![if render_volume { 1.0 } else { 0.0 }],
    );
    out.detail_attributes
        .strings
        .insert("volume_field".to_string(), vec![field.to_string()]);
    let floats = &mut out.detail_attributes.floats;
    floats.insert("volume_opacity".to_string(), vec![opacity]);
    floats.insert("volume_density_scale".to_string(), vec![density_scale]);
    floats.insert(
        "volume_temperature_scale".to_string(),
        vec![temperature_scale],
    );
    floats.insert("volume_fire_intensity".to_string(), vec![fire_intensity]);
    floats.insert(
        "volume_display".to_string(),
        vec![if has_volumes { 1.0 } else { 0.0 }],
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::Value;

    fn pyro_values() -> Values {
        Values(vec![
            Value::Float(12.0),
            Value::Float(0.25),
            Value::Vec3(Vec3::new(2.0, 3.0, 2.0)),
            Value::Float(4.0),
            Value::Float(0.4),
            Value::Float(1.2),
            Value::Float(1.0),
            Value::Float(1.6),
            Value::Float(1.0),
            Value::Float(1.2),
            Value::Float(2.0),
            Value::Int(12),
            Value::Vec3(Vec3::ZERO),
            Value::Float(0.35),
            Value::Int(1),
            Value::Int(48),
            Value::Float(24.0),
            Value::Int(2),
            Value::Int(1),
        ])
    }

    fn set_f(values: &mut Values, index: usize, value: f32) {
        values.0[index] = Value::Float(value);
    }

    fn set_i(values: &mut Values, index: usize, value: i32) {
        values.0[index] = Value::Int(value);
    }

    fn set_v(values: &mut Values, index: usize, value: Vec3) {
        values.0[index] = Value::Vec3(value);
    }

    fn config(values: &Values) -> PyroConfig {
        PyroConfig::from_values(values)
    }

    /// A closed axis-aligned box mesh with outward winding.
    fn box_geometry(center: Vec3, size: Vec3) -> Geometry {
        let h = size * 0.5;
        let corners = [
            Vec3::new(-h.x, -h.y, -h.z),
            Vec3::new(h.x, -h.y, -h.z),
            Vec3::new(h.x, h.y, -h.z),
            Vec3::new(-h.x, h.y, -h.z),
            Vec3::new(-h.x, -h.y, h.z),
            Vec3::new(h.x, -h.y, h.z),
            Vec3::new(h.x, h.y, h.z),
            Vec3::new(-h.x, h.y, h.z),
        ];
        let mut geometry = Geometry::new();
        for corner in corners {
            geometry.add_point(center + corner, Vec3::Y, Vec3::ONE, 1.0);
        }
        let faces: [[u32; 3]; 12] = [
            [4, 5, 6],
            [4, 6, 7],
            [1, 0, 3],
            [1, 3, 2],
            [0, 4, 7],
            [0, 7, 3],
            [5, 1, 2],
            [5, 2, 6],
            [0, 1, 5],
            [0, 5, 4],
            [3, 7, 6],
            [3, 6, 2],
        ];
        for face in faces {
            geometry.add_tri(face[0], face[1], face[2]);
        }
        geometry
    }

    /// A dense blob volume centred at `center` with half extent `half`.
    fn blob_volume_geometry(center: Vec3, half: f32) -> Geometry {
        let resolution = [6u32, 6, 6];
        let nodes = 7usize;
        let voxel = 2.0 * half / 6.0;
        let origin = center - Vec3::splat(half);
        let mut values = vec![0.0f32; nodes * nodes * nodes];
        for z in 0..nodes {
            for y in 0..nodes {
                for x in 0..nodes {
                    let position = origin + Vec3::new(x as f32, y as f32, z as f32) * voxel;
                    let normalised = (position - center).length() / half;
                    values[(z * nodes + y) * nodes + x] = (1.0 - normalised).clamp(0.0, 1.0);
                }
            }
        }
        let mut geometry = Geometry::new();
        geometry.volumes.push(VolumeData {
            name: "density".to_string(),
            shape: "Box".to_string(),
            origin,
            voxel_size: Vec3::splat(voxel),
            resolution,
            values,
            display: "Box".to_string(),
        });
        geometry
    }

    fn volume<'a>(geometry: &'a Geometry, name: &str) -> &'a VolumeData {
        geometry
            .volumes
            .iter()
            .find(|volume| volume.name == name)
            .unwrap_or_else(|| panic!("volume {name} is in the output"))
    }

    #[test]
    fn smoke_density_grows_and_rises_over_frames() {
        let mut values = pyro_values();
        set_f(&mut values, Y_FRAME, 1.0);
        let early = solve_state(&config(&values), None);
        assert_eq!(early.source_kind(), "Sphere");
        assert_eq!(early.frame, 1);
        let early_stats = early.stats();
        assert!(
            early_stats.total_density > 0.0,
            "the source injects smoke at frame 1"
        );
        assert!(early_stats.total_fuel > 0.0);
        assert!(early_stats.max_temperature > 0.0);
        assert!(
            early.temperature_at(Vec3::new(0.0, 0.5, 0.0)) > 0.0,
            "the source is hot"
        );
        assert!(
            early.fuel_at(Vec3::new(0.0, 0.5, 0.0)) > 0.0,
            "the source injects fuel"
        );

        set_f(&mut values, Y_FRAME, 8.0);
        let mid = solve_state(&config(&values), None);
        set_f(&mut values, Y_FRAME, 16.0);
        let late = solve_state(&config(&values), None);
        let mid_stats = mid.stats();
        let late_stats = late.stats();
        assert!(
            mid_stats.total_density > early_stats.total_density,
            "smoke grows from frame 1 to 8: {} -> {}",
            early_stats.total_density,
            mid_stats.total_density
        );
        assert!(
            late_stats.total_density > mid_stats.total_density,
            "smoke grows from frame 8 to 16: {} -> {}",
            mid_stats.total_density,
            late_stats.total_density
        );
        assert!(
            late_stats.peak_y > early_stats.peak_y + 0.05,
            "the plume rises: {} -> {}",
            early_stats.peak_y,
            late_stats.peak_y
        );
        assert!(late_stats.max_temperature > 0.0);
        assert!(late_stats.total_fuel > 0.0);
        assert!(late_stats.active_blocks > 0);

        // Same input and seed give the same fields; another seed differs.
        set_f(&mut values, Y_FRAME, 8.0);
        let repeat = solve_state(&config(&values), None);
        assert_eq!(mid.stats(), repeat.stats());
        let first = state_geometry(&mid);
        let second = state_geometry(&repeat);
        assert_eq!(
            volume(&first, "density").values,
            volume(&second, "density").values
        );
        assert_eq!(
            volume(&first, "temperature").values,
            volume(&second, "temperature").values
        );
        set_i(&mut values, Y_SEED, 9);
        let seeded = solve_state(&config(&values), None);
        let third = state_geometry(&seeded);
        assert_ne!(
            volume(&first, "density").values,
            volume(&third, "density").values,
            "the seed must change the turbulence"
        );
    }

    #[test]
    fn geometry_sdf_source_lights_fire_where_the_shape_is() {
        let geometry = box_geometry(Vec3::new(0.0, 0.9, 0.0), Vec3::new(0.6, 0.5, 0.6));
        let mut values = pyro_values();
        set_f(&mut values, Y_CONTAINER, 2.4);
        set_v(&mut values, Y_CONTAINER, Vec3::new(2.4, 3.0, 2.4));
        set_f(&mut values, Y_VOXEL, 0.2);
        set_f(&mut values, Y_FRAME, 1.0);
        let early = solve_state(&config(&values), Some(&geometry));
        assert_eq!(early.source_kind(), "Geometry SDF");
        assert!(early.stats().total_density > 0.0);
        assert!(
            early.density_at(Vec3::new(0.0, 0.9, 0.0)) > 0.0,
            "the interior of the shape lights smoke"
        );
        assert_eq!(
            early.density_at(Vec3::new(1.0, 2.7, 1.0)),
            0.0,
            "far from the shape the domain stays empty"
        );

        set_f(&mut values, Y_FRAME, 12.0);
        let late = solve_state(&config(&values), Some(&geometry));
        let stats = late.stats();
        assert!(
            late.density_at(Vec3::new(0.0, 1.45, 0.0)) > 0.0,
            "smoke rises above the shape: peak {}",
            stats.peak_y
        );
        assert!(
            stats.peak_y > 0.95,
            "the density centre of mass leaves the shape: {}",
            stats.peak_y
        );
        assert_eq!(late.density_at(Vec3::new(1.0, 2.7, 1.0)), 0.0);

        // The signed distance helper is negative inside and positive outside.
        let sdf = source_sdf(&geometry, Vec3::new(-0.8, 0.2, -0.8), 0.2, [8, 8, 8]);
        let at = |x: usize, y: usize, z: usize| sdf[(z * 8 + y) * 8 + x];
        assert!(
            at(3, 3, 3) < 0.0,
            "below the centre is inside: {}",
            at(3, 3, 3)
        );
        assert!(
            at(7, 7, 7) > 0.0,
            "the far corner is outside: {}",
            at(7, 7, 7)
        );
    }

    #[test]
    fn volume_source_injects_from_an_existing_volume() {
        let blob = blob_volume_geometry(Vec3::new(0.0, 0.9, 0.0), 0.3);
        let mut values = pyro_values();
        set_v(&mut values, Y_CONTAINER, Vec3::new(2.0, 2.0, 2.0));
        set_f(&mut values, Y_VOXEL, 0.25);
        set_f(&mut values, Y_FRAME, 1.0);
        let state = solve_state(&config(&values), Some(&blob));
        assert_eq!(state.source_kind(), "Volume");
        let stats = state.stats();
        assert!(stats.total_density > 0.0, "the volume emits smoke");
        assert!(
            state.density_at(Vec3::new(0.0, 0.9, 0.0)) > 0.0,
            "smoke sits at the blob centre"
        );
        assert_eq!(
            state.density_at(Vec3::new(0.9, 1.8, 0.9)),
            0.0,
            "the rest of the domain stays empty"
        );
        let geometry = state_geometry(&state);
        let density = volume(&geometry, "density");
        assert_eq!(density.name, "density");
        assert!(density.values.iter().sum::<f32>() > 0.0);
        assert_eq!(geometry.detail_attributes.floats["pyro_frame"][0], 1.0);
        assert_eq!(
            geometry.detail_attributes.strings["pyro_source"][0],
            "Volume"
        );
        assert!(geometry.positions.is_empty() && geometry.indices.is_empty());
    }

    #[test]
    fn buoyancy_cooling_dissipation_and_fuel_controls_act() {
        let mut base = pyro_values();
        set_f(&mut base, Y_FRAME, 10.0);

        let calm = solve_state(&config(&base), None);
        let mut strong = base.clone();
        set_f(&mut strong, Y_BUOYANCY, 14.0);
        let lifted = solve_state(&config(&strong), None);
        assert!(
            lifted.stats().peak_y > calm.stats().peak_y + 0.02,
            "more buoyancy lifts the plume: {} vs {}",
            calm.stats().peak_y,
            lifted.stats().peak_y
        );

        let mut hot = base.clone();
        set_f(&mut hot, Y_COOLING, 0.2);
        let warm = solve_state(&config(&hot), None);
        let mut cold = base.clone();
        set_f(&mut cold, Y_COOLING, 16.0);
        let chilled = solve_state(&config(&cold), None);
        assert!(
            chilled.stats().max_temperature < warm.stats().max_temperature * 0.8,
            "cooling lowers the peak temperature: {} vs {}",
            chilled.stats().max_temperature,
            warm.stats().max_temperature
        );

        let mut damp = base.clone();
        set_f(&mut damp, Y_DISSIPATION, 4.0);
        let thin = solve_state(&config(&damp), None);
        assert!(
            thin.stats().total_density < calm.stats().total_density * 0.8,
            "dissipation thins the smoke: {} vs {}",
            thin.stats().total_density,
            calm.stats().total_density
        );

        let mut starving = base.clone();
        set_f(&mut starving, Y_FUEL, 0.0);
        let dark = solve_state(&config(&starving), None);
        let dark_stats = dark.stats();
        assert_eq!(dark_stats.total_density, 0.0, "no fuel, no smoke");
        assert_eq!(dark_stats.total_fuel, 0.0);
        assert_eq!(dark_stats.max_temperature, 0.0, "no fuel, no fire");
        assert_eq!(dark_stats.burning_cells, 0);

        let mut slow = base.clone();
        set_f(&mut slow, Y_BURN_RATE, 0.0);
        let unlit = solve_state(&config(&slow), None);
        assert!(
            unlit.stats().max_temperature < calm.stats().max_temperature,
            "fuel that cannot burn adds no heat: {} vs {}",
            unlit.stats().max_temperature,
            calm.stats().max_temperature
        );
        assert_eq!(unlit.stats().burning_cells, 0);
        assert!(
            unlit.stats().total_fuel > calm.stats().total_fuel,
            "unburned fuel piles up: {} vs {}",
            unlit.stats().total_fuel,
            calm.stats().total_fuel
        );
        assert!(calm.density_at(Vec3::new(0.0, 0.7, 0.0)) > 0.0);
    }

    #[test]
    fn divergence_drops_after_projection() {
        let mut values = pyro_values();
        set_v(&mut values, Y_CONTAINER, Vec3::new(2.0, 3.0, 2.0));
        set_i(&mut values, Y_DIVERGENCE, 32);
        let (before, after) = projection_diagnostics(&config(&values), None);
        assert!(before > 0.05, "the forces create divergence: {before}");
        assert!(
            after < before * 0.5,
            "the pressure solve removes divergence: {before} -> {after}"
        );
        assert!(after.is_finite());

        // Turbulence alone keeps a velocity field alive with no buoyancy.
        let mut turbulent = values.clone();
        set_f(&mut turbulent, Y_BUOYANCY, 0.0);
        set_f(&mut turbulent, Y_TURBULENCE, 2.0);
        let state = solve_state(&config(&turbulent), None);
        let (turbulent_before, _) = {
            let mut advanced = turbulent.clone();
            set_f(&mut advanced, Y_FRAME, 4.0);
            projection_diagnostics(&config(&advanced), None)
        };
        assert!(
            turbulent_before > 0.0,
            "curl-noise turbulence creates motion"
        );
        assert!(state.stats().total_density > 0.0);
    }

    #[test]
    fn sparse_storage_uses_far_fewer_blocks_than_dense() {
        let mut values = pyro_values();
        set_v(&mut values, Y_CONTAINER, Vec3::new(6.0, 6.0, 6.0));
        set_f(&mut values, Y_VOXEL, 0.3);
        set_f(&mut values, Y_FRAME, 14.0);
        set_f(&mut values, Y_TURBULENCE, 0.2);
        let state = solve_state(&config(&values), None);
        let stats = state.stats();
        let (origin, voxel, dims) = state.domain();
        assert_eq!(dims, [20, 20, 20]);
        assert_eq!(voxel, 0.3);
        assert_eq!(origin.y, 0.0);
        assert!((origin.x + 3.0).abs() < 1e-4 && (origin.z + 3.0).abs() < 1e-4);
        assert_eq!(stats.dense_cells, 20 * 20 * 20);
        assert!(
            stats.active_blocks > 0 && stats.active_blocks <= 12,
            "a small plume uses few blocks: {} of 27",
            stats.active_blocks
        );
        assert!(
            stats.active_cells * 4 < stats.dense_cells,
            "active cells {} stay far below dense cells {}",
            stats.active_cells,
            stats.dense_cells
        );
        let geometry = state_geometry(&state);
        assert_eq!(
            geometry.detail_attributes.floats["pyro_active_blocks"][0] as usize,
            stats.active_blocks
        );
        assert_eq!(
            geometry.detail_attributes.floats["pyro_dense_cells"][0] as usize,
            stats.dense_cells
        );
    }

    #[test]
    fn visualize_contract_sets_field_and_render_attributes() {
        let mut values = pyro_values();
        set_f(&mut values, Y_FRAME, 4.0);
        let solved = solve_geometry(None, &values);
        assert_eq!(solved.volumes.len(), 3);

        let mut viz = Values(vec![
            Value::Enum(0),
            Value::Float(1.4),
            Value::Float(0.8),
            Value::Float(1.2),
            Value::Float(3.0),
            Value::Enum(0),
        ]);
        let fire = visualize_geometry(Some(&solved), &viz);
        assert_eq!(fire.volumes.len(), 3);
        assert_eq!(fire.volumes[0].display, "Volume");
        assert_eq!(fire.detail_attributes.floats["volume_render"][0], 1.0);
        assert_eq!(fire.detail_attributes.strings["volume_field"][0], "Fire");
        assert_eq!(fire.detail_attributes.floats["volume_opacity"][0], 1.4);
        assert_eq!(
            fire.detail_attributes.floats["volume_density_scale"][0],
            0.8
        );
        assert_eq!(
            fire.detail_attributes.floats["volume_temperature_scale"][0],
            1.2
        );
        assert_eq!(
            fire.detail_attributes.floats["volume_fire_intensity"][0],
            3.0
        );

        viz.0[V_FIELD] = Value::Enum(1);
        viz.0[V_DISPLAY] = Value::Enum(1);
        let smoke_box = visualize_geometry(Some(&solved), &viz);
        assert_eq!(smoke_box.detail_attributes.floats["volume_render"][0], 0.0);
        assert_eq!(
            smoke_box.detail_attributes.strings["volume_field"][0],
            "Smoke"
        );
        assert_eq!(smoke_box.volumes[0].display, "Box");

        viz.0[V_DISPLAY] = Value::Enum(2);
        let slice = visualize_geometry(Some(&solved), &viz);
        assert_eq!(slice.volumes[0].display, "Slice");
        assert_eq!(slice.detail_attributes.floats["volume_render"][0], 0.0);

        let empty = visualize_geometry(None, &viz);
        assert_eq!(empty.detail_attributes.floats["volume_render"][0], 0.0);
        assert!(empty.volumes.is_empty());
    }

    #[test]
    fn solve_is_bounded_finite_and_non_negative_for_a_full_run() {
        let mut values = pyro_values();
        set_f(&mut values, Y_FRAME, 24.0);
        let solved = solve_geometry(None, &values);
        for volume in &solved.volumes {
            assert_eq!(volume.resolution, [8, 12, 8]);
            assert_eq!(
                volume.values.len(),
                9 * 13 * 9,
                "values hold resolution + 1 nodes per axis"
            );
            assert!(
                volume
                    .values
                    .iter()
                    .all(|value| value.is_finite() && *value >= 0.0),
                "{} stays finite and non-negative",
                volume.name
            );
            assert!(volume.values.iter().any(|value| *value > 0.0));
        }
        let floats = &solved.detail_attributes.floats;
        assert_eq!(floats["pyro_frame"][0], 24.0);
        assert!(floats["pyro_density"][0] > 0.0);
        assert!(floats["pyro_temperature"][0] > 0.0);
        assert!(floats["pyro_active_blocks"][0] >= 1.0);
        assert!(floats["pyro_peak_y"][0] > 0.0);
        assert!(floats["pyro_peak_y"][0] < 3.0);
        assert!(solved.detail_attributes.strings["pyro_source"][0] == "Sphere");
    }
}
