//! SPH fluid solver: a particle fluid with density projection, XSPH viscosity
//! and pairwise surface tension inside a box container.
//!
//! The solver is deterministic: the initial lattice and its jitter come from
//! the seed, and every loop walks points in index order. A frame is rebuilt
//! from the start frame with fixed substeps, or resumed from a per-frame state
//! file in the cache directory so the viewport can play back baked frames.

use std::path::Path;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::geometry::Geometry;
use crate::nodes::Values;

/// Emitter settings carried from Fluid Source to Fluid Solve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FluidSource {
    /// Emitter box size on X, Y and Z.
    pub box_size: Vec3,
    /// Emitter box centre.
    pub center: Vec3,
    /// Seed for the preview lattice and the solver's starting jitter.
    pub seed: u32,
}

/// Solver parameters read from the Fluid Solve node.
#[derive(Clone, Debug, PartialEq)]
pub struct FluidConfig {
    pub container: Vec3,
    pub count: usize,
    pub gravity: f32,
    pub viscosity: f32,
    pub surface_tension: f32,
    pub substeps: u32,
    pub pressure_iterations: u32,
    pub start_frame: i32,
    pub end_frame: i32,
    pub fps: f32,
    pub seed: u32,
}

impl FluidConfig {
    pub fn from_values(p: &Values) -> Self {
        Self {
            container: p.v(2).abs().max(Vec3::splat(0.2)),
            count: p.iv(1).clamp(8, 4096) as usize,
            gravity: p.f(3),
            viscosity: p.f(4).clamp(0.0, 1.0),
            surface_tension: p.f(5).clamp(0.0, 5.0),
            substeps: p.iv(6).clamp(1, 4) as u32,
            pressure_iterations: p.iv(12).clamp(1, 8) as u32,
            start_frame: p.iv(8).max(1),
            end_frame: p.iv(9).max(p.iv(8).max(1)),
            fps: p.f(10).clamp(1.0, 240.0),
            seed: p.iv(11).max(0) as u32,
        }
    }
}

/// The complete fluid state at one frame. This is what cache files store.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FluidState {
    pub frame: i32,
    pub container: Vec3,
    pub radius: f32,
    pub spacing: f32,
    pub rho0: f32,
    pub positions: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
}

impl FluidState {
    pub fn point_count(&self) -> usize {
        self.positions.len()
    }
}

/// Result of one cook up to the requested frame.
#[derive(Clone, Debug)]
pub struct FluidCook {
    pub state: FluidState,
    /// Frame read from the cache, when Resume was on.
    pub resumed_from: Option<i32>,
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

/// Default emitter box used when Fluid Solve has no Fluid Source input.
pub fn default_source() -> FluidSource {
    FluidSource {
        box_size: Vec3::new(1.4, 1.2, 1.4),
        center: Vec3::new(0.0, 1.7, 0.0),
        seed: 0,
    }
}

/// The Fluid Source preview: a lattice of points inside the emitter box, with
/// the emitter payload attached for Fluid Solve.
pub fn source_geometry(p: &Values) -> Geometry {
    let box_size = p.v(0).abs().max(Vec3::splat(0.05));
    let center = p.v(1);
    let preview = p.iv(2).clamp(1, 12) as usize;
    let seed = p.iv(3).max(0) as u32;
    let mut out = Geometry::with_capacity(preview * preview * preview, 0);
    for z in 0..preview {
        for y in 0..preview {
            for x in 0..preview {
                let cell = Vec3::new(x as f32, y as f32, z as f32);
                let unit = if preview > 1 {
                    cell / (preview - 1) as f32 - Vec3::splat(0.5)
                } else {
                    Vec3::ZERO
                };
                let position = center + unit * box_size;
                out.add_point(
                    position,
                    Vec3::Y,
                    Vec3::new(0.36, 0.68, 0.95),
                    box_size.min_element() / preview as f32 * 0.22,
                );
            }
        }
    }
    out.fluid_source = Some(FluidSource {
        box_size,
        center,
        seed,
    });
    out.detail_attributes
        .floats
        .insert("emitter_points".to_string(), vec![out.point_count() as f32]);
    out
}

/// Build the starting lattice inside the emitter box.
pub fn initial_state(config: &FluidConfig, source: Option<&FluidSource>) -> FluidState {
    let fallback = default_source();
    let source = source.unwrap_or(&fallback);
    let box_size = source.box_size.abs().max(Vec3::splat(0.05));
    let count = config.count.clamp(8, 4096);
    let volume = box_size.x * box_size.y * box_size.z;
    let nominal = (volume / count as f32).cbrt().max(0.005);
    let mut nx = ((box_size.x / nominal).round() as usize).max(1);
    let mut ny = ((box_size.y / nominal).round() as usize).max(1);
    let mut nz = ((box_size.z / nominal).round() as usize).max(1);
    while nx * ny * nz > count {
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
    let axis_spacing = Vec3::new(
        box_size.x / nx as f32,
        box_size.y / ny as f32,
        box_size.z / nz as f32,
    );
    let spacing = ((axis_spacing.x * axis_spacing.y * axis_spacing.z).cbrt()).max(0.005);
    let block = Vec3::new(
        (nx.saturating_sub(1)) as f32 * axis_spacing.x,
        (ny.saturating_sub(1)) as f32 * axis_spacing.y,
        (nz.saturating_sub(1)) as f32 * axis_spacing.z,
    ) * 0.5;
    let base = source.center - block;
    let seed = config.seed.wrapping_add(source.seed.wrapping_mul(31));
    let container = config.container;
    let margin = spacing * 0.5;
    let mut positions = Vec::with_capacity(count);
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                if positions.len() == count {
                    break;
                }
                let index = positions.len() as u32;
                let jitter = Vec3::new(
                    hash01(index, seed ^ 0x51ed) - 0.5,
                    hash01(index, seed ^ 0x2f1d) - 0.5,
                    hash01(index, seed ^ 0x7a3b) - 0.5,
                ) * 0.24;
                let mut position =
                    base + Vec3::new(i as f32, j as f32, k as f32) * axis_spacing + jitter;
                clamp_to_container(&mut position, container, margin);
                positions.push(position);
            }
        }
    }
    while positions.len() < count {
        let index = positions.len() as u32;
        let scatter = Vec3::new(
            hash01(index, seed ^ 0x1234) - 0.5,
            hash01(index, seed ^ 0x5678) - 0.5,
            hash01(index, seed ^ 0x9abc) - 0.5,
        ) * 2.0
            * box_size
            * 0.42;
        let mut position = source.center + scatter;
        clamp_to_container(&mut position, container, margin);
        positions.push(position);
    }
    let velocities = vec![Vec3::ZERO; positions.len()];
    let smoothing = spacing * 1.9;
    let rho0 = if positions.is_empty() {
        1.0
    } else {
        let mut total = 0.0;
        for index in 0..positions.len() {
            total += density_at(&positions, index, smoothing);
        }
        (total / positions.len() as f32).max(1e-4)
    };
    FluidState {
        frame: config.start_frame.max(1),
        container,
        radius: spacing * 0.42,
        spacing,
        rho0,
        positions,
        velocities,
    }
}

fn density_at(positions: &[Vec3], index: usize, smoothing: f32) -> f32 {
    let point = positions[index];
    let mut density = 0.0;
    for other in positions {
        density += poly6((point - *other).length_squared(), smoothing);
    }
    density
}

fn poly6(squared: f32, smoothing: f32) -> f32 {
    let radius = smoothing * smoothing;
    if squared >= radius {
        return 0.0;
    }
    let difference = radius - squared;
    315.0 / (64.0 * std::f32::consts::PI * smoothing.powi(9)) * difference * difference * difference
}

fn spiky_gradient(offset: Vec3, smoothing: f32) -> Vec3 {
    let length = offset.length();
    if length < 1e-6 || length >= smoothing {
        return Vec3::ZERO;
    }
    let scale = -45.0 / (std::f32::consts::PI * smoothing.powi(6))
        * (smoothing - length)
        * (smoothing - length)
        / length;
    offset * scale
}

fn clamp_to_container(position: &mut Vec3, container: Vec3, margin: f32) {
    let margin = margin.min(container.min_element() * 0.45);
    let half = container * 0.5;
    position.x = position.x.clamp(-half.x + margin, half.x - margin);
    position.z = position.z.clamp(-half.z + margin, half.z - margin);
    position.y = position.y.clamp(margin, container.y - margin);
}

struct CellGrid {
    buckets: Vec<Vec<usize>>,
    nx: usize,
    ny: usize,
    nz: usize,
    origin: Vec3,
    cell: f32,
}

impl CellGrid {
    fn build(positions: &[Vec3], container: Vec3, cell: f32) -> Self {
        let cell = cell.max(1e-4);
        let origin = Vec3::new(-container.x * 0.5 - cell, -cell, -container.z * 0.5 - cell);
        let nx = ((container.x + 2.0 * cell) / cell).ceil() as usize + 1;
        let ny = ((container.y + 2.0 * cell) / cell).ceil() as usize + 1;
        let nz = ((container.z + 2.0 * cell) / cell).ceil() as usize + 1;
        let mut buckets = vec![Vec::new(); nx * ny * nz];
        for (index, position) in positions.iter().enumerate() {
            let (x, y, z) = cell_coord(*position, origin, cell, nx, ny, nz);
            buckets[x + nx * (y + ny * z)].push(index);
        }
        Self {
            buckets,
            nx,
            ny,
            nz,
            origin,
            cell,
        }
    }

    fn for_each_neighbour(&self, point: Vec3, mut visit: impl FnMut(usize)) {
        let (cx, cy, cz) = cell_coord(point, self.origin, self.cell, self.nx, self.ny, self.nz);
        let x0 = cx.saturating_sub(1);
        let x1 = (cx + 1).min(self.nx - 1);
        let y0 = cy.saturating_sub(1);
        let y1 = (cy + 1).min(self.ny - 1);
        let z0 = cz.saturating_sub(1);
        let z1 = (cz + 1).min(self.nz - 1);
        for z in z0..=z1 {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    for &index in &self.buckets[x + self.nx * (y + self.ny * z)] {
                        visit(index);
                    }
                }
            }
        }
    }
}

fn cell_coord(
    point: Vec3,
    origin: Vec3,
    cell: f32,
    nx: usize,
    ny: usize,
    nz: usize,
) -> (usize, usize, usize) {
    let local = (point - origin) / cell;
    let x = (local.x.floor() as isize).clamp(0, nx as isize - 1) as usize;
    let y = (local.y.floor() as isize).clamp(0, ny as isize - 1) as usize;
    let z = (local.z.floor() as isize).clamp(0, nz as isize - 1) as usize;
    (x, y, z)
}

/// Advance one fixed frame. The state frame is incremented.
fn step_frame(config: &FluidConfig, state: &mut FluidState) {
    let count = state.positions.len();
    if count == 0 {
        state.frame += 1;
        return;
    }
    let substeps = config.substeps.clamp(1, 4) as usize;
    let dt = 1.0 / (config.fps.max(1.0) * substeps as f32);
    let smoothing = state.spacing * 1.9;
    let rho0 = state.rho0.max(1e-4);
    let margin = state.radius * 0.8;
    for _ in 0..substeps {
        // Forces: gravity first, then XSPH viscosity and surface tension from
        // the neighbour grid.
        for velocity in &mut state.velocities {
            velocity.y += config.gravity * dt;
        }
        let grid = CellGrid::build(&state.positions, state.container, smoothing);
        if config.viscosity > 0.0 {
            let mut smoothed = state.velocities.clone();
            for (index, velocity) in smoothed.iter_mut().enumerate() {
                let point = state.positions[index];
                let own = state.velocities[index];
                let mut blend = Vec3::ZERO;
                let mut weight = 0.0;
                grid.for_each_neighbour(point, |other| {
                    if other == index {
                        return;
                    }
                    let squared = (point - state.positions[other]).length_squared();
                    let w = poly6(squared, smoothing);
                    if w > 0.0 {
                        blend += (state.velocities[other] - own) * w;
                        weight += w;
                    }
                });
                if weight > 0.0 {
                    let average = blend / weight;
                    let amount = (config.viscosity * 8.0 * dt).clamp(0.0, 1.0);
                    *velocity = own.lerp(own + average, amount);
                }
            }
            state.velocities = smoothed;
        }
        if config.surface_tension > 0.0 {
            let mut pull = vec![Vec3::ZERO; count];
            for (index, point) in state.positions.iter().enumerate() {
                let mut sum = Vec3::ZERO;
                let mut weight = 0.0;
                grid.for_each_neighbour(*point, |other| {
                    if other == index {
                        return;
                    }
                    let offset = state.positions[other] - *point;
                    let w = poly6(offset.length_squared(), smoothing);
                    if w > 0.0 {
                        sum += offset * w;
                        weight += w;
                    }
                });
                if weight > 0.0 {
                    pull[index] = sum / weight;
                }
            }
            let amount = config.surface_tension * 24.0 * dt;
            for index in 0..count {
                state.velocities[index] += pull[index] * amount;
            }
        }

        // Predict positions.
        let previous = state.positions.clone();
        for index in 0..count {
            state.positions[index] += state.velocities[index] * dt;
            clamp_to_container(&mut state.positions[index], state.container, margin);
        }

        // Density projection (PBF constraints). Each iteration rebuilds the
        // grid and applies Jacobi corrections.
        let iterations = config.pressure_iterations.clamp(1, 8) as usize;
        for _ in 0..iterations {
            let grid = CellGrid::build(&state.positions, state.container, smoothing);
            let mut lambdas = vec![0.0f32; count];
            for index in 0..count {
                let point = state.positions[index];
                let mut density = 0.0;
                let mut gradient_sum = 0.0;
                grid.for_each_neighbour(point, |other| {
                    let offset = point - state.positions[other];
                    density += poly6(offset.length_squared(), smoothing);
                    if other != index {
                        gradient_sum += spiky_gradient(offset, smoothing).length_squared();
                    }
                });
                let constraint = density / rho0 - 1.0;
                lambdas[index] = -constraint / (gradient_sum + 1e-4);
            }
            let mut deltas = vec![Vec3::ZERO; count];
            for index in 0..count {
                let point = state.positions[index];
                grid.for_each_neighbour(point, |other| {
                    let offset = point - state.positions[other];
                    if offset.length_squared() >= smoothing * smoothing {
                        return;
                    }
                    deltas[index] +=
                        (lambdas[index] + lambdas[other]) * spiky_gradient(offset, smoothing);
                });
            }
            for index in 0..count {
                let mut position = state.positions[index] + deltas[index] / rho0;
                clamp_to_container(&mut position, state.container, margin);
                state.positions[index] = position;
            }
        }

        // Derive velocity from the constrained motion and bounce softly off
        // the container walls.
        let half = state.container * 0.5;
        let min_x = -half.x + margin;
        let max_x = half.x - margin;
        let min_z = -half.z + margin;
        let max_z = half.z - margin;
        let floor = margin;
        let ceiling = (state.container.y - margin).max(floor);
        for index in 0..count {
            let position = state.positions[index];
            let mut velocity = (position - previous[index]) / dt;
            let bounce = 0.12;
            if position.x <= min_x + 1e-4 && velocity.x < 0.0 {
                velocity.x = -velocity.x * bounce;
            }
            if position.x >= max_x - 1e-4 && velocity.x > 0.0 {
                velocity.x = -velocity.x * bounce;
            }
            if position.z <= min_z + 1e-4 && velocity.z < 0.0 {
                velocity.z = -velocity.z * bounce;
            }
            if position.z >= max_z - 1e-4 && velocity.z > 0.0 {
                velocity.z = -velocity.z * bounce;
            }
            if position.y <= floor + 1e-4 && velocity.y < 0.0 {
                velocity.y = -velocity.y * bounce;
            }
            if position.y >= ceiling - 1e-4 && velocity.y > 0.0 {
                velocity.y = -velocity.y * bounce;
            }
            state.velocities[index] = velocity;
        }
    }
    state.frame += 1;
}

// ---- cache --------------------------------------------------------------------

/// `<directory>/fluid.0001.fluid`.
pub fn state_path(directory: &str, frame: i32) -> std::path::PathBuf {
    Path::new(directory).join(format!("fluid.{frame:04}.fluid"))
}

pub fn save_state(directory: &str, state: &FluidState) -> Result<(), String> {
    if directory.trim().is_empty() {
        return Err("Fluid Solve has no cache path; set one or turn Write off".to_string());
    }
    let path = state_path(directory, state.frame);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("Fluid Solve could not make {}: {error}", parent.display()))?;
    }
    let text = serde_json::to_string(state).map_err(|error| {
        format!(
            "Fluid Solve could not encode frame {}: {error}",
            state.frame
        )
    })?;
    std::fs::write(&path, text)
        .map_err(|error| format!("Fluid Solve could not write {}: {error}", path.display()))
}

pub fn load_state(directory: &str, frame: i32) -> Result<FluidState, String> {
    let path = state_path(directory, frame);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("Fluid Solve could not read {}: {error}", path.display()))?;
    let state: FluidState = serde_json::from_str(&text).map_err(|error| {
        format!(
            "Fluid Solve found a damaged cache file {}: {error}",
            path.display()
        )
    })?;
    if state.positions.len() != state.velocities.len() {
        return Err(format!(
            "Fluid Solve cache file {} has mismatched position and velocity counts",
            path.display()
        ));
    }
    Ok(state)
}

/// The newest saved state at or before `frame`.
pub fn latest_state(directory: &str, frame: i32) -> Option<(i32, FluidState)> {
    for candidate in (1..=frame).rev() {
        if state_path(directory, candidate).exists() {
            if let Ok(state) = load_state(directory, candidate) {
                return Some((candidate, state));
            }
        }
    }
    None
}

/// Simulate from the start frame to `target` (clamped to the frame range).
/// With Resume on, the newest saved state at or before the target is used;
/// with Write on, every stepped frame is saved to the cache directory.
pub fn cook(
    config: &FluidConfig,
    source: Option<&FluidSource>,
    target: f32,
    cache: &str,
    resume: bool,
    write: bool,
) -> Result<FluidCook, String> {
    if (write || resume) && cache.trim().is_empty() {
        return Err(
            "Fluid Solve has no cache path; set one, or turn Write and Resume off".to_string(),
        );
    }
    let start = config.start_frame.max(1);
    let end = config.end_frame.max(start);
    let target_frame = (target.round() as i32).clamp(start, end);
    let resumed = if resume {
        latest_state(cache, target_frame)
    } else {
        None
    };
    let (mut state, resumed_from) = match resumed {
        Some((frame, state)) => (state, Some(frame)),
        None => (initial_state(config, source), None),
    };
    state.frame = state.frame.clamp(start, target_frame);
    let mut stepped = 0;
    if write && resumed_from.is_none() {
        save_state(cache, &state)?;
    }
    while state.frame < target_frame {
        step_frame(config, &mut state);
        stepped += 1;
        if write {
            save_state(cache, &state)?;
        }
    }
    Ok(FluidCook {
        state,
        resumed_from,
        stepped,
    })
}

/// Bake every frame in the solver frame range to the cache directory.
#[allow(dead_code)]
pub fn bake(
    config: &FluidConfig,
    source: Option<&FluidSource>,
    directory: &str,
) -> Result<Vec<i32>, String> {
    if directory.trim().is_empty() {
        return Err("Fluid Solve bake needs a cache path".to_string());
    }
    let start = config.start_frame.max(1);
    let end = config.end_frame.max(start);
    let mut state = initial_state(config, source);
    state.frame = start;
    save_state(directory, &state)?;
    let mut frames = vec![start];
    while state.frame < end {
        step_frame(config, &mut state);
        save_state(directory, &state)?;
        frames.push(state.frame);
    }
    Ok(frames)
}

// ---- geometry -----------------------------------------------------------------

/// Fluid Solve output: raw particles with the fluid payload attached.
pub fn solve_geometry(state: &FluidState, resumed_from: Option<i32>, stepped: i32) -> Geometry {
    let mut out = Geometry::with_capacity(state.positions.len(), 0);
    for (index, position) in state.positions.iter().enumerate() {
        let speed = state
            .velocities
            .get(index)
            .map(|velocity| velocity.length())
            .unwrap_or(0.0);
        let t = (speed / 3.0).clamp(0.0, 1.0);
        let color = Vec3::new(0.10, 0.34, 0.78).lerp(Vec3::new(0.55, 0.82, 0.98), t);
        out.add_point(*position, Vec3::Y, color, state.radius);
    }
    out.fluid = Some(state.clone());
    out.detail_attributes
        .floats
        .insert("fluid_frame".to_string(), vec![state.frame as f32]);
    out.detail_attributes.floats.insert(
        "fluid_particles".to_string(),
        vec![state.point_count() as f32],
    );
    out.detail_attributes.floats.insert(
        "fluid_resumed".to_string(),
        vec![resumed_from.map(|frame| frame as f32).unwrap_or(-1.0)],
    );
    out.detail_attributes
        .floats
        .insert("fluid_stepped".to_string(), vec![stepped as f32]);
    out
}

/// Fluid to Points: readable water points with `v`, `speed` and `pscale`.
pub fn to_points_geometry(
    input: Option<&Geometry>,
    radius_scale: f32,
    speed_color: bool,
) -> Geometry {
    let Some(geometry) = input else {
        return Geometry::new();
    };
    let scale = radius_scale.clamp(0.05, 10.0);
    if let Some(state) = &geometry.fluid {
        let mut out = Geometry::with_capacity(state.positions.len(), 0);
        let mut velocities = Vec::with_capacity(state.positions.len());
        let mut speeds = Vec::with_capacity(state.positions.len());
        for (index, position) in state.positions.iter().enumerate() {
            let velocity = state.velocities.get(index).copied().unwrap_or(Vec3::ZERO);
            let speed = velocity.length();
            let color = if speed_color {
                let t = (speed / 3.0).clamp(0.0, 1.0);
                Vec3::new(0.08, 0.30, 0.72).lerp(Vec3::new(0.62, 0.88, 1.0), t)
            } else {
                Vec3::new(0.16, 0.48, 0.86)
            };
            out.add_point(*position, Vec3::Y, color, state.radius * scale);
            velocities.push(velocity);
            speeds.push(speed);
        }
        out.attributes.vectors.insert("v".to_string(), velocities);
        out.attributes.floats.insert("speed".to_string(), speeds);
        out.detail_attributes
            .floats
            .insert("fluid_frame".to_string(), vec![state.frame as f32]);
        out.fluid = Some(state.clone());
        out
    } else {
        let mut out = geometry.clone();
        for value in &mut out.pscale {
            *value *= scale;
        }
        out
    }
}

/// Fluid Surface: a water mesh from the fluid points, using the same
/// density isosurface walk as the Volume SOP.
pub fn surface_geometry(
    input: Option<&Geometry>,
    resolution: u32,
    radius: f32,
    threshold: f32,
) -> Geometry {
    let Some(geometry) = input else {
        return Geometry::new();
    };
    if geometry.point_count() == 0 {
        return Geometry::new();
    }
    let raw = crate::sop_labs::volume(
        geometry,
        resolution.clamp(8, 48),
        radius,
        threshold.clamp(0.001, 10.0),
    );
    // The volume walk emits one separate triangle at a time. Weld shared
    // corners so the water mesh shades smoothly and has fewer points.
    let mut mesh = Geometry::new();
    let mut welded: std::collections::HashMap<(i64, i64, i64), u32> =
        std::collections::HashMap::new();
    for triangle in raw.indices.chunks_exact(3) {
        let mut indices = [0u32; 3];
        for (corner, &index) in triangle.iter().enumerate() {
            let position = raw
                .positions
                .get(index as usize)
                .copied()
                .unwrap_or(Vec3::ZERO);
            let key = (
                (position.x * 4096.0).round() as i64,
                (position.y * 4096.0).round() as i64,
                (position.z * 4096.0).round() as i64,
            );
            let id = *welded
                .entry(key)
                .or_insert_with(|| mesh.add_point(position, Vec3::Y, Vec3::ONE, 1.0));
            indices[corner] = id;
        }
        if indices[0] != indices[1] && indices[1] != indices[2] && indices[2] != indices[0] {
            mesh.add_tri(indices[0], indices[1], indices[2]);
        }
    }
    // Make every connected piece consistently wound and facing outward, then
    // take smooth normals from the shared corners.
    let mut triangles: Vec<[u32; 3]> = mesh
        .indices
        .chunks_exact(3)
        .map(|tri| [tri[0], tri[1], tri[2]])
        .collect();
    let mut edge_faces: std::collections::HashMap<(u32, u32), Vec<(usize, bool)>> =
        std::collections::HashMap::new();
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
                let Some(neighbors) = edge_faces.get(&key) else {
                    continue;
                };
                for &(other, other_forward) in neighbors {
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
    if !mesh.positions.is_empty() {
        let bounds = mesh.bounds();
        let span = bounds.size().y.max(1e-4);
        for (index, position) in mesh.positions.iter().enumerate() {
            let t = ((position.y - bounds.min.y) / span).clamp(0.0, 1.0);
            let color = Vec3::new(0.025, 0.12, 0.42).lerp(Vec3::new(0.30, 0.66, 0.90), t);
            mesh.colors[index] = color;
        }
    }
    mesh.compute_normals();
    mesh.detail_attributes
        .floats
        .insert("fluid_surface".to_string(), vec![mesh.tri_count() as f32]);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Graph;
    use crate::nodes::{self, NodeKind};

    fn small_config(count: usize, seed: u32) -> FluidConfig {
        FluidConfig {
            container: Vec3::new(1.6, 1.6, 1.6),
            count,
            gravity: -9.8,
            viscosity: 0.05,
            surface_tension: 0.2,
            substeps: 1,
            pressure_iterations: 2,
            start_frame: 1,
            end_frame: 12,
            fps: 24.0,
            seed,
        }
    }

    fn source() -> FluidSource {
        FluidSource {
            box_size: Vec3::new(0.7, 0.6, 0.7),
            center: Vec3::new(0.0, 1.05, 0.0),
            seed: 2,
        }
    }

    #[test]
    fn source_makes_an_emitter_box_preview() {
        let kind = NodeKind::FluidSource;
        let mut values = nodes::defaults(kind);
        values.0[0] = nodes::Value::Vec3(Vec3::new(1.0, 0.8, 1.2));
        values.0[1] = nodes::Value::Vec3(Vec3::new(0.5, 1.5, -0.25));
        values.0[2] = nodes::Value::Int(4);
        let geometry = nodes::evaluate(kind, &[], &values);
        let emitter = geometry.fluid_source.as_ref().expect("emitter payload");
        assert_eq!(emitter.box_size, Vec3::new(1.0, 0.8, 1.2));
        assert_eq!(emitter.center, Vec3::new(0.5, 1.5, -0.25));
        assert_eq!(geometry.point_count(), 64);
        let bounds = geometry.bounds();
        assert!((bounds.size() - emitter.box_size).length() < 1e-4);
        assert_eq!(nodes::def(kind).label, "Fluid Source");
    }

    #[test]
    fn solve_falls_spreads_respects_walls_and_seed() {
        let config = small_config(140, 4);
        let source = source();
        let first = cook(&config, Some(&source), 1.0, "", false, false).expect("frame 1");
        assert_eq!(first.state.frame, 1);
        assert_eq!(first.state.point_count(), 140);
        assert_eq!(nodes::def(NodeKind::FluidSolve).label, "Fluid Solve");

        let later = cook(&config, Some(&source), 12.0, "", false, false).expect("frame 12");
        assert_eq!(later.state.frame, 12);
        let start_mean_y: f32 = first.state.positions.iter().map(|p| p.y).sum::<f32>()
            / first.state.point_count() as f32;
        let end_mean_y: f32 = later.state.positions.iter().map(|p| p.y).sum::<f32>()
            / later.state.point_count() as f32;
        assert!(
            end_mean_y < start_mean_y - 0.2,
            "gravity must make the fluid fall: {start_mean_y} -> {end_mean_y}"
        );
        let half = config.container * 0.5;
        let margin = later.state.radius * 0.8;
        for position in &later.state.positions {
            assert!(
                position.x.abs() <= half.x - margin + 1e-3
                    && position.z.abs() <= half.z - margin + 1e-3
                    && position.y >= margin - 1e-3
                    && position.y <= config.container.y - margin + 1e-3,
                "particle escaped the container: {position:?}"
            );
        }
        let spread_start = (first.state.positions[0] - first.state.positions[1]).length();
        assert!(spread_start.is_finite());

        let again = cook(&config, Some(&source), 12.0, "", false, false).expect("repeat");
        assert_eq!(
            later.state.positions, again.state.positions,
            "the same seed must give the same fluid"
        );
        let mut other = config.clone();
        other.seed = 9;
        let different = cook(&other, Some(&source), 12.0, "", false, false).expect("seed 9");
        assert_ne!(
            later.state.positions, different.state.positions,
            "a different seed must change the starting jitter"
        );
        assert_eq!(
            later.state.velocities.len(),
            later.state.positions.len(),
            "every particle keeps a velocity"
        );
    }

    #[test]
    fn viscosity_and_surface_tension_are_part_of_the_solve() {
        let source = source();
        let mut base = small_config(90, 3);
        base.end_frame = 8;
        base.viscosity = 0.0;
        base.surface_tension = 0.0;
        let loose = cook(&base, Some(&source), 8.0, "", false, false).expect("loose");

        let mut viscous = base.clone();
        viscous.viscosity = 0.8;
        let thick = cook(&viscous, Some(&source), 8.0, "", false, false).expect("thick");
        assert_ne!(loose.state.positions, thick.state.positions);
        let relative_motion = |state: &FluidState| -> f32 {
            let count = state.velocities.len() as f32;
            let mean = state.velocities.iter().copied().sum::<Vec3>() / count.max(1.0);
            state
                .velocities
                .iter()
                .map(|v| (*v - mean).length_squared())
                .sum::<f32>()
                / count.max(1.0)
        };
        assert!(
            relative_motion(&thick.state) < relative_motion(&loose.state),
            "viscosity must smooth relative motion: {} vs {}",
            relative_motion(&loose.state),
            relative_motion(&thick.state)
        );

        let mut tense = base.clone();
        tense.surface_tension = 1.5;
        let sticky = cook(&tense, Some(&source), 8.0, "", false, false).expect("sticky");
        assert_ne!(loose.state.positions, sticky.state.positions);
        let radius = |state: &FluidState| -> f32 {
            let count = state.positions.len() as f32;
            let centroid = state.positions.iter().copied().sum::<Vec3>() / count.max(1.0);
            state
                .positions
                .iter()
                .map(|p| (*p - centroid).length_squared())
                .sum::<f32>()
                / count.max(1.0)
        };
        assert!(
            radius(&sticky.state) < radius(&loose.state),
            "surface tension must pull the blob together: {} vs {}",
            radius(&loose.state),
            radius(&sticky.state)
        );
    }

    #[test]
    fn cache_bakes_and_resumes_to_the_same_state() {
        let directory = std::env::temp_dir().join(format!(
            "stream-fluid-cache-{}-{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        let path = directory.to_string_lossy().to_string();
        let mut config = small_config(80, 2);
        config.end_frame = 7;
        let source = source();
        let frames = bake(&config, Some(&source), &path).expect("bake");
        assert_eq!(frames, vec![1, 2, 3, 4, 5, 6, 7]);
        for frame in 1..=7 {
            assert!(state_path(&path, frame).exists(), "missing frame {frame}");
        }
        let full = cook(&config, Some(&source), 7.0, &path, false, false).expect("full cook");
        let resumed = cook(&config, Some(&source), 7.0, &path, true, false).expect("resumed");
        assert_eq!(resumed.resumed_from, Some(7));
        assert_eq!(resumed.stepped, 0);
        assert_eq!(resumed.state.positions, full.state.positions);
        assert_eq!(resumed.state.velocities, full.state.velocities);
        // Reading a frame from the middle of the cache matches the full run.
        let middle = cook(&config, Some(&source), 4.0, &path, true, false).expect("frame 4");
        let middle_full =
            cook(&config, Some(&source), 4.0, "", false, false).expect("frame 4 fresh");
        assert_eq!(middle.state.positions, middle_full.state.positions);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn fluid_to_points_and_surface_make_playable_geometry() {
        let config = small_config(100, 5);
        let source = source();
        let solved = cook(&config, Some(&source), 6.0, "", false, false).expect("cook");
        let raw = solve_geometry(&solved.state, None, solved.stepped);
        assert!(raw.fluid.is_some());
        let points = to_points_geometry(Some(&raw), 1.0, true);
        assert_eq!(points.point_count(), 100);
        let velocities = points.attributes.vectors.get("v").expect("v attribute");
        assert_eq!(velocities.len(), 100);
        assert_eq!(points.attributes.floats["speed"].len(), 100);
        assert!(points.pscale.iter().all(|scale| *scale > 0.0));
        assert!(points.colors.iter().any(|color| color.z > color.x));
        assert_eq!(nodes::def(NodeKind::FluidToPoints).label, "Fluid to Points");

        let surface = surface_geometry(Some(&points), 16, 0.30, 0.12);
        assert!(surface.tri_count() > 20, "surface must build triangles");
        assert!(surface.positions.iter().all(|p| p.is_finite()));
        assert_eq!(nodes::def(NodeKind::FluidSurface).label, "Fluid Surface");
    }

    #[test]
    fn a_scene_file_parses_and_evaluates_the_fluid_nodes() {
        let text = r#"{
            "app": "stream",
            "version": 2,
            "nodes": [
                {"title": "source", "kind": "FluidSource", "params": [
                    {"Vec3": [0.8, 0.7, 0.8]}, {"Vec3": [0.0, 1.1, 0.0]},
                    {"Int": 3}, {"Int": 2}
                ], "pos": [0.0, 0.0]},
                {"title": "solve", "kind": "FluidSolve", "params": [
                    {"Float": 1.0}, {"Int": 90}, {"Vec3": [1.8, 1.8, 1.8]},
                    {"Float": -9.8}, {"Float": 0.05}, {"Float": 0.2},
                    {"Int": 1}, {"Bool": false}, {"Int": 1}, {"Int": 10},
                    {"Float": 24.0}, {"Int": 3}, {"Int": 2},
                    {"Text": ""}, {"Bool": false}, {"Bool": false}
                ], "pos": [220.0, 0.0]},
                {"title": "points", "kind": "FluidToPoints", "params": [
                    {"Float": 1.0}, {"Bool": true}
                ], "pos": [440.0, 0.0]},
                {"title": "surface", "kind": "FluidSurface", "params": [
                    {"Int": 14}, {"Float": 0.30}, {"Float": 0.12}
                ], "pos": [660.0, 0.0]}
            ],
            "edges": [
                {"from": 0, "to": 1, "slot": 0},
                {"from": 1, "to": 2, "slot": 0},
                {"from": 2, "to": 3, "slot": 0}
            ],
            "display": 3
        }"#;
        let (mut graph, _) = Graph::from_scene_json(text).expect("scene parses");
        graph.set_frame(1.0);
        let early = graph.evaluate().expect("frame 1 evaluates");
        assert!(early.tri_count() > 0);
        graph.set_frame(8.0);
        let late = graph.evaluate().expect("frame 8 evaluates");
        assert!(late.tri_count() > 0);
        assert_ne!(early.positions[0], late.positions[0], "the fluid must move");
        let mut fresh = Graph::from_scene_json(text).expect("scene parses again").0;
        fresh.set_frame(8.0);
        let repeat = fresh.evaluate().expect("repeat");
        assert_eq!(
            late.positions, repeat.positions,
            "graph evaluation is deterministic"
        );
        assert!(late.normals.iter().all(|n| n.is_finite()));
    }
}
