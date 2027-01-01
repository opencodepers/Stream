//! FLIP/PIC hybrid liquid solver with a narrow-band whitewater surface.
//!
//! Particles carry position, velocity and whitewater flags. A staggered MAC
//! grid receives particle velocities (P2G), applies gravity, viscosity,
//! surface tension and vorticity confinement, projects the velocity field to
//! be divergence free and transfers the change back to the particles with a
//! FLIP/PIC blend. The surface node builds a sparse narrow-band density field
//! around the particles and meshes its isosurface with marching tetrahedra.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use glam::Vec3;

use crate::geometry::Geometry;
use crate::nodes::Values;

// ---- Flip Source parameters -----------------------------------------------------

pub const FS_BOX_SIZE: usize = 0;
pub const FS_CENTER: usize = 1;
pub const FS_VELOCITY: usize = 2;
pub const FS_SEPARATION: usize = 3;
pub const FS_SEED: usize = 4;

// ---- FLIP solve parameters ------------------------------------------------------

pub const F_FRAME: usize = 0;
pub const F_SEPARATION: usize = 1;
pub const F_GRID: usize = 2;
pub const F_GRAVITY: usize = 3;
pub const F_VISCOSITY: usize = 4;
pub const F_SURFACE_TENSION: usize = 5;
pub const F_SUBSTEPS: usize = 6;
pub const F_RESEED: usize = 7;
pub const F_VORTICITY: usize = 8;
pub const F_FLIP: usize = 9;
pub const F_CONTAINER: usize = 10;
pub const F_START: usize = 11;
pub const F_END: usize = 12;
pub const F_FPS: usize = 13;
pub const F_SEED: usize = 14;
pub const F_CACHE: usize = 15;
pub const F_WRITE: usize = 16;
pub const F_READ: usize = 17;
pub const F_OPEN_TOP: usize = 18;

// ---- Flip Surface parameters ----------------------------------------------------

pub const SF_RADIUS: usize = 0;
pub const SF_THRESHOLD: usize = 1;
pub const SF_SMOOTH: usize = 2;
pub const SF_VOXEL: usize = 3;
pub const SF_BAND: usize = 4;
pub const SF_WHITEWATER: usize = 5;
pub const SF_FOAM: usize = 6;
pub const SF_SPRAY: usize = 7;
pub const SF_BUBBLE: usize = 8;

/// Hard cap on particles, so reseeding cannot grow without bound.
pub const MAX_PARTICLES: usize = 6000;
/// Hard cap on MAC grid cells, so a high grid setting stays memory light.
const MAX_CELLS: usize = 200_000;
/// Emitter samples refilled per substep when Reseeding is on.
const INJECT_PER_SUBSTEP: usize = 64;

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The last error reported by [`solve_geometry`], for the error card.
pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

pub fn clear_last_error() {
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
}

fn record_error(message: &str) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
}

/// Solver parameters read from the FLIP node.
#[derive(Clone, Debug, PartialEq)]
pub struct FlipConfig {
    pub separation: f32,
    pub grid: usize,
    pub gravity: f32,
    pub viscosity: f32,
    pub surface_tension: f32,
    pub substeps: usize,
    pub reseed: bool,
    pub vorticity: f32,
    pub flip_ratio: f32,
    pub container: Vec3,
    pub start_frame: i32,
    pub end_frame: i32,
    pub fps: f32,
    pub seed: u32,
    pub open_top: bool,
}

impl FlipConfig {
    pub fn from_values(p: &Values) -> Self {
        let raw = p.v(F_CONTAINER).abs();
        let container = Vec3::new(
            if raw.x > 0.0 {
                raw.x.clamp(0.3, 12.0)
            } else {
                2.4
            },
            if raw.y > 0.0 {
                raw.y.clamp(0.3, 12.0)
            } else {
                2.4
            },
            if raw.z > 0.0 {
                raw.z.clamp(0.3, 12.0)
            } else {
                2.4
            },
        );
        let start_frame = p.iv(F_START).max(1);
        Self {
            separation: p.f(F_SEPARATION).clamp(0.03, 0.6),
            grid: p.iv(F_GRID).clamp(8, 96) as usize,
            gravity: p.f(F_GRAVITY),
            viscosity: p.f(F_VISCOSITY).clamp(0.0, 1.0),
            surface_tension: p.f(F_SURFACE_TENSION).clamp(0.0, 5.0),
            substeps: p.iv(F_SUBSTEPS).clamp(1, 8) as usize,
            reseed: p.bv(F_RESEED),
            vorticity: p.f(F_VORTICITY).clamp(0.0, 10.0),
            flip_ratio: p.f(F_FLIP).clamp(0.0, 1.0),
            container,
            start_frame,
            end_frame: p.iv(F_END).max(start_frame),
            fps: p.f(F_FPS).clamp(1.0, 240.0),
            seed: p.iv(F_SEED).max(0) as u32,
            open_top: p.bv(F_OPEN_TOP),
        }
    }
}

/// Complete particle state at one frame. Cache files store this state.
#[derive(Clone, Debug, PartialEq)]
pub struct FlipState {
    pub frame: i32,
    pub container: Vec3,
    pub separation: f32,
    pub positions: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
    pub foam: Vec<f32>,
    pub spray: Vec<f32>,
    pub bubble: Vec<f32>,
    pub age: Vec<f32>,
    /// Largest divergence left by the last pressure projection.
    pub max_divergence: f32,
}

impl FlipState {
    pub fn point_count(&self) -> usize {
        self.positions.len()
    }

    fn whitewater_counts(&self) -> (usize, usize, usize) {
        let count = |values: &[f32]| values.iter().filter(|value| **value > 0.05).count();
        (count(&self.foam), count(&self.spray), count(&self.bubble))
    }
}

/// Result of one cook up to the requested frame.
#[derive(Clone, Debug)]
pub struct FlipCook {
    pub state: FlipState,
    /// Frame read from the cache when Read was on.
    pub resumed_from: Option<i32>,
    /// True when the target frame was played back from a cached file.
    pub from_cache: bool,
    /// Frames stepped during this cook.
    pub stepped: i32,
}

fn hash01(value: u32, seed: u32) -> f32 {
    let mut x = value.wrapping_add(seed.wrapping_mul(0x9e37_79b9));
    x ^= x >> 16;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae35);
    x ^= x >> 16;
    (x & 0x00ff_ffff) as f32 / 0x0100_0000 as f32
}

fn water_colour(speed: f32) -> Vec3 {
    let t = (speed / 3.0).clamp(0.0, 1.0);
    Vec3::new(0.06, 0.28, 0.72).lerp(Vec3::new(0.55, 0.86, 1.0), t)
}

/// Index of a hash cell that contains `point`.
fn cell_key(point: Vec3, cell: f32) -> (i32, i32, i32) {
    (
        (point.x / cell).floor() as i32,
        (point.y / cell).floor() as i32,
        (point.z / cell).floor() as i32,
    )
}

/// A jittered lattice of points filling `box_size` centred on `center`.
fn lattice_points(
    center: Vec3,
    box_size: Vec3,
    separation: f32,
    seed: u32,
    cap: usize,
) -> Vec<Vec3> {
    let sep = separation.max(0.01);
    let size = box_size.abs().max(Vec3::splat(sep * 0.5));
    let mut nx = (size.x / sep + 0.5).floor().max(1.0) as usize;
    let mut ny = (size.y / sep + 0.5).floor().max(1.0) as usize;
    let mut nz = (size.z / sep + 0.5).floor().max(1.0) as usize;
    while nx * ny * nz > cap {
        if nx >= ny && nx >= nz && nx > 1 {
            nx -= 1;
        } else if ny >= nz && ny > 1 {
            ny -= 1;
        } else if nz > 1 {
            nz -= 1;
        } else {
            break;
        }
    }
    let spacing = Vec3::new(size.x / nx as f32, size.y / ny as f32, size.z / nz as f32);
    let min = center - size * 0.5;
    let mut out = Vec::with_capacity(nx * ny * nz);
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let index = out.len() as u32;
                let jitter = Vec3::new(
                    hash01(index, seed ^ 0x0000_51ed) - 0.5,
                    hash01(index, seed ^ 0x0000_2f1d) - 0.5,
                    hash01(index, seed ^ 0x0000_7a3b) - 0.5,
                ) * spacing
                    * 0.18;
                out.push(
                    min + Vec3::new(
                        (i as f32 + 0.5) * spacing.x,
                        (j as f32 + 0.5) * spacing.y,
                        (k as f32 + 0.5) * spacing.z,
                    ) + jitter,
                );
            }
        }
    }
    out
}

/// Flip Source node: an emitter lattice with velocity attributes.
pub fn source_geometry(p: &Values) -> Geometry {
    let box_size = p.v(FS_BOX_SIZE).abs().max(Vec3::splat(0.05));
    let center = p.v(FS_CENTER);
    let velocity = p.v(FS_VELOCITY);
    let separation = p.f(FS_SEPARATION).clamp(0.03, 0.6);
    let seed = p.iv(FS_SEED).max(0) as u32;
    let points = lattice_points(
        center,
        box_size,
        separation,
        seed.wrapping_mul(97) ^ 0x51f1_3a27,
        1500,
    );
    let mut out = Geometry::with_capacity(points.len(), 0);
    let color = Vec3::new(0.18, 0.50, 0.92);
    for position in &points {
        out.add_point(*position, Vec3::Y, color, separation * 0.45);
    }
    let velocities = vec![velocity; points.len()];
    out.attributes.vectors.insert("v".to_string(), velocities);
    out.detail_attributes
        .floats
        .insert("flip_emitter_points".to_string(), vec![points.len() as f32]);
    out
}

// ---- emitter ----------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct EmitterSample {
    position: Vec3,
    velocity: Vec3,
}

/// Collision margin inside the domain, in world units.
fn collision_margin(config: &FlipConfig) -> f32 {
    (config.separation * 0.35).min(config.container.min_element() * 0.08)
}

fn clamp_position(position: &mut Vec3, container: Vec3, margin: f32) {
    let half_x = container.x * 0.5;
    let half_z = container.z * 0.5;
    position.x = position.x.clamp(-half_x + margin, half_x - margin);
    position.z = position.z.clamp(-half_z + margin, half_z - margin);
    position.y = position.y.clamp(margin, container.y - margin);
}

/// The emitter region: an input geometry's point/triangle bounds and mean
/// velocity, or a default box near the top of the container. The box is always
/// kept inside the domain so injected particles start in valid cells.
fn emitter_box(config: &FlipConfig, emitter: Option<&Geometry>) -> (Vec3, Vec3, Vec3) {
    let container = config.container;
    let sep = config.separation;
    let fallback = (
        Vec3::new(0.0, container.y * 0.72, 0.0),
        Vec3::new(container.x * 0.42, container.y * 0.18, container.z * 0.42),
        Vec3::ZERO,
    );
    let (mut center, mut size, velocity) = match emitter.filter(|geometry| !geometry.is_empty()) {
        Some(geometry) => {
            let bounds = geometry.bounds();
            if !bounds.is_valid() {
                fallback
            } else {
                let velocity = geometry
                    .attributes
                    .vectors
                    .get("v")
                    .filter(|column| !column.is_empty())
                    .map(|column| column.iter().copied().sum::<Vec3>() / column.len() as f32)
                    .unwrap_or(Vec3::ZERO);
                if geometry.point_count() > 0 {
                    (
                        bounds.center(),
                        bounds.size() + Vec3::splat(sep * 0.95),
                        velocity,
                    )
                } else {
                    (
                        bounds.center(),
                        bounds.size().max(Vec3::splat(sep)),
                        velocity,
                    )
                }
            }
        }
        None => fallback,
    };
    let max_size = (container * 0.72).max(Vec3::splat(0.05));
    size = Vec3::new(
        size.x.clamp(sep.min(max_size.x), max_size.x),
        size.y.clamp(sep.min(max_size.y), max_size.y),
        size.z.clamp(sep.min(max_size.z), max_size.z),
    );
    let half = size * 0.5;
    let margin = collision_margin(config);
    let clamp_axis = |value: f32, lo: f32, hi: f32, fallback: f32| -> f32 {
        if lo <= hi {
            value.clamp(lo, hi)
        } else {
            fallback
        }
    };
    center.x = clamp_axis(
        center.x,
        -container.x * 0.5 + half.x + margin,
        container.x * 0.5 - half.x - margin,
        0.0,
    );
    center.z = clamp_axis(
        center.z,
        -container.z * 0.5 + half.z + margin,
        container.z * 0.5 - half.z - margin,
        0.0,
    );
    center.y = clamp_axis(
        center.y,
        half.y + margin,
        container.y - half.y - margin,
        container.y * 0.5,
    );
    (center, size, velocity)
}

/// Emitter lattice at the solver's particle separation.
fn emitter_lattice(config: &FlipConfig, emitter: Option<&Geometry>) -> Vec<EmitterSample> {
    let (center, size, velocity) = emitter_box(config, emitter);
    let points = lattice_points(
        center,
        size,
        config.separation,
        config.seed.wrapping_mul(131) ^ 0x9f37_79b9,
        1200,
    );
    points
        .into_iter()
        .map(|position| EmitterSample { position, velocity })
        .collect()
}

// ---- MAC grid -----------------------------------------------------------------------

struct MacGrid {
    nx: usize,
    ny: usize,
    nz: usize,
    h: Vec3,
    origin: Vec3,
    u: Vec<f32>,
    v: Vec<f32>,
    w: Vec<f32>,
    uw: Vec<f32>,
    vw: Vec<f32>,
    ww: Vec<f32>,
    mass: Vec<f32>,
    /// Cells that contain at least one particle; the fluid mask.
    active: Vec<bool>,
}

fn uidx(nx: usize, ny: usize, i: usize, j: usize, k: usize) -> usize {
    i + (nx + 1) * (j + ny * k)
}

fn vidx(nx: usize, ny: usize, i: usize, j: usize, k: usize) -> usize {
    i + nx * (j + (ny + 1) * k)
}

fn widx(nx: usize, ny: usize, i: usize, j: usize, k: usize) -> usize {
    i + nx * (j + ny * k)
}

fn cidx(nx: usize, ny: usize, i: usize, j: usize, k: usize) -> usize {
    i + nx * (j + ny * k)
}

impl MacGrid {
    fn new(config: &FlipConfig) -> Self {
        let c = config.container;
        let longest = c.max_element().max(1e-3);
        let target = config.grid.clamp(8, 96) as f32;
        let mut nx = ((target * c.x / longest).round() as usize).max(4);
        let mut ny = ((target * c.y / longest).round() as usize).max(4);
        let mut nz = ((target * c.z / longest).round() as usize).max(4);
        while nx * ny * nz > MAX_CELLS {
            if nx >= ny && nx >= nz && nx > 4 {
                nx -= 1;
            } else if ny >= nz && ny > 4 {
                ny -= 1;
            } else if nz > 4 {
                nz -= 1;
            } else {
                break;
            }
        }
        let h = Vec3::new(c.x / nx as f32, c.y / ny as f32, c.z / nz as f32);
        let origin = Vec3::new(-c.x * 0.5, 0.0, -c.z * 0.5);
        Self {
            nx,
            ny,
            nz,
            h,
            origin,
            u: vec![0.0; (nx + 1) * ny * nz],
            v: vec![0.0; nx * (ny + 1) * nz],
            w: vec![0.0; nx * ny * (nz + 1)],
            uw: vec![0.0; (nx + 1) * ny * nz],
            vw: vec![0.0; nx * (ny + 1) * nz],
            ww: vec![0.0; nx * ny * (nz + 1)],
            mass: vec![0.0; nx * ny * nz],
            active: vec![false; nx * ny * nz],
        }
    }

    fn cells(&self) -> usize {
        self.nx * self.ny * self.nz
    }

    fn cell_xyz(&self, c: usize) -> (usize, usize, usize) {
        let i = c % self.nx;
        let t = c / self.nx;
        (i, t % self.ny, t / self.ny)
    }

    fn clear(&mut self) {
        self.u.fill(0.0);
        self.v.fill(0.0);
        self.w.fill(0.0);
        self.uw.fill(0.0);
        self.vw.fill(0.0);
        self.ww.fill(0.0);
        self.mass.fill(0.0);
        self.active.fill(false);
    }

    fn max_cell(&self) -> usize {
        self.nx.max(self.ny).max(self.nz)
    }
}

/// Cell-centred interpolation coordinate: `coord` is in cell-index space minus
/// half a cell, so nodes sit at integers. Returns the lower node and weight.
fn cell_lerp(coord: f32, n: usize) -> (usize, f32) {
    let last = (n.max(2) - 1) as f32;
    let c = coord.clamp(0.0, last - 1e-4);
    let i0 = (c.floor() as usize).min(n - 2);
    (i0, (c - i0 as f32).clamp(0.0, 1.0))
}

/// Face-centred interpolation coordinate: faces sit at integers `0..=n`.
fn face_lerp(coord: f32, n: usize) -> (usize, f32) {
    let c = coord.clamp(0.0, n as f32);
    let i0 = (c.floor() as usize).min(n - 1);
    (i0, (c - i0 as f32).clamp(0.0, 1.0))
}

/// Keep a position a hair inside the grid so trilinear weights stay in range.
fn clamp_to_grid(position: Vec3, grid: &MacGrid) -> Vec3 {
    let margin = grid.h.min_element() * 0.05;
    let hi = grid.origin
        + Vec3::new(
            grid.h.x * grid.nx as f32,
            grid.h.y * grid.ny as f32,
            grid.h.z * grid.nz as f32,
        );
    Vec3::new(
        position.x.clamp(grid.origin.x + margin, hi.x - margin),
        position.y.clamp(grid.origin.y + margin, hi.y - margin),
        position.z.clamp(grid.origin.z + margin, hi.z - margin),
    )
}

/// Particle-to-grid: accumulate cell mass and staggered face velocities with
/// trilinear weights, then normalise each face by its accumulated weight.
fn p2g(grid: &mut MacGrid, positions: &[Vec3], velocities: &[Vec3]) {
    grid.clear();
    for (position, velocity) in positions.iter().zip(velocities.iter()) {
        let pos = clamp_to_grid(*position, grid);
        // The cell that contains the particle is fluid.
        let cx = (((pos.x - grid.origin.x) / grid.h.x).floor() as isize)
            .clamp(0, grid.nx as isize - 1) as usize;
        let cy = (((pos.y - grid.origin.y) / grid.h.y).floor() as isize)
            .clamp(0, grid.ny as isize - 1) as usize;
        let cz = (((pos.z - grid.origin.z) / grid.h.z).floor() as isize)
            .clamp(0, grid.nz as isize - 1) as usize;
        grid.active[cidx(grid.nx, grid.ny, cx, cy, cz)] = true;
        // Cell mass.
        let (i0, tx) = cell_lerp((pos.x - grid.origin.x) / grid.h.x - 0.5, grid.nx);
        let (j0, ty) = cell_lerp((pos.y - grid.origin.y) / grid.h.y - 0.5, grid.ny);
        let (k0, tz) = cell_lerp((pos.z - grid.origin.z) / grid.h.z - 0.5, grid.nz);
        for (dk, wz) in [(0usize, 1.0 - tz), (1, tz)] {
            for (dj, wy) in [(0usize, 1.0 - ty), (1, ty)] {
                for (di, wx) in [(0usize, 1.0 - tx), (1, tx)] {
                    grid.mass[cidx(grid.nx, grid.ny, i0 + di, j0 + dj, k0 + dk)] += wx * wy * wz;
                }
            }
        }
        // u faces: integer in x, cell centred in y and z.
        let (i0, tx) = face_lerp((pos.x - grid.origin.x) / grid.h.x, grid.nx);
        let (j0, ty) = cell_lerp((pos.y - grid.origin.y) / grid.h.y - 0.5, grid.ny);
        let (k0, tz) = cell_lerp((pos.z - grid.origin.z) / grid.h.z - 0.5, grid.nz);
        for (dk, wz) in [(0usize, 1.0 - tz), (1, tz)] {
            for (dj, wy) in [(0usize, 1.0 - ty), (1, ty)] {
                for (di, wx) in [(0usize, 1.0 - tx), (1, tx)] {
                    let index = uidx(grid.nx, grid.ny, i0 + di, j0 + dj, k0 + dk);
                    let weight = wx * wy * wz;
                    grid.u[index] += velocity.x * weight;
                    grid.uw[index] += weight;
                }
            }
        }
        // v faces: cell centred in x and z, integer in y.
        let (i0, tx) = cell_lerp((pos.x - grid.origin.x) / grid.h.x - 0.5, grid.nx);
        let (j0, ty) = face_lerp((pos.y - grid.origin.y) / grid.h.y, grid.ny);
        let (k0, tz) = cell_lerp((pos.z - grid.origin.z) / grid.h.z - 0.5, grid.nz);
        for (dk, wz) in [(0usize, 1.0 - tz), (1, tz)] {
            for (dj, wy) in [(0usize, 1.0 - ty), (1, ty)] {
                for (di, wx) in [(0usize, 1.0 - tx), (1, tx)] {
                    let index = vidx(grid.nx, grid.ny, i0 + di, j0 + dj, k0 + dk);
                    let weight = wx * wy * wz;
                    grid.v[index] += velocity.y * weight;
                    grid.vw[index] += weight;
                }
            }
        }
        // w faces: cell centred in x and y, integer in z.
        let (i0, tx) = cell_lerp((pos.x - grid.origin.x) / grid.h.x - 0.5, grid.nx);
        let (j0, ty) = cell_lerp((pos.y - grid.origin.y) / grid.h.y - 0.5, grid.ny);
        let (k0, tz) = face_lerp((pos.z - grid.origin.z) / grid.h.z, grid.nz);
        for (dk, wz) in [(0usize, 1.0 - tz), (1, tz)] {
            for (dj, wy) in [(0usize, 1.0 - ty), (1, ty)] {
                for (di, wx) in [(0usize, 1.0 - tx), (1, tx)] {
                    let index = widx(grid.nx, grid.ny, i0 + di, j0 + dj, k0 + dk);
                    let weight = wx * wy * wz;
                    grid.w[index] += velocity.z * weight;
                    grid.ww[index] += weight;
                }
            }
        }
    }
    for index in 0..grid.u.len() {
        grid.u[index] = if grid.uw[index] > 1e-6 {
            grid.u[index] / grid.uw[index]
        } else {
            0.0
        };
    }
    for index in 0..grid.v.len() {
        grid.v[index] = if grid.vw[index] > 1e-6 {
            grid.v[index] / grid.vw[index]
        } else {
            0.0
        };
    }
    for index in 0..grid.w.len() {
        grid.w[index] = if grid.ww[index] > 1e-6 {
            grid.w[index] / grid.ww[index]
        } else {
            0.0
        };
    }
}

fn sample_u(u: &[f32], grid: &MacGrid, pos: Vec3) -> f32 {
    let (i, tx) = face_lerp((pos.x - grid.origin.x) / grid.h.x, grid.nx);
    let (j, ty) = cell_lerp((pos.y - grid.origin.y) / grid.h.y - 0.5, grid.ny);
    let (k, tz) = cell_lerp((pos.z - grid.origin.z) / grid.h.z - 0.5, grid.nz);
    let at = |di: usize, dj: usize, dk: usize| u[uidx(grid.nx, grid.ny, i + di, j + dj, k + dk)];
    let c00 = at(0, 0, 0) * (1.0 - tx) + at(1, 0, 0) * tx;
    let c10 = at(0, 1, 0) * (1.0 - tx) + at(1, 1, 0) * tx;
    let c01 = at(0, 0, 1) * (1.0 - tx) + at(1, 0, 1) * tx;
    let c11 = at(0, 1, 1) * (1.0 - tx) + at(1, 1, 1) * tx;
    let c0 = c00 * (1.0 - ty) + c10 * ty;
    let c1 = c01 * (1.0 - ty) + c11 * ty;
    c0 * (1.0 - tz) + c1 * tz
}

fn sample_v(v: &[f32], grid: &MacGrid, pos: Vec3) -> f32 {
    let (i, tx) = cell_lerp((pos.x - grid.origin.x) / grid.h.x - 0.5, grid.nx);
    let (j, ty) = face_lerp((pos.y - grid.origin.y) / grid.h.y, grid.ny);
    let (k, tz) = cell_lerp((pos.z - grid.origin.z) / grid.h.z - 0.5, grid.nz);
    let at = |di: usize, dj: usize, dk: usize| v[vidx(grid.nx, grid.ny, i + di, j + dj, k + dk)];
    let c00 = at(0, 0, 0) * (1.0 - tx) + at(1, 0, 0) * tx;
    let c10 = at(0, 1, 0) * (1.0 - tx) + at(1, 1, 0) * tx;
    let c01 = at(0, 0, 1) * (1.0 - tx) + at(1, 0, 1) * tx;
    let c11 = at(0, 1, 1) * (1.0 - tx) + at(1, 1, 1) * tx;
    let c0 = c00 * (1.0 - ty) + c10 * ty;
    let c1 = c01 * (1.0 - ty) + c11 * ty;
    c0 * (1.0 - tz) + c1 * tz
}

fn sample_w(w: &[f32], grid: &MacGrid, pos: Vec3) -> f32 {
    let (i, tx) = cell_lerp((pos.x - grid.origin.x) / grid.h.x - 0.5, grid.nx);
    let (j, ty) = cell_lerp((pos.y - grid.origin.y) / grid.h.y - 0.5, grid.ny);
    let (k, tz) = face_lerp((pos.z - grid.origin.z) / grid.h.z, grid.nz);
    let at = |di: usize, dj: usize, dk: usize| w[widx(grid.nx, grid.ny, i + di, j + dj, k + dk)];
    let c00 = at(0, 0, 0) * (1.0 - tx) + at(1, 0, 0) * tx;
    let c10 = at(0, 1, 0) * (1.0 - tx) + at(1, 1, 0) * tx;
    let c01 = at(0, 0, 1) * (1.0 - tx) + at(1, 0, 1) * tx;
    let c11 = at(0, 1, 1) * (1.0 - tx) + at(1, 1, 1) * tx;
    let c0 = c00 * (1.0 - ty) + c10 * ty;
    let c1 = c01 * (1.0 - ty) + c11 * ty;
    c0 * (1.0 - tz) + c1 * tz
}

fn sample_velocity_parts(u: &[f32], v: &[f32], w: &[f32], grid: &MacGrid, pos: Vec3) -> Vec3 {
    Vec3::new(
        sample_u(u, grid, pos),
        sample_v(v, grid, pos),
        sample_w(w, grid, pos),
    )
}

fn sample_velocity(grid: &MacGrid, pos: Vec3) -> Vec3 {
    sample_velocity_parts(&grid.u, &grid.v, &grid.w, grid, pos)
}

/// Zero the solid walls: floor always, and the closed top and side walls when
/// the top is not open.
fn apply_boundary(grid: &mut MacGrid, open_top: bool) {
    let (nx, ny, nz) = (grid.nx, grid.ny, grid.nz);
    for k in 0..nz {
        for i in 0..nx {
            grid.v[vidx(grid.nx, grid.ny, i, 0, k)] = 0.0;
        }
    }
    if open_top {
        return;
    }
    for k in 0..nz {
        for j in 0..ny {
            grid.u[uidx(grid.nx, grid.ny, 0, j, k)] = 0.0;
            grid.u[uidx(grid.nx, grid.ny, nx, j, k)] = 0.0;
        }
    }
    for j in 0..ny {
        for i in 0..nx {
            grid.w[widx(grid.nx, grid.ny, i, j, 0)] = 0.0;
            grid.w[widx(grid.nx, grid.ny, i, j, nz)] = 0.0;
        }
    }
    for k in 0..nz {
        for i in 0..nx {
            grid.v[vidx(grid.nx, grid.ny, i, ny, k)] = 0.0;
        }
    }
}

fn apply_gravity(grid: &mut MacGrid, gravity: f32, dt: f32) {
    let delta = gravity * dt;
    if delta == 0.0 {
        return;
    }
    let (nx, ny, nz) = (grid.nx, grid.ny, grid.nz);
    // Add gravity to every v face that touches fluid, including the boundary
    // faces between a fluid cell and air whose P2G weight is zero: otherwise
    // the free surface would look divergent and the projection would cancel
    // part of the free fall.
    for k in 0..nz {
        for i in 0..nx {
            for j in 0..=ny {
                let lower = j > 0 && grid.active[cidx(nx, ny, i, j - 1, k)];
                let upper = j < ny && grid.active[cidx(nx, ny, i, j, k)];
                if lower || upper {
                    grid.v[vidx(nx, ny, i, j, k)] += delta;
                }
            }
        }
    }
}

/// Velocity diffusion between neighbouring fluid faces: a stable convex blend
/// toward the six-face average, scaled by Viscosity.
fn apply_viscosity(grid: &mut MacGrid, viscosity: f32, dt: f32) {
    if viscosity <= 0.0 {
        return;
    }
    let alpha = (viscosity * 8.0 * dt).clamp(0.0, 0.6);
    let (nx, ny, nz) = (grid.nx, grid.ny, grid.nz);
    // u faces
    let mut next = grid.u.clone();
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..=nx {
                let left = i > 0 && grid.active[cidx(grid.nx, grid.ny, i - 1, j, k)];
                let right = i < nx && grid.active[cidx(grid.nx, grid.ny, i, j, k)];
                if !left && !right {
                    continue;
                }
                let index = uidx(grid.nx, grid.ny, i, j, k);
                let current = grid.u[index];
                let mut sum = 0.0;
                sum += if i > 0 && grid.uw[uidx(grid.nx, grid.ny, i - 1, j, k)] > 1e-6 {
                    grid.u[uidx(grid.nx, grid.ny, i - 1, j, k)]
                } else {
                    current
                };
                sum += if i < nx && grid.uw[uidx(grid.nx, grid.ny, i + 1, j, k)] > 1e-6 {
                    grid.u[uidx(grid.nx, grid.ny, i + 1, j, k)]
                } else {
                    current
                };
                sum += if j > 0 && grid.uw[uidx(grid.nx, grid.ny, i, j - 1, k)] > 1e-6 {
                    grid.u[uidx(grid.nx, grid.ny, i, j - 1, k)]
                } else {
                    current
                };
                sum += if j + 1 < ny && grid.uw[uidx(grid.nx, grid.ny, i, j + 1, k)] > 1e-6 {
                    grid.u[uidx(grid.nx, grid.ny, i, j + 1, k)]
                } else {
                    current
                };
                sum += if k > 0 && grid.uw[uidx(grid.nx, grid.ny, i, j, k - 1)] > 1e-6 {
                    grid.u[uidx(grid.nx, grid.ny, i, j, k - 1)]
                } else {
                    current
                };
                sum += if k + 1 < nz && grid.uw[uidx(grid.nx, grid.ny, i, j, k + 1)] > 1e-6 {
                    grid.u[uidx(grid.nx, grid.ny, i, j, k + 1)]
                } else {
                    current
                };
                next[index] = current + alpha * (sum / 6.0 - current);
            }
        }
    }
    grid.u = next;
    // v faces
    let mut next = grid.v.clone();
    for k in 0..nz {
        for j in 0..=ny {
            for i in 0..nx {
                let lower = j > 0 && grid.active[cidx(grid.nx, grid.ny, i, j - 1, k)];
                let upper = j < ny && grid.active[cidx(grid.nx, grid.ny, i, j, k)];
                if !lower && !upper {
                    continue;
                }
                let index = vidx(grid.nx, grid.ny, i, j, k);
                let current = grid.v[index];
                let mut sum = 0.0;
                sum += if j > 0 && grid.vw[vidx(grid.nx, grid.ny, i, j - 1, k)] > 1e-6 {
                    grid.v[vidx(grid.nx, grid.ny, i, j - 1, k)]
                } else {
                    current
                };
                sum += if j < ny && grid.vw[vidx(grid.nx, grid.ny, i, j + 1, k)] > 1e-6 {
                    grid.v[vidx(grid.nx, grid.ny, i, j + 1, k)]
                } else {
                    current
                };
                sum += if i > 0 && grid.vw[vidx(grid.nx, grid.ny, i - 1, j, k)] > 1e-6 {
                    grid.v[vidx(grid.nx, grid.ny, i - 1, j, k)]
                } else {
                    current
                };
                sum += if i + 1 < nx && grid.vw[vidx(grid.nx, grid.ny, i + 1, j, k)] > 1e-6 {
                    grid.v[vidx(grid.nx, grid.ny, i + 1, j, k)]
                } else {
                    current
                };
                sum += if k > 0 && grid.vw[vidx(grid.nx, grid.ny, i, j, k - 1)] > 1e-6 {
                    grid.v[vidx(grid.nx, grid.ny, i, j, k - 1)]
                } else {
                    current
                };
                sum += if k + 1 < nz && grid.vw[vidx(grid.nx, grid.ny, i, j, k + 1)] > 1e-6 {
                    grid.v[vidx(grid.nx, grid.ny, i, j, k + 1)]
                } else {
                    current
                };
                next[index] = current + alpha * (sum / 6.0 - current);
            }
        }
    }
    grid.v = next;
    // w faces
    let mut next = grid.w.clone();
    for k in 0..=nz {
        for j in 0..ny {
            for i in 0..nx {
                let back = k > 0 && grid.active[cidx(grid.nx, grid.ny, i, j, k - 1)];
                let front = k < nz && grid.active[cidx(grid.nx, grid.ny, i, j, k)];
                if !back && !front {
                    continue;
                }
                let index = widx(grid.nx, grid.ny, i, j, k);
                let current = grid.w[index];
                let mut sum = 0.0;
                sum += if k > 0 && grid.ww[widx(grid.nx, grid.ny, i, j, k - 1)] > 1e-6 {
                    grid.w[widx(grid.nx, grid.ny, i, j, k - 1)]
                } else {
                    current
                };
                sum += if k < nz && grid.ww[widx(grid.nx, grid.ny, i, j, k + 1)] > 1e-6 {
                    grid.w[widx(grid.nx, grid.ny, i, j, k + 1)]
                } else {
                    current
                };
                sum += if i > 0 && grid.ww[widx(grid.nx, grid.ny, i - 1, j, k)] > 1e-6 {
                    grid.w[widx(grid.nx, grid.ny, i - 1, j, k)]
                } else {
                    current
                };
                sum += if i + 1 < nx && grid.ww[widx(grid.nx, grid.ny, i + 1, j, k)] > 1e-6 {
                    grid.w[widx(grid.nx, grid.ny, i + 1, j, k)]
                } else {
                    current
                };
                sum += if j > 0 && grid.ww[widx(grid.nx, grid.ny, i, j - 1, k)] > 1e-6 {
                    grid.w[widx(grid.nx, grid.ny, i, j - 1, k)]
                } else {
                    current
                };
                sum += if j + 1 < ny && grid.ww[widx(grid.nx, grid.ny, i, j + 1, k)] > 1e-6 {
                    grid.w[widx(grid.nx, grid.ny, i, j + 1, k)]
                } else {
                    current
                };
                next[index] = current + alpha * (sum / 6.0 - current);
            }
        }
    }
    grid.w = next;
}

/// Velocity at a cell centre, averaged from the two faces per axis.
fn cell_velocity(grid: &MacGrid, i: usize, j: usize, k: usize) -> Vec3 {
    Vec3::new(
        0.5 * (grid.u[uidx(grid.nx, grid.ny, i, j, k)]
            + grid.u[uidx(grid.nx, grid.ny, i + 1, j, k)]),
        0.5 * (grid.v[vidx(grid.nx, grid.ny, i, j, k)]
            + grid.v[vidx(grid.nx, grid.ny, i, j + 1, k)]),
        0.5 * (grid.w[widx(grid.nx, grid.ny, i, j, k)]
            + grid.w[widx(grid.nx, grid.ny, i, j, k + 1)]),
    )
}

/// Add a cell-centred acceleration to the six faces around the cell.
fn add_cell_acceleration(
    grid: &mut MacGrid,
    i: usize,
    j: usize,
    k: usize,
    acceleration: Vec3,
    dt: f32,
) {
    let delta = acceleration * dt * 0.5;
    grid.u[uidx(grid.nx, grid.ny, i, j, k)] += delta.x;
    grid.u[uidx(grid.nx, grid.ny, i + 1, j, k)] += delta.x;
    grid.v[vidx(grid.nx, grid.ny, i, j, k)] += delta.y;
    grid.v[vidx(grid.nx, grid.ny, i, j + 1, k)] += delta.y;
    grid.w[widx(grid.nx, grid.ny, i, j, k)] += delta.z;
    grid.w[widx(grid.nx, grid.ny, i, j, k + 1)] += delta.z;
}

/// Vorticity confinement: force = strength * h * (N x omega), where omega is
/// the curl of the grid velocity and N is the normalised gradient of |omega|.
fn apply_vorticity(grid: &mut MacGrid, strength: f32, dt: f32) {
    if strength <= 0.0 {
        return;
    }
    let (nx, ny, nz) = (grid.nx, grid.ny, grid.nz);
    let cells = grid.cells();
    let plane = nx * ny;
    let mut centres = vec![Vec3::ZERO; cells];
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                centres[cidx(grid.nx, grid.ny, i, j, k)] = cell_velocity(grid, i, j, k);
            }
        }
    }
    let two_hx = 2.0 * grid.h.x;
    let two_hy = 2.0 * grid.h.y;
    let two_hz = 2.0 * grid.h.z;
    let mut omega = vec![Vec3::ZERO; cells];
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let c = cidx(grid.nx, grid.ny, i, j, k);
                let centre = centres[c];
                let xp = if i + 1 < nx { centres[c + 1] } else { centre };
                let xm = if i > 0 { centres[c - 1] } else { centre };
                let yp = if j + 1 < ny { centres[c + nx] } else { centre };
                let ym = if j > 0 { centres[c - nx] } else { centre };
                let zp = if k + 1 < nz {
                    centres[c + plane]
                } else {
                    centre
                };
                let zm = if k > 0 { centres[c - plane] } else { centre };
                omega[c] = Vec3::new(
                    (yp.z - ym.z) / two_hy - (zp.y - zm.y) / two_hz,
                    (zp.x - zm.x) / two_hz - (xp.z - xm.z) / two_hx,
                    (xp.y - xm.y) / two_hx - (yp.x - ym.x) / two_hy,
                );
            }
        }
    }
    let mut magnitude = vec![0.0f32; cells];
    for (slot, value) in magnitude.iter_mut().zip(&omega) {
        *slot = value.length();
    }
    let h_mean = (grid.h.x + grid.h.y + grid.h.z) / 3.0;
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let c = cidx(grid.nx, grid.ny, i, j, k);
                if !grid.active[c] {
                    continue;
                }
                let w = omega[c];
                if w.length_squared() < 1e-10 {
                    continue;
                }
                let at = |di: isize, dj: isize, dk: isize| -> f32 {
                    let ii = i as isize + di;
                    let jj = j as isize + dj;
                    let kk = k as isize + dk;
                    if ii < 0
                        || jj < 0
                        || kk < 0
                        || ii >= nx as isize
                        || jj >= ny as isize
                        || kk >= nz as isize
                    {
                        0.0
                    } else {
                        magnitude[ii as usize + nx * (jj as usize + ny * kk as usize)]
                    }
                };
                let gradient = Vec3::new(
                    (at(1, 0, 0) - at(-1, 0, 0)) / two_hx,
                    (at(0, 1, 0) - at(0, -1, 0)) / two_hy,
                    (at(0, 0, 1) - at(0, 0, -1)) / two_hz,
                );
                if gradient.length_squared() < 1e-10 {
                    continue;
                }
                let normal = gradient.normalize();
                let mut force = normal.cross(w) * (strength * h_mean);
                let length = force.length();
                if length > 60.0 {
                    force *= 60.0 / length;
                }
                add_cell_acceleration(grid, i, j, k, force, dt);
            }
        }
    }
}

/// Continuum surface tension: a curvature force `-sigma * div(n) * n` across
/// the interface, where `n` is the inward normal of the smoothed mass field.
fn apply_surface_tension(grid: &mut MacGrid, tension: f32, dt: f32) {
    if tension <= 0.0 {
        return;
    }
    let (nx, ny, nz) = (grid.nx, grid.ny, grid.nz);
    let cells = grid.cells();
    let plane = nx * ny;
    let mut rho = vec![0.0f32; cells];
    for c in 0..cells {
        if grid.active[c] {
            rho[c] = grid.mass[c];
        }
    }
    for _ in 0..2 {
        let mut next = rho.clone();
        for k in 0..nz {
            for j in 0..ny {
                for i in 0..nx {
                    let c = cidx(grid.nx, grid.ny, i, j, k);
                    if !grid.active[c] {
                        continue;
                    }
                    let xp = if i + 1 < nx { rho[c + 1] } else { rho[c] };
                    let xm = if i > 0 { rho[c - 1] } else { rho[c] };
                    let yp = if j + 1 < ny { rho[c + nx] } else { rho[c] };
                    let ym = if j > 0 { rho[c - nx] } else { rho[c] };
                    let zp = if k + 1 < nz { rho[c + plane] } else { rho[c] };
                    let zm = if k > 0 { rho[c - plane] } else { rho[c] };
                    next[c] = (xp + xm + yp + ym + zp + zm) / 6.0;
                }
            }
        }
        rho = next;
    }
    let two_hx = 2.0 * grid.h.x;
    let two_hy = 2.0 * grid.h.y;
    let two_hz = 2.0 * grid.h.z;
    let mut normals = vec![Vec3::ZERO; cells];
    let mut slope = vec![0.0f32; cells];
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let c = cidx(grid.nx, grid.ny, i, j, k);
                if !grid.active[c] {
                    continue;
                }
                let xp = if i + 1 < nx { rho[c + 1] } else { rho[c] };
                let xm = if i > 0 { rho[c - 1] } else { rho[c] };
                let yp = if j + 1 < ny { rho[c + nx] } else { rho[c] };
                let ym = if j > 0 { rho[c - nx] } else { rho[c] };
                let zp = if k + 1 < nz { rho[c + plane] } else { rho[c] };
                let zm = if k > 0 { rho[c - plane] } else { rho[c] };
                let gradient =
                    Vec3::new((xp - xm) / two_hx, (yp - ym) / two_hy, (zp - zm) / two_hz);
                let length = gradient.length();
                slope[c] = length;
                if length > 1e-6 {
                    normals[c] = gradient / length;
                }
            }
        }
    }
    let h_min = grid.h.min_element();
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let c = cidx(grid.nx, grid.ny, i, j, k);
                if !grid.active[c] {
                    continue;
                }
                let n = normals[c];
                if n == Vec3::ZERO {
                    continue;
                }
                let surface = (slope[c] * h_min * 4.0).clamp(0.0, 1.0);
                if surface < 0.02 {
                    continue;
                }
                let xp = if i + 1 < nx { normals[c + 1] } else { n };
                let xm = if i > 0 { normals[c - 1] } else { n };
                let yp = if j + 1 < ny { normals[c + nx] } else { n };
                let ym = if j > 0 { normals[c - nx] } else { n };
                let zp = if k + 1 < nz { normals[c + plane] } else { n };
                let zm = if k > 0 { normals[c - plane] } else { n };
                let divergence =
                    (xp.x - xm.x) / two_hx + (yp.y - ym.y) / two_hy + (zp.z - zm.z) / two_hz;
                let mut force = n * (-tension * divergence * surface * 4.0);
                let length = force.length();
                if length > 40.0 {
                    force *= 40.0 / length;
                }
                add_cell_acceleration(grid, i, j, k, force, dt);
            }
        }
    }
}

fn divergence_at(grid: &MacGrid, i: usize, j: usize, k: usize) -> f32 {
    let du = (grid.u[uidx(grid.nx, grid.ny, i + 1, j, k)]
        - grid.u[uidx(grid.nx, grid.ny, i, j, k)])
        / grid.h.x;
    let dv = (grid.v[vidx(grid.nx, grid.ny, i, j + 1, k)]
        - grid.v[vidx(grid.nx, grid.ny, i, j, k)])
        / grid.h.y;
    let dw = (grid.w[widx(grid.nx, grid.ny, i, j, k + 1)]
        - grid.w[widx(grid.nx, grid.ny, i, j, k)])
        / grid.h.z;
    du + dv + dw
}

/// Pressure projection: solve `laplace(p) = div(u)` with Jacobi iterations on
/// the fluid cells, then subtract the pressure gradient. Air cells have p = 0;
/// closed walls mirror the cell pressure; open boundaries have p = 0.
fn project(grid: &mut MacGrid, open_top: bool) -> (f32, f32) {
    let (nx, ny, nz) = (grid.nx, grid.ny, grid.nz);
    let cells = grid.cells();
    let plane = nx * ny;
    let active: Vec<usize> = (0..cells).filter(|c| grid.active[*c]).collect();
    if active.is_empty() {
        return (0.0, 0.0);
    }
    let mut div = vec![0.0f32; cells];
    let mut max_before = 0.0f32;
    for &c in &active {
        let (i, j, k) = grid.cell_xyz(c);
        let value = divergence_at(grid, i, j, k);
        div[c] = value;
        max_before = max_before.max(value.abs());
    }
    let hx2 = 1.0 / (grid.h.x * grid.h.x);
    let hy2 = 1.0 / (grid.h.y * grid.h.y);
    let hz2 = 1.0 / (grid.h.z * grid.h.z);
    let inv_diag = 1.0 / (2.0 * (hx2 + hy2 + hz2));
    let mut p = vec![0.0f32; cells];
    let mut next = vec![0.0f32; cells];
    let iterations = (grid.max_cell() * 2).clamp(20, 60);
    for _ in 0..iterations {
        for &c in &active {
            let (i, j, k) = grid.cell_xyz(c);
            let own = p[c];
            let pxp = if i + 1 < nx {
                p[c + 1]
            } else if open_top {
                0.0
            } else {
                own
            };
            let pxm = if i > 0 {
                p[c - 1]
            } else if open_top {
                0.0
            } else {
                own
            };
            let pyp = if j + 1 < ny {
                p[c + nx]
            } else if open_top {
                0.0
            } else {
                own
            };
            let pym = if j > 0 { p[c - nx] } else { own };
            let pzp = if k + 1 < nz {
                p[c + plane]
            } else if open_top {
                0.0
            } else {
                own
            };
            let pzm = if k > 0 {
                p[c - plane]
            } else if open_top {
                0.0
            } else {
                own
            };
            let sum = (pxp + pxm) * hx2 + (pyp + pym) * hy2 + (pzp + pzm) * hz2;
            next[c] = (sum - div[c]) * inv_diag;
        }
        std::mem::swap(&mut p, &mut next);
    }
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..=nx {
                let left = if i == 0 {
                    if open_top {
                        0.0
                    } else {
                        p[cidx(grid.nx, grid.ny, 0, j, k)]
                    }
                } else {
                    p[cidx(grid.nx, grid.ny, i - 1, j, k)]
                };
                let right = if i == nx {
                    if open_top {
                        0.0
                    } else {
                        p[cidx(grid.nx, grid.ny, nx - 1, j, k)]
                    }
                } else {
                    p[cidx(grid.nx, grid.ny, i, j, k)]
                };
                grid.u[uidx(grid.nx, grid.ny, i, j, k)] -= (right - left) / grid.h.x;
            }
        }
    }
    for k in 0..nz {
        for j in 0..=ny {
            for i in 0..nx {
                let lower = if j == 0 {
                    p[cidx(grid.nx, grid.ny, i, 0, k)]
                } else {
                    p[cidx(grid.nx, grid.ny, i, j - 1, k)]
                };
                let upper = if j == ny {
                    if open_top {
                        0.0
                    } else {
                        p[cidx(grid.nx, grid.ny, i, ny - 1, k)]
                    }
                } else {
                    p[cidx(grid.nx, grid.ny, i, j, k)]
                };
                grid.v[vidx(grid.nx, grid.ny, i, j, k)] -= (upper - lower) / grid.h.y;
            }
        }
    }
    for k in 0..=nz {
        for j in 0..ny {
            for i in 0..nx {
                let back = if k == 0 {
                    if open_top {
                        0.0
                    } else {
                        p[cidx(grid.nx, grid.ny, i, j, 0)]
                    }
                } else {
                    p[cidx(grid.nx, grid.ny, i, j, k - 1)]
                };
                let front = if k == nz {
                    if open_top {
                        0.0
                    } else {
                        p[cidx(grid.nx, grid.ny, i, j, nz - 1)]
                    }
                } else {
                    p[cidx(grid.nx, grid.ny, i, j, k)]
                };
                grid.w[widx(grid.nx, grid.ny, i, j, k)] -= (front - back) / grid.h.z;
            }
        }
    }
    let mut max_after = 0.0f32;
    for &c in &active {
        let (i, j, k) = grid.cell_xyz(c);
        max_after = max_after.max(divergence_at(grid, i, j, k).abs());
    }
    (max_before, max_after)
}

/// Grid-to-particle: blend the FLIP velocity increment with the PIC grid
/// velocity, advect with an RK2 step through the projected field, and resolve
/// the container walls or remove particles that leave an open domain.
fn g2p(
    config: &FlipConfig,
    grid: &MacGrid,
    old_u: &[f32],
    old_v: &[f32],
    old_w: &[f32],
    state: &mut FlipState,
    dt: f32,
) {
    let margin = collision_margin(config);
    let half_x = config.container.x * 0.5;
    let half_z = config.container.z * 0.5;
    let height = config.container.y;
    let count = state.positions.len();
    let mut keep = 0usize;
    for index in 0..count {
        let position = state.positions[index];
        let old_particle = state.velocities[index];
        let grid_new = sample_velocity(grid, position);
        let grid_old = sample_velocity_parts(old_u, old_v, old_w, grid, position);
        let increment = old_particle + (grid_new - grid_old);
        let mut velocity = increment * config.flip_ratio + grid_new * (1.0 - config.flip_ratio);
        let mut next = position + velocity * dt;
        if config.open_top {
            let outside = next.x < -half_x - 1e-4
                || next.x > half_x + 1e-4
                || next.z < -half_z - 1e-4
                || next.z > half_z + 1e-4
                || next.y < -1e-4
                || next.y > height + 1e-4;
            if outside {
                continue;
            }
            if next.y < margin && velocity.y < 0.0 {
                velocity.y = 0.0;
            }
            next.y = next.y.max(margin);
        } else {
            if next.x < -half_x + margin {
                next.x = -half_x + margin;
                if velocity.x < 0.0 {
                    velocity.x = 0.0;
                }
            }
            if next.x > half_x - margin {
                next.x = half_x - margin;
                if velocity.x > 0.0 {
                    velocity.x = 0.0;
                }
            }
            if next.z < -half_z + margin {
                next.z = -half_z + margin;
                if velocity.z < 0.0 {
                    velocity.z = 0.0;
                }
            }
            if next.z > half_z - margin {
                next.z = half_z - margin;
                if velocity.z > 0.0 {
                    velocity.z = 0.0;
                }
            }
            if next.y < margin {
                next.y = margin;
                if velocity.y < 0.0 {
                    velocity.y = 0.0;
                }
            }
            if next.y > height - margin {
                next.y = height - margin;
                if velocity.y > 0.0 {
                    velocity.y = 0.0;
                }
            }
        }
        state.positions[keep] = next;
        state.velocities[keep] = velocity;
        state.foam[keep] = state.foam[index];
        state.spray[keep] = state.spray[index];
        state.bubble[keep] = state.bubble[index];
        state.age[keep] = state.age[index];
        keep += 1;
    }
    state.positions.truncate(keep);
    state.velocities.truncate(keep);
    state.foam.truncate(keep);
    state.spray.truncate(keep);
    state.bubble.truncate(keep);
    state.age.truncate(keep);
}

// ---- stepping -----------------------------------------------------------------------

/// Keep the emitter region filled at the target separation: visit the emitter
/// samples in a rotating order and add a particle wherever none is close.
fn reseed(config: &FlipConfig, emitter: &[EmitterSample], state: &mut FlipState, substep: u32) {
    if emitter.is_empty() || state.positions.len() >= MAX_PARTICLES {
        return;
    }
    let sep = config.separation;
    let mut hash: HashMap<(i32, i32, i32), Vec<u32>> = HashMap::new();
    for (index, position) in state.positions.iter().enumerate() {
        hash.entry(cell_key(*position, sep))
            .or_default()
            .push(index as u32);
    }
    let margin = collision_margin(config);
    let len = emitter.len();
    let offset = ((state.frame.max(0) as usize)
        .wrapping_mul(17)
        .wrapping_add((substep as usize).wrapping_mul(7))
        .wrapping_mul(INJECT_PER_SUBSTEP))
        % len;
    let mut added = 0usize;
    for step in 0..len {
        if added >= INJECT_PER_SUBSTEP || state.positions.len() >= MAX_PARTICLES {
            break;
        }
        let sample_index = (offset + step) % len;
        let sample = emitter[sample_index];
        let seed = config
            .seed
            .wrapping_add((state.frame.max(0) as u32).wrapping_mul(0x9e37_79b9))
            .wrapping_add(substep.wrapping_mul(0x85eb_ca6b))
            .wrapping_add((sample_index as u32).wrapping_mul(0xc2b2_ae35));
        let jitter = Vec3::new(
            hash01(sample_index as u32, seed ^ 0x0000_1111) - 0.5,
            hash01(sample_index as u32, seed ^ 0x0000_2222) - 0.5,
            hash01(sample_index as u32, seed ^ 0x0000_3333) - 0.5,
        ) * sep
            * 0.25;
        let mut candidate = sample.position + jitter;
        clamp_position(&mut candidate, config.container, margin);
        let key = cell_key(candidate, sep);
        let mut occupied = false;
        'search: for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if let Some(list) = hash.get(&(key.0 + dx, key.1 + dy, key.2 + dz)) {
                        for &other in list {
                            if state.positions[other as usize].distance(candidate) < sep * 0.8 {
                                occupied = true;
                                break 'search;
                            }
                        }
                    }
                }
            }
        }
        if occupied {
            continue;
        }
        let index = state.positions.len() as u32;
        state.positions.push(candidate);
        state.velocities.push(sample.velocity);
        state.foam.push(0.0);
        state.spray.push(0.0);
        state.bubble.push(0.0);
        state.age.push(0.0);
        hash.entry(key).or_default().push(index);
        added += 1;
    }
}

/// Whitewater pass: foam gathers on fast, compressed surface fluid, spray on
/// fast isolated particles and bubbles on slow particles with fluid above.
fn update_whitewater(config: &FlipConfig, state: &mut FlipState) {
    let count = state.positions.len();
    if count == 0 {
        return;
    }
    let sep = config.separation;
    let radius = sep * 1.35;
    let radius_sq = radius * radius;
    let mut hash: HashMap<(i32, i32, i32), Vec<u32>> = HashMap::new();
    for (index, position) in state.positions.iter().enumerate() {
        hash.entry(cell_key(*position, radius))
            .or_default()
            .push(index as u32);
    }
    for index in 0..count {
        let position = state.positions[index];
        let key = cell_key(position, radius);
        let mut neighbours = 0usize;
        let mut above = 0usize;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let Some(list) = hash.get(&(key.0 + dx, key.1 + dy, key.2 + dz)) else {
                        continue;
                    };
                    for &other in list {
                        let other = other as usize;
                        if other == index {
                            continue;
                        }
                        let other_position = state.positions[other];
                        if (other_position - position).length_squared() >= radius_sq {
                            continue;
                        }
                        neighbours += 1;
                        if other_position.y > position.y + sep * 0.4 {
                            above += 1;
                        }
                    }
                }
            }
        }
        let speed = state.velocities[index].length();
        let surface = (1.0 - neighbours as f32 / 14.0).clamp(0.15, 1.0);
        let spray_target = if speed > 1.4 && neighbours <= 6 {
            ((speed - 1.4) / 2.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let foam_target = if speed > 0.8 && neighbours <= 9 {
            ((speed - 0.8) / 2.2).clamp(0.0, 1.0) * surface
        } else {
            0.0
        };
        let bubble_target = if speed < 1.2 && above >= 2 { 0.55 } else { 0.0 };
        state.spray[index] = (state.spray[index] * 0.90).max(spray_target);
        state.foam[index] = (state.foam[index] * 0.93).max(foam_target);
        state.bubble[index] = (state.bubble[index] * 0.90).max(bubble_target);
    }
}

fn substep(
    config: &FlipConfig,
    emitter: &[EmitterSample],
    state: &mut FlipState,
    dt: f32,
    substep: u32,
) {
    if config.reseed {
        reseed(config, emitter, state, substep);
    }
    if state.positions.is_empty() {
        return;
    }
    let mut grid = MacGrid::new(config);
    p2g(&mut grid, &state.positions, &state.velocities);
    apply_boundary(&mut grid, config.open_top);
    // The old grid velocity is the P2G field before forces and projection; the
    // FLIP increment is the change from this field to the projected one.
    let old_u = grid.u.clone();
    let old_v = grid.v.clone();
    let old_w = grid.w.clone();
    apply_gravity(&mut grid, config.gravity, dt);
    apply_viscosity(&mut grid, config.viscosity, dt);
    apply_vorticity(&mut grid, config.vorticity, dt);
    apply_surface_tension(&mut grid, config.surface_tension, dt);
    apply_boundary(&mut grid, config.open_top);
    let (_, max_after) = project(&mut grid, config.open_top);
    apply_boundary(&mut grid, config.open_top);
    state.max_divergence = max_after;
    g2p(config, &grid, &old_u, &old_v, &old_w, state, dt);
}

fn step_frame(config: &FlipConfig, emitter: &[EmitterSample], state: &mut FlipState) {
    let substeps = config.substeps.max(1);
    let dt = 1.0 / (config.fps.max(1.0) * substeps as f32);
    for step in 0..substeps {
        substep(config, emitter, state, dt, step as u32);
    }
    let frame_dt = 1.0 / config.fps.max(1.0);
    for age in &mut state.age {
        *age += frame_dt;
    }
    update_whitewater(config, state);
    state.frame += 1;
}

/// External body acceleration for [`ocean_step_frame`], evaluated at the free
/// surface. Arguments are the world position of a surface cell centre and the
/// simulation time in seconds; the return value is an acceleration in m/s^2.
pub type SurfaceForce<'a> = &'a dyn Fn(Vec3, f32) -> Vec3;

/// Add an external acceleration to the faces of every fluid cell that touches
/// the free surface (a fluid cell with no fluid directly above it). The wave
/// maker and wind drag of the Ocean Surface node enter the solver here, so the
/// pressure projection turns them into real water motion.
fn apply_surface_force(grid: &mut MacGrid, force: SurfaceForce<'_>, time: f32, dt: f32) {
    if dt <= 0.0 {
        return;
    }
    let (nx, ny, nz) = (grid.nx, grid.ny, grid.nz);
    let cells = nx * ny * nz;
    let mut accel = vec![Vec3::ZERO; cells];
    let mut any = false;
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let cell = cidx(nx, ny, i, j, k);
                if !grid.active[cell] {
                    continue;
                }
                let open_above = j + 1 >= ny || !grid.active[cidx(nx, ny, i, j + 1, k)];
                if !open_above {
                    continue;
                }
                let centre = grid.origin
                    + Vec3::new(
                        (i as f32 + 0.5) * grid.h.x,
                        (j as f32 + 0.5) * grid.h.y,
                        (k as f32 + 0.5) * grid.h.z,
                    );
                let value = force(centre, time) * dt;
                if value.is_finite() {
                    accel[cell] = value;
                    any = true;
                }
            }
        }
    }
    if !any {
        return;
    }
    let at = |i: usize, j: usize, k: usize| accel[cidx(nx, ny, i, j, k)];
    // u faces: average the two cells beside the face.
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..=nx {
                let left = i > 0 && grid.active[cidx(nx, ny, i - 1, j, k)];
                let right = i < nx && grid.active[cidx(nx, ny, i, j, k)];
                if !left && !right {
                    continue;
                }
                let a = if left { at(i - 1, j, k) } else { Vec3::ZERO };
                let b = if right { at(i, j, k) } else { Vec3::ZERO };
                grid.u[uidx(nx, ny, i, j, k)] += 0.5 * (a.x + b.x);
            }
        }
    }
    // v faces: average the cell below and the cell above the face.
    for k in 0..nz {
        for j in 0..=ny {
            for i in 0..nx {
                let lower = j > 0 && grid.active[cidx(nx, ny, i, j - 1, k)];
                let upper = j < ny && grid.active[cidx(nx, ny, i, j, k)];
                if !lower && !upper {
                    continue;
                }
                let a = if lower { at(i, j - 1, k) } else { Vec3::ZERO };
                let b = if upper { at(i, j, k) } else { Vec3::ZERO };
                grid.v[vidx(nx, ny, i, j, k)] += 0.5 * (a.y + b.y);
            }
        }
    }
    // w faces.
    for k in 0..=nz {
        for j in 0..ny {
            for i in 0..nx {
                let back = k > 0 && grid.active[cidx(nx, ny, i, j, k - 1)];
                let front = k < nz && grid.active[cidx(nx, ny, i, j, k)];
                if !back && !front {
                    continue;
                }
                let a = if back { at(i, j, k - 1) } else { Vec3::ZERO };
                let b = if front { at(i, j, k) } else { Vec3::ZERO };
                grid.w[widx(nx, ny, i, j, k)] += 0.5 * (a.z + b.z);
            }
        }
    }
}

/// One frame of the FLIP pressure solve over an existing particle state, with
/// an external force on the free surface and no emitter or reseeding. The
/// Ocean Surface node fills a tank with particles, gives them the orbital
/// velocity of its wave spectrum and calls this for every frame: the surface
/// it then meshes is the simulated water, not a heightfield copy of the
/// spectrum. The top boundary is closed, so the water stays in the tank.
///
pub fn ocean_step_frame(
    config: &FlipConfig,
    state: &mut FlipState,
    time: f32,
    force: SurfaceForce<'_>,
    sponge: f32,
) {
    if state.positions.is_empty() {
        state.frame += 1;
        return;
    }
    let substeps = config.substeps.max(1);
    let dt = 1.0 / (config.fps.max(1.0) * substeps as f32);
    for step in 0..substeps {
        if state.positions.is_empty() {
            break;
        }
        let mut grid = MacGrid::new(config);
        p2g(&mut grid, &state.positions, &state.velocities);
        apply_boundary(&mut grid, false);
        let old_u = grid.u.clone();
        let old_v = grid.v.clone();
        let old_w = grid.w.clone();
        apply_gravity(&mut grid, config.gravity, dt);
        apply_surface_force(&mut grid, force, time + step as f32 * dt, dt);
        apply_viscosity(&mut grid, config.viscosity, dt);
        apply_vorticity(&mut grid, config.vorticity, dt);
        apply_surface_tension(&mut grid, config.surface_tension, dt);
        apply_boundary(&mut grid, false);
        let (_, max_after) = project(&mut grid, false);
        apply_boundary(&mut grid, false);
        state.max_divergence = max_after;
        g2p(config, &grid, &old_u, &old_v, &old_w, state, dt);
        apply_sponge(state, config.container, sponge);
    }
    let frame_dt = 1.0 / config.fps.max(1.0);
    for age in &mut state.age {
        *age += frame_dt;
    }
    state.frame += 1;
}

/// Absorbing layer along the four vertical tank walls of [`ocean_step_frame`].
/// Inside a band of width `sponge * min(half_x, half_z)` the particle velocity
/// is scaled down by a quadratic ramp: full speed at the inner edge, a small
/// fraction near the wall. Waves that enter the band lose their energy before
/// they reach the wall, so they do not bounce back into the tank.
fn apply_sponge(state: &mut FlipState, container: Vec3, sponge: f32) {
    if sponge <= 0.0 || state.positions.is_empty() {
        return;
    }
    let half_x = container.x * 0.5;
    let half_z = container.z * 0.5;
    let band = sponge * half_x.min(half_z);
    if band <= 1e-4 {
        return;
    }
    for (position, velocity) in state.positions.iter().zip(state.velocities.iter_mut()) {
        let dx = (half_x - position.x.abs()).max(0.0);
        let dz = (half_z - position.z.abs()).max(0.0);
        let depth = dx.min(dz);
        if depth < band {
            let ramp = 1.0 - depth / band;
            let keep = 1.0 - 0.8 * ramp * ramp;
            *velocity *= keep;
        }
    }
}

fn initial_state(config: &FlipConfig, emitter: &[EmitterSample]) -> FlipState {
    let count = emitter.len();
    let margin = collision_margin(config);
    let mut positions = Vec::with_capacity(count);
    let mut velocities = Vec::with_capacity(count);
    for sample in emitter {
        let mut position = sample.position;
        clamp_position(&mut position, config.container, margin);
        positions.push(position);
        velocities.push(sample.velocity);
    }
    FlipState {
        frame: config.start_frame.max(1),
        container: config.container,
        separation: config.separation,
        positions,
        velocities,
        foam: vec![0.0; count],
        spray: vec![0.0; count],
        bubble: vec![0.0; count],
        age: vec![0.0; count],
        max_divergence: 0.0,
    }
}

// ---- cache --------------------------------------------------------------------------

/// `<directory>/flip.0001.bgeo.sc`.
pub fn state_path(directory: &str, frame: i32) -> PathBuf {
    Path::new(directory).join(format!("flip.{frame:04}.bgeo.sc"))
}

fn state_geometry(state: &FlipState) -> Geometry {
    let count = state.positions.len();
    let points = count.max(1);
    let mut out = Geometry::with_capacity(points, 1);
    for index in 0..count {
        let speed = state.velocities[index].length();
        out.add_point(
            state.positions[index],
            Vec3::Y,
            water_colour(speed),
            state.separation * 0.55,
        );
    }
    if count == 0 {
        out.add_point(
            Vec3::ZERO,
            Vec3::Y,
            water_colour(0.0),
            state.separation * 0.55,
        );
    }
    // The existing bgeo writer needs one polygon. The dummy triangle is
    // ignored when the particles are read back.
    let a = 0u32;
    let b = if points > 1 { 1 } else { 0 };
    let c = if points > 2 { 2 } else { 0 };
    out.add_tri(a, b, c);
    let mut velocities = state.velocities.clone();
    let mut foam = state.foam.clone();
    let mut spray = state.spray.clone();
    let mut bubble = state.bubble.clone();
    let mut age = state.age.clone();
    if count == 0 {
        velocities.push(Vec3::ZERO);
        foam.push(0.0);
        spray.push(0.0);
        bubble.push(0.0);
        age.push(0.0);
    }
    out.attributes.vectors.insert("v".to_string(), velocities);
    out.attributes.floats.insert("foam".to_string(), foam);
    out.attributes.floats.insert("spray".to_string(), spray);
    out.attributes.floats.insert("bubble".to_string(), bubble);
    out.attributes.floats.insert("age".to_string(), age);
    out.detail_attributes
        .floats
        .insert("flip_cache".to_string(), vec![1.0]);
    out.detail_attributes
        .floats
        .insert("flip_frame".to_string(), vec![state.frame as f32]);
    out.detail_attributes
        .floats
        .insert("flip_separation".to_string(), vec![state.separation]);
    out.detail_attributes
        .floats
        .insert("flip_particles".to_string(), vec![count as f32]);
    out.detail_attributes.floats.insert(
        "flip_max_divergence".to_string(),
        vec![state.max_divergence],
    );
    out.detail_attributes
        .vectors
        .insert("flip_container".to_string(), vec![state.container]);
    out
}

fn state_from_geometry(geometry: &Geometry) -> Result<FlipState, String> {
    let detail_float = |name: &str| -> Option<f32> {
        geometry
            .detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first())
            .copied()
    };
    let Some(frame) = detail_float("flip_frame") else {
        return Err("not a FLIP Solve cache file (missing flip_frame header)".to_string());
    };
    let container = geometry
        .detail_attributes
        .vectors
        .get("flip_container")
        .and_then(|values| values.first())
        .copied()
        .ok_or_else(|| "not a FLIP Solve cache file (missing flip_container header)".to_string())?;
    let separation = detail_float("flip_separation")
        .filter(|value| value.is_finite() && *value > 0.0)
        .ok_or_else(|| "the cache file has no valid flip_separation header".to_string())?;
    if !container.is_finite() || container.min_element() <= 0.0 || !frame.is_finite() || frame < 0.0
    {
        return Err("the cache header has invalid values".to_string());
    }
    let available = geometry.point_count();
    let count = detail_float("flip_particles")
        .filter(|value| value.is_finite() && *value >= 0.0)
        .map(|value| value.round() as usize)
        .unwrap_or(available);
    if count > available {
        return Err(format!(
            "the cache header lists {count} particles but the file has only {available} points"
        ));
    }
    let column = |name: &str| -> Result<Vec<f32>, String> {
        match geometry.attributes.floats.get(name) {
            Some(values) if values.len() >= count => Ok(values[..count].to_vec()),
            Some(values) => Err(format!(
                "attribute {name} has {} values for {count} particles",
                values.len()
            )),
            None => Ok(vec![0.0; count]),
        }
    };
    let velocities = match geometry.attributes.vectors.get("v") {
        Some(values) if values.len() >= count => values[..count].to_vec(),
        Some(values) => {
            return Err(format!(
                "attribute v has {} values for {count} particles",
                values.len()
            ));
        }
        None => vec![Vec3::ZERO; count],
    };
    let positions = geometry.positions[..count].to_vec();
    if positions.iter().any(|value| !value.is_finite())
        || velocities.iter().any(|value| !value.is_finite())
    {
        return Err("the cache holds a non-finite particle position or velocity".to_string());
    }
    let foam = column("foam")?;
    let spray = column("spray")?;
    let bubble = column("bubble")?;
    let age = column("age")?;
    Ok(FlipState {
        frame: frame.round() as i32,
        container,
        separation,
        positions,
        velocities,
        foam,
        spray,
        bubble,
        age,
        max_divergence: detail_float("flip_max_divergence").unwrap_or(0.0),
    })
}

pub fn save_state(directory: &str, state: &FlipState) -> Result<(), String> {
    if directory.trim().is_empty() {
        return Err("FLIP Solve has no cache path; set one or turn Write off".to_string());
    }
    let path = state_path(directory, state.frame);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("FLIP Solve could not make {}: {error}", parent.display()))?;
    }
    let geometry = state_geometry(state);
    let bytes = crate::bgeo::encode(&geometry, true)
        .map_err(|error| format!("FLIP Solve could not encode frame {}: {error}", state.frame))?;
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| format!("flip.{:04}.bgeo.sc", state.frame));
    let temp = path.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    std::fs::write(&temp, &bytes).map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        format!("FLIP Solve could not write {}: {error}", path.display())
    })?;
    std::fs::rename(&temp, &path).map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        format!("FLIP Solve could not write {}: {error}", path.display())
    })
}

pub fn load_state(directory: &str, frame: i32) -> Result<FlipState, String> {
    if directory.trim().is_empty() {
        return Err("FLIP Solve has no cache path; set one or turn Read off".to_string());
    }
    let path = state_path(directory, frame);
    let bytes = std::fs::read(&path).map_err(|error| {
        format!(
            "FLIP Solve could not read cache frame {frame} at {}: {error}. Bake the frame with Write on, or turn Read off.",
            path.display()
        )
    })?;
    let geometry = crate::bgeo::decode(&bytes, true).map_err(|error| {
        format!(
            "FLIP Solve found a damaged cache file {}: {error}. Delete it or bake the frame again.",
            path.display()
        )
    })?;
    state_from_geometry(&geometry).map_err(|error| {
        format!(
            "FLIP Solve found a damaged cache file {}: {error}. Delete it or bake the frame again.",
            path.display()
        )
    })
}

/// The newest saved state at or before `frame`.
pub fn latest_state(directory: &str, frame: i32) -> Option<(i32, FlipState)> {
    for candidate in (1..=frame).rev() {
        if state_path(directory, candidate).exists()
            && let Ok(state) = load_state(directory, candidate)
        {
            return Some((candidate, state));
        }
    }
    None
}

fn cached_matches(state: &FlipState, config: &FlipConfig) -> bool {
    (state.container - config.container).length() < 1e-3
        && (state.separation - config.separation).abs() < 1e-4
}

/// Simulate from the start frame to `target` (clamped to the frame range).
/// Read on plays a cached target frame back, or resumes from the newest
/// earlier cached frame; Write on saves every frame it steps.
pub fn cook(
    config: &FlipConfig,
    emitter: Option<&Geometry>,
    target: f32,
    cache: &str,
    write: bool,
    read: bool,
) -> Result<FlipCook, String> {
    if (write || read) && cache.trim().is_empty() {
        return Err(
            "FLIP Solve has no cache path; set one, or turn Write and Read off".to_string(),
        );
    }
    let start = config.start_frame.max(1);
    let end = config.end_frame.max(start);
    let target_frame = (target.round() as i32).clamp(start, end);
    if read && state_path(cache, target_frame).exists() {
        let state = load_state(cache, target_frame)?;
        return Ok(FlipCook {
            state,
            resumed_from: Some(target_frame),
            from_cache: true,
            stepped: 0,
        });
    }
    let lattice = emitter_lattice(config, emitter);
    let mut resumed_from: Option<i32> = None;
    let mut state = if read {
        match latest_state(cache, target_frame) {
            Some((frame, state)) if cached_matches(&state, config) && frame <= target_frame => {
                resumed_from = Some(frame);
                state
            }
            _ => initial_state(config, &lattice),
        }
    } else {
        initial_state(config, &lattice)
    };
    if state.frame > target_frame || state.frame < start {
        state = initial_state(config, &lattice);
        resumed_from = None;
    }
    let mut stepped = 0;
    if write && resumed_from.is_none() {
        save_state(cache, &state)?;
    }
    while state.frame < target_frame {
        step_frame(config, &lattice, &mut state);
        stepped += 1;
        if write {
            save_state(cache, &state)?;
        }
    }
    Ok(FlipCook {
        state,
        resumed_from,
        from_cache: false,
        stepped,
    })
}

/// Bake every frame in the solver frame range to the cache directory.
pub fn bake(
    config: &FlipConfig,
    emitter: Option<&Geometry>,
    directory: &str,
) -> Result<Vec<i32>, String> {
    if directory.trim().is_empty() {
        return Err("FLIP Solve bake needs a cache path".to_string());
    }
    let lattice = emitter_lattice(config, emitter);
    let start = config.start_frame.max(1);
    let end = config.end_frame.max(start);
    let mut state = initial_state(config, &lattice);
    state.frame = start;
    save_state(directory, &state)?;
    let mut frames = vec![start];
    while state.frame < end {
        step_frame(config, &lattice, &mut state);
        save_state(directory, &state)?;
        frames.push(state.frame);
    }
    Ok(frames)
}

// ---- geometry -----------------------------------------------------------------------

/// FLIP node evaluation: step the solver and return the particle geometry.
pub fn solve_geometry(input: Option<&Geometry>, p: &Values) -> Geometry {
    clear_last_error();
    let config = FlipConfig::from_values(p);
    let target = p.f(F_FRAME);
    let cache = p.string(F_CACHE);
    let write = p.bv(F_WRITE);
    let read = p.bv(F_READ);
    match cook(&config, input, target, cache, write, read) {
        Ok(result) => particle_geometry(&config, &result),
        Err(error) => {
            record_error(&error);
            let mut out = Geometry::new();
            out.detail_attributes
                .strings
                .insert("flip_error".to_string(), vec![error]);
            out
        }
    }
}

fn particle_geometry(config: &FlipConfig, result: &FlipCook) -> Geometry {
    let state = &result.state;
    let count = state.positions.len();
    let mut out = Geometry::with_capacity(count, 0);
    let mut speeds = Vec::with_capacity(count);
    let mut whitewater = Vec::with_capacity(count);
    let mut velocities = Vec::with_capacity(count);
    for index in 0..count {
        let velocity = state.velocities[index];
        let speed = velocity.length();
        out.add_point(
            state.positions[index],
            Vec3::Y,
            water_colour(speed),
            state.separation * 0.55,
        );
        velocities.push(velocity);
        speeds.push(speed);
        whitewater.push(
            state.foam[index]
                .max(state.spray[index])
                .max(state.bubble[index]),
        );
    }
    out.attributes.vectors.insert("v".to_string(), velocities);
    out.attributes.floats.insert("speed".to_string(), speeds);
    out.attributes
        .floats
        .insert("foam".to_string(), state.foam.clone());
    out.attributes
        .floats
        .insert("spray".to_string(), state.spray.clone());
    out.attributes
        .floats
        .insert("bubble".to_string(), state.bubble.clone());
    out.attributes
        .floats
        .insert("whitewater".to_string(), whitewater);
    out.attributes
        .floats
        .insert("age".to_string(), state.age.clone());
    let (foam_count, spray_count, bubble_count) = state.whitewater_counts();
    let detail = &mut out.detail_attributes.floats;
    detail.insert("flip_frame".to_string(), vec![state.frame as f32]);
    detail.insert("flip_particles".to_string(), vec![count as f32]);
    detail.insert(
        "flip_resumed".to_string(),
        vec![
            result
                .resumed_from
                .map(|frame| frame as f32)
                .unwrap_or(-1.0),
        ],
    );
    detail.insert(
        "flip_from_cache".to_string(),
        vec![if result.from_cache { 1.0 } else { 0.0 }],
    );
    detail.insert("flip_stepped".to_string(), vec![result.stepped as f32]);
    detail.insert("flip_separation".to_string(), vec![state.separation]);
    detail.insert("flip_viscosity".to_string(), vec![config.viscosity]);
    detail.insert(
        "flip_surface_tension".to_string(),
        vec![config.surface_tension],
    );
    detail.insert("flip_vorticity".to_string(), vec![config.vorticity]);
    detail.insert("flip_flip_ratio".to_string(), vec![config.flip_ratio]);
    detail.insert("flip_foam_count".to_string(), vec![foam_count as f32]);
    detail.insert("flip_spray_count".to_string(), vec![spray_count as f32]);
    detail.insert("flip_bubble_count".to_string(), vec![bubble_count as f32]);
    detail.insert("flip_divergence".to_string(), vec![state.max_divergence]);
    out
}

/// Append a small octahedron (eight triangles, six unshared points).
fn add_octahedron(out: &mut Geometry, center: Vec3, size: f32, colour: Vec3) {
    let base = out.point_count() as u32;
    for direction in [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ] {
        out.add_point(center + direction * size, Vec3::Y, colour, 1.0);
    }
    for face in [
        [0u32, 2, 4],
        [2, 1, 4],
        [1, 3, 4],
        [3, 0, 4],
        [2, 0, 5],
        [1, 2, 5],
        [3, 1, 5],
        [0, 3, 5],
    ] {
        out.add_tri(base + face[0], base + face[1], base + face[2]);
    }
}

/// Flip Surface node: a narrow-band density isosurface of the particles plus
/// whitewater blobs for the foam, spray and bubble flags.
pub fn surface_geometry(input: Option<&Geometry>, p: &Values) -> Geometry {
    let Some(geometry) = input else {
        return Geometry::new();
    };
    let count = geometry.point_count();
    if count == 0 {
        return Geometry::new();
    }
    let separation = geometry
        .detail_attributes
        .floats
        .get("flip_separation")
        .and_then(|values| values.first())
        .copied()
        .filter(|value| value.is_finite() && *value > 1e-4)
        .unwrap_or_else(|| {
            let mean = geometry.pscale.iter().copied().sum::<f32>() / count as f32;
            (mean / 0.55).clamp(0.02, 0.6)
        });
    let radius_scale = p.f(SF_RADIUS).clamp(0.5, 4.0);
    let threshold = p.f(SF_THRESHOLD).clamp(0.01, 2.0);
    let smooth = p.iv(SF_SMOOTH).clamp(0, 8) as usize;
    let voxel = p.f(SF_VOXEL).clamp(0.02, 0.4);
    let band = p.f(SF_BAND).clamp(1.0, 6.0);
    let whitewater = p.bv(SF_WHITEWATER);
    let foam_threshold = p.f(SF_FOAM).max(0.0);
    let spray_threshold = p.f(SF_SPRAY).max(0.0);
    let bubble_threshold = p.f(SF_BUBBLE).max(0.0);
    let radius = separation * radius_scale;
    let sigma = (radius * 0.5).max(voxel * 0.75);
    let cutoff = sigma * 2.5;
    let band_radius = cutoff + band * voxel;
    let normalisation =
        separation.powi(3) / ((2.0 * std::f32::consts::PI).powf(1.5) * sigma.powi(3));

    let mut min = Vec3::splat(f32::INFINITY);
    for position in &geometry.positions {
        min = min.min(*position);
    }
    let origin = min - Vec3::splat(band_radius + voxel);
    let mut field: HashMap<(i32, i32, i32), f32> = HashMap::new();
    let mut foam_nodes: HashMap<(i32, i32, i32), f32> = HashMap::new();
    let foam_column = geometry.attributes.floats.get("foam");
    let band_sq = band_radius * band_radius;
    let cutoff_sq = cutoff * cutoff;
    let two_sigma_sq = 2.0 * sigma * sigma;
    for (index, &position) in geometry.positions.iter().enumerate() {
        let foam = foam_column
            .and_then(|column| column.get(index))
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let lo = ((position - Vec3::splat(band_radius) - origin) / voxel).floor();
        let hi = ((position + Vec3::splat(band_radius) - origin) / voxel).ceil();
        for z in lo.z as i32..=hi.z as i32 {
            for y in lo.y as i32..=hi.y as i32 {
                for x in lo.x as i32..=hi.x as i32 {
                    let node = origin + Vec3::new(x as f32, y as f32, z as f32) * voxel;
                    let distance_sq = (node - position).length_squared();
                    if distance_sq > band_sq {
                        continue;
                    }
                    let slot = field.entry((x, y, z)).or_insert(0.0);
                    if distance_sq <= cutoff_sq {
                        let weight = normalisation * (-distance_sq / two_sigma_sq).exp();
                        *slot += weight;
                        if foam > 0.0 {
                            *foam_nodes.entry((x, y, z)).or_insert(0.0) += weight * foam;
                        }
                    }
                }
            }
        }
    }

    // Marching tetrahedra over every cell whose eight corners are in the band.
    let mut candidates: Vec<(i32, i32, i32)> = field.keys().copied().collect();
    candidates.sort_unstable();
    let tets: [[usize; 4]; 6] = [
        [0, 1, 3, 7],
        [0, 1, 5, 7],
        [0, 2, 3, 7],
        [0, 2, 6, 7],
        [0, 4, 5, 7],
        [0, 4, 6, 7],
    ];
    let mut raw_triangles: Vec<[Vec3; 3]> = Vec::new();
    for &(bx, by, bz) in &candidates {
        let mut corners = [Vec3::ZERO; 8];
        let mut values = [0.0f32; 8];
        let mut complete = true;
        for corner in 0..8 {
            let dx = (corner & 1) as i32;
            let dy = ((corner >> 1) & 1) as i32;
            let dz = ((corner >> 2) & 1) as i32;
            let Some(value) = field.get(&(bx + dx, by + dy, bz + dz)) else {
                complete = false;
                break;
            };
            values[corner] = *value;
            corners[corner] =
                origin + Vec3::new((bx + dx) as f32, (by + dy) as f32, (bz + dz) as f32) * voxel;
        }
        if !complete {
            continue;
        }
        if values.iter().all(|value| *value < threshold)
            || values.iter().all(|value| *value >= threshold)
        {
            continue;
        }
        for tet in tets {
            let mut crossings = [Vec3::ZERO; 4];
            let mut crossing_count = 0usize;
            for (a, b) in [(0usize, 1usize), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)] {
                let va = values[tet[a]];
                let vb = values[tet[b]];
                if (va >= threshold) == (vb >= threshold) {
                    continue;
                }
                let denominator = vb - va;
                let t = if denominator.abs() < 1e-9 {
                    0.5
                } else {
                    ((threshold - va) / denominator).clamp(0.0, 1.0)
                };
                crossings[crossing_count] = corners[tet[a]].lerp(corners[tet[b]], t);
                crossing_count += 1;
            }
            match crossing_count {
                3 => raw_triangles.push([crossings[0], crossings[1], crossings[2]]),
                4 => {
                    raw_triangles.push([crossings[0], crossings[1], crossings[3]]);
                    raw_triangles.push([crossings[0], crossings[3], crossings[2]]);
                }
                _ => {}
            }
        }
    }

    // Weld shared corners, then orient every connected piece outward with its
    // signed volume.
    let mut mesh = Geometry::new();
    let mut welded: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let key_scale = 8192.0 / voxel;
    let mut triangles: Vec<[u32; 3]> = Vec::with_capacity(raw_triangles.len());
    for triangle in &raw_triangles {
        let mut ids = [0u32; 3];
        for (corner, position) in triangle.iter().enumerate() {
            let key = (
                (position.x * key_scale).round() as i64,
                (position.y * key_scale).round() as i64,
                (position.z * key_scale).round() as i64,
            );
            let id = *welded
                .entry(key)
                .or_insert_with(|| mesh.add_point(*position, Vec3::Y, Vec3::ONE, 1.0));
            ids[corner] = id;
        }
        if ids[0] != ids[1] && ids[1] != ids[2] && ids[2] != ids[0] {
            triangles.push(ids);
        }
    }
    let mut edge_faces: HashMap<(u32, u32), Vec<(usize, bool)>> = HashMap::new();
    for (face, tri) in triangles.iter().enumerate() {
        for corner in 0..3 {
            let a = tri[corner];
            let b = tri[(corner + 1) % 3];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_faces.entry(key).or_default().push((face, a < b));
        }
    }
    let mut flip = vec![false; triangles.len()];
    let mut seen = vec![false; triangles.len()];
    for start in 0..triangles.len() {
        if seen[start] {
            continue;
        }
        let mut component = Vec::new();
        let mut queue = std::collections::VecDeque::from([start]);
        seen[start] = true;
        while let Some(face) = queue.pop_front() {
            component.push(face);
            let tri = triangles[face];
            for corner in 0..3 {
                let a = tri[corner];
                let b = tri[(corner + 1) % 3];
                let key = if a < b { (a, b) } else { (b, a) };
                let forward = a < b;
                let Some(neighbours) = edge_faces.get(&key) else {
                    continue;
                };
                for &(other, other_forward) in neighbours {
                    if other == face || seen[other] {
                        continue;
                    }
                    seen[other] = true;
                    flip[other] = other_forward ^ !forward ^ flip[face];
                    queue.push_back(other);
                }
            }
        }
        let mut volume = 0.0f32;
        for &face in &component {
            let mut tri = triangles[face];
            if flip[face] {
                tri.swap(1, 2);
            }
            let a = mesh.positions[tri[0] as usize];
            let b = mesh.positions[tri[1] as usize];
            let c = mesh.positions[tri[2] as usize];
            volume += a.dot(b.cross(c));
        }
        if volume < 0.0 {
            for &face in &component {
                flip[face] = !flip[face];
            }
        }
    }
    for (face, tri) in triangles.iter_mut().enumerate() {
        if flip[face] {
            tri.swap(1, 2);
        }
    }
    mesh.indices = triangles.into_iter().flatten().collect();

    // Laplacian smoothing keeps the surface soft at low field resolution.
    if smooth > 0 && mesh.tri_count() > 0 {
        let points = mesh.point_count();
        let mut neighbours: Vec<Vec<u32>> = vec![Vec::new(); points];
        for tri in mesh.indices.chunks_exact(3) {
            for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                neighbours[a as usize].push(b);
                neighbours[b as usize].push(a);
            }
        }
        for list in &mut neighbours {
            list.sort_unstable();
            list.dedup();
        }
        for _ in 0..smooth {
            let mut next = mesh.positions.clone();
            for (index, list) in neighbours.iter().enumerate() {
                if list.is_empty() {
                    continue;
                }
                let mut sum = Vec3::ZERO;
                for &other in list {
                    sum += mesh.positions[other as usize];
                }
                next[index] = mesh.positions[index].lerp(sum / list.len() as f32, 0.5);
            }
            mesh.positions = next;
        }
    }
    let mut surface_volume = 0.0f32;
    for tri in mesh.indices.chunks_exact(3) {
        let a = mesh.positions[tri[0] as usize];
        let b = mesh.positions[tri[1] as usize];
        let c = mesh.positions[tri[2] as usize];
        surface_volume += a.dot(b.cross(c)) / 6.0;
    }
    let water_triangles = mesh.tri_count();
    let water_points = mesh.point_count();

    // Colour the water from deep blue to light cyan by height, blending white
    // where the smoothed foam carried by nearby particles is strong.
    let mut ymin = f32::INFINITY;
    let mut ymax = f32::NEG_INFINITY;
    for position in &mesh.positions {
        ymin = ymin.min(position.y);
        ymax = ymax.max(position.y);
    }
    let mut foam_values = Vec::with_capacity(water_points + 64);
    for index in 0..water_points {
        let position = mesh.positions[index];
        let t = if ymax - ymin > 1e-5 {
            ((position.y - ymin) / (ymax - ymin)).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let mut colour = Vec3::new(0.02, 0.10, 0.38).lerp(Vec3::new(0.10, 0.46, 0.80), t);
        let gx = ((position.x - origin.x) / voxel).round() as i32;
        let gy = ((position.y - origin.y) / voxel).round() as i32;
        let gz = ((position.z - origin.z) / voxel).round() as i32;
        let mut density = 0.0f32;
        let mut foam_sum = 0.0f32;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let key = (gx + dx, gy + dy, gz + dz);
                    if let Some(value) = field.get(&key)
                        && *value > 0.0
                    {
                        density += *value;
                        foam_sum += foam_nodes.get(&key).copied().unwrap_or(0.0);
                    }
                }
            }
        }
        let foam_fraction = if density > 1e-5 {
            (foam_sum / density).clamp(0.0, 1.0)
        } else {
            0.0
        };
        colour = colour.lerp(Vec3::new(0.90, 0.95, 1.0), foam_fraction * 0.62);
        mesh.colors[index] = colour;
        foam_values.push(foam_fraction);
    }

    // Whitewater pass: foam, spray and bubble particles become tiny blobs.
    let mut foam_count = 0usize;
    let mut spray_count = 0usize;
    let mut bubble_count = 0usize;
    if whitewater {
        let foam_column = geometry.attributes.floats.get("foam");
        let spray_column = geometry.attributes.floats.get("spray");
        let bubble_column = geometry.attributes.floats.get("bubble");
        for index in 0..count {
            let foam = foam_column
                .and_then(|column| column.get(index))
                .copied()
                .unwrap_or(0.0);
            let spray = spray_column
                .and_then(|column| column.get(index))
                .copied()
                .unwrap_or(0.0);
            let bubble = bubble_column
                .and_then(|column| column.get(index))
                .copied()
                .unwrap_or(0.0);
            let kind =
                if spray > 1e-4 && spray >= spray_threshold && spray >= foam && spray >= bubble {
                    1
                } else if foam > 1e-4 && foam >= foam_threshold && foam >= bubble {
                    0
                } else if bubble > 1e-4 && bubble >= bubble_threshold {
                    2
                } else {
                    continue;
                };
            let position = geometry.positions[index];
            let pscale = geometry
                .pscale
                .get(index)
                .copied()
                .unwrap_or(separation * 0.55)
                .max(0.01);
            let (size, colour) = match kind {
                0 => (pscale * 0.55, Vec3::new(0.95, 0.97, 1.0)),
                1 => (pscale * 0.72, Vec3::new(0.76, 0.90, 1.0)),
                _ => (pscale * 0.45, Vec3::new(0.55, 0.80, 0.94)),
            };
            add_octahedron(&mut mesh, position, size, colour);
            for _ in 0..6 {
                foam_values.push(foam);
            }
            match kind {
                0 => foam_count += 1,
                1 => spray_count += 1,
                _ => bubble_count += 1,
            }
        }
    }
    mesh.attributes
        .floats
        .insert("foam".to_string(), foam_values);
    mesh.compute_normals();
    let detail = &mut mesh.detail_attributes.floats;
    detail.insert("flip_surface".to_string(), vec![water_triangles as f32]);
    detail.insert("flip_foam".to_string(), vec![foam_count as f32]);
    detail.insert("flip_spray".to_string(), vec![spray_count as f32]);
    detail.insert("flip_bubbles".to_string(), vec![bubble_count as f32]);
    detail.insert("flip_surface_volume".to_string(), vec![surface_volume]);
    detail.insert("flip_band_cells".to_string(), vec![field.len() as f32]);
    detail.insert("flip_surface_points".to_string(), vec![water_points as f32]);
    detail.insert("flip_surface_separation".to_string(), vec![separation]);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::Value;

    fn source_values(
        box_size: Vec3,
        center: Vec3,
        velocity: Vec3,
        separation: f32,
        seed: i32,
    ) -> Values {
        Values(vec![
            Value::Vec3(box_size),
            Value::Vec3(center),
            Value::Vec3(velocity),
            Value::Float(separation),
            Value::Int(seed),
        ])
    }

    fn solve_values(config: &FlipConfig, frame: f32) -> Values {
        Values(vec![
            Value::Float(frame),
            Value::Float(config.separation),
            Value::Int(config.grid as i32),
            Value::Float(config.gravity),
            Value::Float(config.viscosity),
            Value::Float(config.surface_tension),
            Value::Int(config.substeps as i32),
            Value::Bool(config.reseed),
            Value::Float(config.vorticity),
            Value::Float(config.flip_ratio),
            Value::Vec3(config.container),
            Value::Int(config.start_frame),
            Value::Int(config.end_frame),
            Value::Float(config.fps),
            Value::Int(config.seed as i32),
            Value::Text(String::new()),
            Value::Bool(false),
            Value::Bool(false),
            Value::Bool(config.open_top),
        ])
    }

    #[allow(clippy::too_many_arguments)]
    fn surface_values(
        radius: f32,
        threshold: f32,
        smooth: i32,
        voxel: f32,
        band: f32,
        whitewater: bool,
        foam: f32,
        spray: f32,
        bubble: f32,
    ) -> Values {
        Values(vec![
            Value::Float(radius),
            Value::Float(threshold),
            Value::Int(smooth),
            Value::Float(voxel),
            Value::Float(band),
            Value::Bool(whitewater),
            Value::Float(foam),
            Value::Float(spray),
            Value::Float(bubble),
        ])
    }

    fn base_config(seed: u32) -> FlipConfig {
        FlipConfig {
            separation: 0.12,
            grid: 12,
            gravity: -9.8,
            viscosity: 0.02,
            surface_tension: 0.0,
            substeps: 1,
            reseed: false,
            vorticity: 0.0,
            flip_ratio: 0.95,
            container: Vec3::new(1.2, 1.2, 1.2),
            start_frame: 1,
            end_frame: 30,
            fps: 24.0,
            seed,
            open_top: false,
        }
    }

    fn emitter_geometry() -> Geometry {
        source_geometry(&source_values(
            Vec3::new(0.72, 0.48, 0.72),
            Vec3::new(0.0, 0.9, 0.0),
            Vec3::ZERO,
            0.12,
            3,
        ))
    }

    fn detail(geometry: &Geometry, name: &str) -> f32 {
        geometry
            .detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first())
            .copied()
            .unwrap_or(f32::NAN)
    }

    #[test]
    fn source_makes_a_separated_emitter_lattice() {
        let box_size = Vec3::new(0.8, 0.4, 0.6);
        let center = Vec3::new(0.1, 1.5, -0.2);
        let velocity = Vec3::new(0.0, -0.5, 0.0);
        let values = source_values(box_size, center, velocity, 0.1, 7);
        let geometry = source_geometry(&values);
        assert!(geometry.point_count() > 20);
        assert_eq!(
            detail(&geometry, "flip_emitter_points") as usize,
            geometry.point_count()
        );
        let bounds = geometry.bounds();
        // Lattice points sit half a cell inside the box on every axis.
        let inset = box_size * 0.5 - Vec3::splat(0.035);
        let outset = box_size * 0.5 - Vec3::splat(0.075);
        assert!(
            bounds.min.cmple(center - outset).all() && bounds.min.cmpge(center - inset).all(),
            "emitter starts half a cell inside the box: {:?}",
            bounds.min
        );
        assert!(
            bounds.max.cmpge(center + outset).all() && bounds.max.cmple(center + inset).all(),
            "emitter ends half a cell inside the box: {:?}",
            bounds.max
        );
        assert!((bounds.size().x - (box_size.x - 0.1)).abs() < 0.04);
        assert!((bounds.size().y - (box_size.y - 0.1)).abs() < 0.04);
        assert!((bounds.size().z - (box_size.z - 0.1)).abs() < 0.04);
        let velocities = geometry.attributes.vectors.get("v").expect("v attribute");
        assert_eq!(velocities.len(), geometry.point_count());
        assert!(velocities.iter().all(|v| (*v - velocity).length() < 1e-6));
        let mut nearest = f32::INFINITY;
        for (i, a) in geometry.positions.iter().enumerate() {
            for (j, b) in geometry.positions.iter().enumerate() {
                if i != j {
                    nearest = nearest.min(a.distance(*b));
                }
            }
        }
        assert!(nearest > 0.05 && nearest < 0.13, "separation: {nearest}");
        assert!(
            geometry
                .pscale
                .iter()
                .all(|scale| (*scale - 0.045).abs() < 1e-5)
        );
    }

    #[test]
    fn fluid_falls_pools_inside_the_container_and_keeps_its_volume() {
        let config = base_config(3);
        let emitter = emitter_geometry();
        let early = solve_geometry(Some(&emitter), &solve_values(&config, 1.0));
        let late = solve_geometry(Some(&emitter), &solve_values(&config, 14.0));
        let count = early.point_count();
        assert!(count >= 40, "emitter fills a decent lattice: {count}");
        assert_eq!(
            late.point_count(),
            count,
            "closed container keeps every particle"
        );
        let mean = |geometry: &Geometry| {
            geometry.positions.iter().map(|p| p.y).sum::<f32>() / geometry.point_count() as f32
        };
        let early_mean = mean(&early);
        let late_mean = mean(&late);
        assert!(
            late_mean < early_mean - 0.25,
            "gravity must make the fluid fall: {early_mean} -> {late_mean}"
        );
        for position in &late.positions {
            assert!(position.is_finite());
            assert!(
                position.x.abs() <= 0.6 + 1e-3
                    && position.z.abs() <= 0.6 + 1e-3
                    && position.y >= 0.0
                    && position.y <= 1.2 + 1e-3,
                "particle escaped: {position:?}"
            );
        }
        let volume_early = count as f32 * config.separation.powi(3);
        let volume_late = late.point_count() as f32 * detail(&late, "flip_separation").powi(3);
        assert_eq!(
            volume_early.to_bits(),
            volume_late.to_bits(),
            "particle volume estimate stays constant"
        );
        assert!(detail(&late, "flip_divergence").is_finite());
        let low = late.positions.iter().filter(|p| p.y < 0.35).count();
        assert!(
            low * 2 > count,
            "most fluid reached the floor: {low}/{count}"
        );
        let again = solve_geometry(Some(&emitter), &solve_values(&config, 14.0));
        assert_eq!(late.positions, again.positions, "the same seed repeats");
        let mut other = config.clone();
        other.seed = 9;
        let different = solve_geometry(Some(&emitter), &solve_values(&other, 14.0));
        assert_ne!(
            late.positions, different.positions,
            "a different seed changes the starting jitter"
        );
    }

    #[test]
    fn open_top_lets_fast_fluid_leave_the_domain() {
        let mut config = base_config(5);
        config.open_top = true;
        let emitter = source_geometry(&source_values(
            Vec3::new(0.5, 0.2, 0.5),
            Vec3::new(0.0, 0.55, 0.0),
            Vec3::new(0.0, 6.0, 0.0),
            0.12,
            2,
        ));
        let start = solve_geometry(Some(&emitter), &solve_values(&config, 1.0));
        let later = solve_geometry(Some(&emitter), &solve_values(&config, 10.0));
        assert!(start.point_count() >= 20);
        assert!(
            later.point_count() < start.point_count(),
            "open top lets fluid out: {} -> {}",
            start.point_count(),
            later.point_count()
        );
        let mut closed = config.clone();
        closed.open_top = false;
        let closed_later = solve_geometry(Some(&emitter), &solve_values(&closed, 10.0));
        assert_eq!(
            closed_later.point_count(),
            start.point_count(),
            "closed container keeps all fluid"
        );
        assert!(
            closed_later.positions.iter().all(|position| {
                position.y <= closed.container.y + 1e-3
                    && position.x.abs() <= closed.container.x * 0.5 + 1e-3
                    && position.z.abs() <= closed.container.z * 0.5 + 1e-3
            }),
            "closed fluid stays in the box"
        );
    }

    #[test]
    fn flip_keeps_more_kinetic_energy_than_pic() {
        let emitter = emitter_geometry();
        let mut flip = base_config(7);
        flip.gravity = 0.0;
        flip.viscosity = 0.0;
        flip.flip_ratio = 1.0;
        let mut pic = flip.clone();
        pic.flip_ratio = 0.0;
        let lattice = emitter_lattice(&flip, Some(&emitter));
        // Start both runs from the same deterministic swirl of particle
        // velocities: PIC averages velocities on the grid and damps the
        // small-scale motion, FLIP keeps the particle increments.
        let make_state = || {
            let mut state = initial_state(&flip, &lattice);
            for (index, position) in state.positions.iter().enumerate() {
                let swirl = 2.0 + (index % 5) as f32 * 0.3;
                state.velocities[index] = Vec3::new(
                    -position.z * swirl,
                    0.3 * (position.x * 9.0).sin(),
                    position.x * swirl,
                );
            }
            state
        };
        let mut a = make_state();
        let mut b = make_state();
        for _ in 0..6 {
            step_frame(&flip, &lattice, &mut a);
            step_frame(&pic, &lattice, &mut b);
        }
        let kinetic = |state: &FlipState| -> f32 {
            state
                .velocities
                .iter()
                .map(|velocity| velocity.length_squared())
                .sum::<f32>()
                / state.velocities.len().max(1) as f32
        };
        assert_ne!(a.positions, b.positions);
        assert!(
            kinetic(&a) > kinetic(&b) * 1.15,
            "FLIP keeps more kinetic energy than PIC: {} vs {}",
            kinetic(&a),
            kinetic(&b)
        );
    }

    #[test]
    fn viscosity_surface_tension_vorticity_and_reseeding_change_the_solve() {
        let emitter = emitter_geometry();
        let base = base_config(11);
        let control = solve_geometry(Some(&emitter), &solve_values(&base, 10.0));
        let relative = |geometry: &Geometry| -> f32 {
            let velocities = geometry.attributes.vectors.get("v").unwrap();
            let mean = velocities.iter().copied().sum::<Vec3>() / velocities.len().max(1) as f32;
            velocities
                .iter()
                .map(|velocity| (*velocity - mean).length_squared())
                .sum::<f32>()
                / velocities.len().max(1) as f32
        };
        let mut thick_config = base.clone();
        thick_config.viscosity = 0.9;
        let thick = solve_geometry(Some(&emitter), &solve_values(&thick_config, 10.0));
        assert!(
            relative(&thick) < relative(&control),
            "viscosity must smooth velocity: {} vs {}",
            relative(&thick),
            relative(&control)
        );

        let mut sticky_config = base.clone();
        sticky_config.surface_tension = 2.5;
        let sticky = solve_geometry(Some(&emitter), &solve_values(&sticky_config, 8.0));
        let loose = solve_geometry(Some(&emitter), &solve_values(&base, 8.0));
        let spread_xz = |geometry: &Geometry| -> f32 {
            let count = geometry.point_count().max(1) as f32;
            let mean = geometry.positions.iter().copied().sum::<Vec3>() / count;
            geometry
                .positions
                .iter()
                .map(|p| (p.x - mean.x).powi(2) + (p.z - mean.z).powi(2))
                .sum::<f32>()
                / count
        };
        assert_ne!(sticky.positions, loose.positions);
        assert!(
            spread_xz(&sticky) < spread_xz(&loose),
            "surface tension compacts the fluid: {} vs {}",
            spread_xz(&sticky),
            spread_xz(&loose)
        );

        let mut swirl_config = base.clone();
        swirl_config.vorticity = 5.0;
        let swirl = solve_geometry(Some(&emitter), &solve_values(&swirl_config, 10.0));
        let kinetic = |geometry: &Geometry| -> f32 {
            let velocities = geometry.attributes.vectors.get("v").unwrap();
            velocities
                .iter()
                .map(|velocity| velocity.length_squared())
                .sum::<f32>()
                / velocities.len().max(1) as f32
        };
        assert_ne!(swirl.positions, control.positions);
        assert!(
            kinetic(&swirl) > kinetic(&control),
            "vorticity confinement adds swirl energy: {} vs {}",
            kinetic(&swirl),
            kinetic(&control)
        );

        let mut refill_config = base.clone();
        refill_config.reseed = true;
        let refill = solve_geometry(Some(&emitter), &solve_values(&refill_config, 8.0));
        let still = solve_geometry(Some(&emitter), &solve_values(&base, 8.0));
        assert!(
            refill.point_count() > still.point_count(),
            "reseeding adds particles: {} vs {}",
            refill.point_count(),
            still.point_count()
        );
        assert!(refill.point_count() <= MAX_PARTICLES);
    }

    #[test]
    fn substeps_and_grid_resolution_change_the_solve() {
        let emitter = emitter_geometry();
        let base = base_config(13);
        let one = solve_geometry(Some(&emitter), &solve_values(&base, 8.0));
        let mut fine = base.clone();
        fine.substeps = 3;
        let three = solve_geometry(Some(&emitter), &solve_values(&fine, 8.0));
        assert!(one.positions.iter().all(|position| position.is_finite()));
        assert!(three.positions.iter().all(|position| position.is_finite()));
        assert_ne!(
            one.positions, three.positions,
            "substeps change the integration"
        );
        let mut coarse = base.clone();
        coarse.grid = 8;
        let mut dense = base.clone();
        dense.grid = 16;
        let a = solve_geometry(Some(&emitter), &solve_values(&coarse, 8.0));
        let b = solve_geometry(Some(&emitter), &solve_values(&dense, 8.0));
        assert_ne!(
            a.positions, b.positions,
            "grid resolution changes the solve"
        );
        assert!(detail(&b, "flip_divergence").is_finite());
    }

    #[test]
    fn projection_makes_a_divergent_field_almost_divergence_free() {
        let mut config = base_config(1);
        config.grid = 10;
        config.container = Vec3::splat(1.0);
        let mut grid = MacGrid::new(&config);
        let (nx, ny, nz) = (grid.nx, grid.ny, grid.nz);
        for k in 2..nz - 2 {
            for j in 2..ny - 2 {
                for i in 2..nx - 2 {
                    grid.mass[cidx(nx, ny, i, j, k)] = 1.0;
                    grid.active[cidx(nx, ny, i, j, k)] = true;
                }
            }
        }
        for k in 2..nz - 2 {
            for j in 2..ny - 2 {
                for i in 2..nx - 2 {
                    let cx = i as f32 - (nx / 2) as f32;
                    let cy = j as f32 - (ny / 2) as f32;
                    let cz = k as f32 - (nz / 2) as f32;
                    grid.u[uidx(nx, ny, i, j, k)] += 0.4 * cx.signum();
                    grid.v[vidx(nx, ny, i, j, k)] += 0.4 * cy.signum();
                    grid.w[widx(nx, ny, i, j, k)] += 0.4 * cz.signum();
                }
            }
        }
        let (before, after) = project(&mut grid, false);
        assert!(before > 1.0, "the test field starts divergent: {before}");
        assert!(
            after < before * 0.35,
            "pressure projection removes divergence: {before} -> {after}"
        );
        assert!(
            grid.u
                .iter()
                .chain(&grid.v)
                .chain(&grid.w)
                .all(|value| value.is_finite() && value.abs() < 50.0)
        );
    }

    #[test]
    fn cache_writes_bgeo_sc_plays_back_and_resumes() {
        let directory = std::env::temp_dir().join(format!(
            "stream-flip-cache-{}-{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        let path = directory.to_string_lossy().to_string();
        let emitter = emitter_geometry();
        let mut config = base_config(17);
        config.separation = 0.14;
        config.grid = 10;
        config.end_frame = 6;
        let frames = bake(&config, Some(&emitter), &path).expect("bake");
        assert_eq!(frames, vec![1, 2, 3, 4, 5, 6]);
        for frame in 1..=6 {
            let file = state_path(&path, frame);
            assert!(file.exists(), "missing cache frame {frame}");
            assert!(file.to_string_lossy().ends_with(".bgeo.sc"));
            let bytes = std::fs::read(&file).expect("read cache");
            assert_eq!(&bytes[..2], &[0x1f, 0x8b], "cache must be gzip .bgeo.sc");
            let decoded = crate::bgeo::decode(&bytes, true).expect("bgeo decodes");
            assert_eq!(
                decoded.detail_attributes.floats["flip_frame"][0],
                frame as f32
            );
        }
        let full = cook(&config, Some(&emitter), 6.0, "", false, false).expect("full cook");
        assert!(!full.from_cache);
        assert_eq!(full.stepped, 5);
        let playback = cook(&config, Some(&emitter), 6.0, &path, false, true).expect("playback");
        assert!(playback.from_cache);
        assert_eq!(playback.stepped, 0);
        assert_eq!(playback.resumed_from, Some(6));
        assert_eq!(
            playback.state, full.state,
            "cached frame equals the full run"
        );
        let middle =
            cook(&config, Some(&emitter), 3.0, &path, false, true).expect("middle playback");
        assert!(middle.from_cache);
        assert_eq!(middle.state.frame, 3);

        let resume_dir = std::env::temp_dir().join(format!(
            "stream-flip-resume-{}-{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_dir_all(&resume_dir);
        let resume_path = resume_dir.to_string_lossy().to_string();
        let partial =
            cook(&config, Some(&emitter), 3.0, &resume_path, true, false).expect("write frames");
        assert_eq!(partial.stepped, 2);
        assert!(state_path(&resume_path, 3).exists());
        assert!(!state_path(&resume_path, 4).exists());
        let resumed = cook(&config, Some(&emitter), 6.0, &resume_path, true, true).expect("resume");
        assert_eq!(resumed.resumed_from, Some(3));
        assert_eq!(resumed.stepped, 3);
        assert!(!resumed.from_cache);
        assert_eq!(
            resumed.state.positions, full.state.positions,
            "resume matches the full run"
        );
        assert_eq!(resumed.state.velocities, full.state.velocities);
        assert_eq!(resumed.state.foam, full.state.foam);
        assert_eq!(resumed.state.frame, 6);

        let missing = load_state(&resume_path, 42).expect_err("missing frame");
        assert!(missing.contains("flip.0042.bgeo.sc"), "{missing}");
        assert!(
            missing.contains("Bake the frame with Write on"),
            "{missing}"
        );
        std::fs::write(state_path(&resume_path, 5), b"not a gzip stream at all")
            .expect("write junk");
        let corrupt = load_state(&resume_path, 5).expect_err("corrupt frame");
        assert!(
            corrupt.contains("damaged cache file") && corrupt.contains("flip.0005.bgeo.sc"),
            "{corrupt}"
        );
        let empty = cook(&config, Some(&emitter), 2.0, "", true, false).expect_err("empty path");
        assert!(empty.contains("no cache path"), "{empty}");
        let _ = std::fs::remove_dir_all(&directory);
        let _ = std::fs::remove_dir_all(&resume_dir);
    }

    #[test]
    fn surface_builds_a_sparse_narrow_band_water_mesh_with_whitewater() {
        let mut config = base_config(19);
        config.end_frame = 12;
        let emitter = emitter_geometry();
        let particles = solve_geometry(Some(&emitter), &solve_values(&config, 12.0));
        assert!(particles.point_count() >= 40);
        let settings = surface_values(1.5, 0.22, 1, 0.1, 2.0, true, 0.02, 0.02, 0.02);
        let water = surface_geometry(Some(&particles), &settings);
        let water_triangles = detail(&water, "flip_surface");
        assert!(
            water_triangles > 20.0,
            "the pooled fluid meshes: {water_triangles}"
        );
        assert!(water.positions.iter().all(|p| p.is_finite()));
        assert!(water.tri_count() as f32 >= water_triangles);
        let volume = detail(&water, "flip_surface_volume");
        let particle_volume = particles.point_count() as f32 * config.separation.powi(3);
        assert!(
            volume > 0.0,
            "outward winding gives a positive volume: {volume}"
        );
        assert!(
            volume > 0.25 * particle_volume && volume < 4.0 * particle_volume,
            "surface volume {volume} vs particle volume {particle_volume}"
        );
        let whitewater = detail(&water, "flip_foam")
            + detail(&water, "flip_spray")
            + detail(&water, "flip_bubbles");
        assert!(
            whitewater > 0.0,
            "whitewater pass emits foam, spray or bubbles"
        );
        assert!(
            water.tri_count() as f32 > water_triangles,
            "whitewater adds triangles"
        );
        let radius = config.separation * 1.5;
        let sigma = (radius * 0.5_f32).max(0.1 * 0.75);
        let band_radius = 2.5 * sigma + 2.0 * 0.1;
        for vertex in &water.positions {
            let nearest = particles
                .positions
                .iter()
                .map(|p| p.distance(*vertex))
                .fold(f32::INFINITY, f32::min);
            assert!(
                nearest <= band_radius + 1e-3,
                "vertex outside the narrow band: {nearest} > {band_radius}"
            );
        }
        let plain = surface_geometry(
            Some(&particles),
            &surface_values(1.5, 0.22, 1, 0.1, 2.0, false, 0.02, 0.02, 0.02),
        );
        assert_eq!(plain.tri_count() as f32, detail(&plain, "flip_surface"));
        assert_eq!(
            detail(&plain, "flip_foam")
                + detail(&plain, "flip_spray")
                + detail(&plain, "flip_bubbles"),
            0.0
        );
        assert!(plain.tri_count() < water.tri_count());

        // A sparse cloud in a wide volume: the band is a fraction of the dense
        // grid and every isolated particle still meshes a small blob.
        let mut cloud = Geometry::new();
        for i in 0..12 {
            let x = -1.8 + (i % 3) as f32 * 1.8;
            let y = 0.4 + ((i / 3) % 2) as f32 * 1.8;
            let z = -1.8 + (i / 6) as f32 * 3.6;
            cloud.add_point(Vec3::new(x, y, z), Vec3::Y, Vec3::new(0.2, 0.5, 0.9), 0.09);
        }
        let sparse = surface_geometry(
            Some(&cloud),
            &surface_values(1.5, 0.05, 0, 0.12, 1.0, false, 0.5, 0.5, 0.5),
        );
        let band_cells = detail(&sparse, "flip_band_cells");
        let dense = (4.2_f32 / 0.12).ceil().powi(3);
        assert!(
            detail(&sparse, "flip_surface") > 0.0,
            "each isolated particle meshes a blob"
        );
        assert!(
            band_cells > 0.0 && band_cells < dense * 0.2,
            "narrow band {band_cells} vs dense {dense}"
        );
        assert!(detail(&sparse, "flip_surface_volume") > 0.0);
    }

    #[test]
    fn surface_of_empty_input_is_empty() {
        let settings = surface_values(1.5, 0.22, 1, 0.1, 2.0, true, 0.3, 0.3, 0.3);
        assert!(surface_geometry(None, &settings).is_empty());
        assert!(surface_geometry(Some(&Geometry::new()), &settings).is_empty());
    }

    #[test]
    fn solve_geometry_writes_particle_attributes_and_reports_errors() {
        let config = base_config(23);
        let emitter = emitter_geometry();
        let geometry = solve_geometry(Some(&emitter), &solve_values(&config, 8.0));
        let count = geometry.point_count();
        assert!(count > 0);
        assert_eq!(detail(&geometry, "flip_frame"), 8.0);
        assert_eq!(detail(&geometry, "flip_particles"), count as f32);
        assert_eq!(detail(&geometry, "flip_stepped"), 7.0);
        assert_eq!(detail(&geometry, "flip_resumed"), -1.0);
        assert_eq!(detail(&geometry, "flip_from_cache"), 0.0);
        assert!(detail(&geometry, "flip_separation") > 0.0);
        for name in ["speed", "foam", "spray", "bubble", "whitewater", "age"] {
            let column = geometry
                .attributes
                .floats
                .get(name)
                .unwrap_or_else(|| panic!("missing attribute {name}"));
            assert_eq!(column.len(), count, "{name} column length");
            assert!(
                column.iter().all(|value| value.is_finite()),
                "{name} finite"
            );
        }
        let velocities = geometry.attributes.vectors.get("v").expect("v attribute");
        assert_eq!(velocities.len(), count);
        for (index, velocity) in velocities.iter().enumerate() {
            let speed = geometry.attributes.floats["speed"][index];
            assert!((velocity.length() - speed).abs() < 1e-4);
        }
        assert!(geometry.colors.iter().all(|color| color.is_finite()
            && color.min_element() >= 0.0
            && color.max_element() <= 1.0));
        assert!(
            geometry
                .pscale
                .iter()
                .all(|scale| (*scale - config.separation * 0.55).abs() < 1e-5)
        );
        assert_eq!(geometry.tri_count(), 0);
        let mut values = solve_values(&config, 2.0);
        values.0[F_WRITE] = Value::Bool(true);
        values.0[F_CACHE] = Value::Text(String::new());
        let failed = solve_geometry(Some(&emitter), &values);
        assert!(failed.is_empty());
        let message = failed.detail_attributes.strings["flip_error"][0].clone();
        assert!(message.contains("no cache path"), "{message}");
        assert_eq!(last_error().as_deref(), Some(message.as_str()));
        let _ = solve_geometry(Some(&emitter), &solve_values(&config, 2.0));
        assert!(last_error().is_none());
    }
}
