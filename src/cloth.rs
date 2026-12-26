//! Position-based cloth solver: a triangle grid with distance constraints
//! (structural, shear and bending), pin sets, gravity, wind with a simple
//! deterministic noise, and collision against a ground plane and a sphere.
//!
//! The solver is deterministic: fixed substeps, fixed iteration order and a
//! seeded wind field. A frame is rebuilt from the start frame, or resumed from
//! a per-frame state file in the cache directory so the viewport can play back
//! baked frames.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::geometry::Geometry;
use crate::nodes::Values;

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

#[allow(dead_code)]
pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

pub fn clear_last_error() {
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
}

fn record_error(message: &str) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
}

/// Wind settings: a constant force plus deterministic smooth noise.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wind {
    /// Constant acceleration vector.
    pub force: Vec3,
    /// Amplitude of the noisy part.
    pub turbulence: f32,
    /// Spatial frequency of the noise.
    pub scale: f32,
    /// Time frequency of the noise.
    pub speed: f32,
    pub seed: u32,
}

impl Wind {
    /// Wind acceleration at a cloth point and time in seconds.
    pub fn force_at(&self, position: Vec3, time: f32) -> Vec3 {
        if self.turbulence <= 0.0 {
            return self.force;
        }
        let s = self.seed as f32 * 0.137 + 0.31;
        let phase = time * self.speed;
        let p = position * self.scale + Vec3::new(phase, phase * 0.73, phase * 1.31);
        let noise = Vec3::new(
            (p.y * 1.3 + s).sin() * (p.z * 0.9 + s * 1.7).cos(),
            (p.z * 1.1 + s * 2.1).sin() * (p.x * 1.4 + s * 0.3).cos(),
            (p.x * 0.8 + s * 1.3).sin() * (p.y * 1.2 + s * 0.9).cos(),
        );
        self.force + noise * self.turbulence
    }
}

/// Solver parameters read from the Cloth Solve node.
#[derive(Clone, Debug, PartialEq)]
pub struct ClothConfig {
    pub gravity: f32,
    pub stiffness: f32,
    pub iterations: u32,
    pub damping: f32,
    pub substeps: u32,
    pub fps: f32,
    pub start_frame: i32,
    pub end_frame: i32,
    pub ground: f32,
    pub sphere_center: Vec3,
    pub sphere_radius: f32,
    pub friction: f32,
    /// Extra constraints from Constraint Network geometry, in slot 2.
    pub extras: Vec<ClothExtra>,
    /// Pin constraints from Constraint Network geometry.
    pub pins: Vec<(usize, Vec3)>,
}

impl ClothConfig {
    pub fn from_values(p: &Values) -> Self {
        let start_frame = p.iv(8).max(1);
        Self {
            gravity: p.f(1),
            stiffness: p.f(2).clamp(0.02, 1.0),
            iterations: p.iv(3).clamp(1, 32) as u32,
            damping: p.f(4).clamp(0.0, 0.99),
            substeps: p.iv(5).clamp(1, 4) as u32,
            fps: p.f(6).clamp(1.0, 240.0),
            start_frame,
            end_frame: p.iv(9).max(start_frame),
            ground: p.f(10),
            sphere_center: p.v(11),
            sphere_radius: p.f(12).max(0.0),
            friction: p.f(13).clamp(0.0, 1.0),
            extras: Vec::new(),
            pins: Vec::new(),
        }
    }
}

/// The complete cloth state at one frame. Cache files store this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClothState {
    pub frame: i32,
    pub positions: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
    /// Broken glue constraints, one flag per extra constraint.
    #[serde(default)]
    pub broken: Vec<bool>,
}

/// Result of one cloth cook up to the requested frame.
#[derive(Clone, Debug)]
pub struct ClothCook {
    pub state: ClothState,
    pub resumed_from: Option<i32>,
    pub stepped: i32,
}

/// One distance constraint between two points.
#[derive(Clone, Debug)]
pub struct Constraint {
    pub a: u32,
    pub b: u32,
    pub rest: f32,
    pub stiffness: f32,
}

/// A constraint read from Constraint Network geometry: spring, glue or soft.
#[derive(Clone, Debug, PartialEq)]
pub struct ClothExtra {
    pub kind: u8,
    pub a: u32,
    pub b: i32,
    pub target: Vec3,
    pub rest: f32,
    pub stiffness: f32,
    pub break_distance: f32,
    pub falloff: f32,
}

/// Cloth Grid: a triangle grid in the XZ plane at `center.y`.
pub fn grid_geometry(p: &Values) -> Geometry {
    let width = p.f(0).abs().max(0.05);
    let depth = p.f(1).abs().max(0.05);
    let columns = p.iv(2).clamp(2, 128) as usize;
    let rows = p.iv(3).clamp(2, 128) as usize;
    let center = p.v(4);
    let mut out = Geometry::with_capacity(columns * rows, (columns - 1) * (rows - 1) * 2);
    let mut uvs = Vec::with_capacity(columns * rows);
    for j in 0..rows {
        for i in 0..columns {
            let u = i as f32 / (columns - 1) as f32;
            let v = j as f32 / (rows - 1) as f32;
            let position = Vec3::new(
                center.x + (u - 0.5) * width,
                center.y,
                center.z + (v - 0.5) * depth,
            );
            out.add_point(position, Vec3::Y, Vec3::new(0.72, 0.20, 0.15), 1.0);
            uvs.push(Vec3::new(u, v, 0.0));
        }
    }
    out.attributes.vectors.insert("uv".to_string(), uvs);
    out.attributes
        .floats
        .insert("pin".to_string(), vec![0.0; columns * rows]);
    for j in 0..rows - 1 {
        for i in 0..columns - 1 {
            let a = (j * columns + i) as u32;
            let b = a + 1;
            let c = a + columns as u32;
            let d = c + 1;
            out.add_tri(a, c, b);
            out.add_tri(b, c, d);
        }
    }
    out.compute_normals();
    out.detail_attributes
        .floats
        .insert("cloth_columns".to_string(), vec![columns as f32]);
    out.detail_attributes
        .floats
        .insert("cloth_rows".to_string(), vec![rows as f32]);
    out
}

/// Cloth Pin: mark a pin set on the cloth grid. Sets `pin` to 1 on the chosen
/// points and writes the same points to the named point group.
pub fn pin_geometry(input: Option<&Geometry>, set: usize, group: &str) -> Geometry {
    let Some(geometry) = input else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    let count = out.point_count();
    if count == 0 {
        return out;
    }
    let bounds = out.bounds();
    let size = bounds.size().max_element().max(1e-4);
    let tolerance = size * 1e-3 + 1e-5;
    let center = bounds.center();
    let mut selected: Vec<u32> = Vec::new();
    match set {
        0 => {
            for index in 0..count {
                let p = out.positions[index];
                let on_x = (p.x - bounds.min.x).abs() <= tolerance
                    || (p.x - bounds.max.x).abs() <= tolerance;
                let on_z = (p.z - bounds.min.z).abs() <= tolerance
                    || (p.z - bounds.max.z).abs() <= tolerance;
                if on_x && on_z {
                    selected.push(index as u32);
                }
            }
        }
        1 => {
            for index in 0..count {
                let p = out.positions[index];
                if (p.x - bounds.min.x).abs() <= tolerance
                    || (p.x - bounds.max.x).abs() <= tolerance
                    || (p.z - bounds.min.z).abs() <= tolerance
                    || (p.z - bounds.max.z).abs() <= tolerance
                {
                    selected.push(index as u32);
                }
            }
        }
        2 => {
            let mut best = 0usize;
            let mut best_distance = f32::INFINITY;
            for index in 0..count {
                let distance = (out.positions[index] - center).length_squared();
                if distance < best_distance {
                    best_distance = distance;
                    best = index;
                }
            }
            selected.push(best as u32);
        }
        3 => {
            for index in 0..count {
                let p = out.positions[index];
                if (p.z - bounds.min.z).abs() <= tolerance {
                    selected.push(index as u32);
                }
            }
        }
        _ => {
            for index in 0..count {
                let p = out.positions[index];
                if (p.x - bounds.min.x).abs() <= tolerance {
                    selected.push(index as u32);
                }
            }
        }
    }
    let pins = out
        .attributes
        .floats
        .entry("pin".to_string())
        .or_insert_with(|| vec![0.0; count]);
    pins.resize(count, 0.0);
    for &index in &selected {
        if let Some(slot) = pins.get_mut(index as usize) {
            *slot = 1.0;
        }
    }
    let name = if group.trim().is_empty() {
        "pin"
    } else {
        group.trim()
    };
    out.groups.points.insert(name.to_string(), selected.clone());
    let pinned = out
        .attributes
        .floats
        .get("pin")
        .map(|values| values.iter().filter(|value| **value >= 0.5).count())
        .unwrap_or(0);
    out.detail_attributes
        .floats
        .insert("pin_count".to_string(), vec![pinned as f32]);
    out
}

/// Wind node: a wind payload plus a small direction preview along the force.
pub fn wind_geometry(p: &Values) -> Geometry {
    let wind = Wind {
        force: p.v(0),
        turbulence: p.f(1).max(0.0),
        scale: p.f(2).max(0.01),
        speed: p.f(3),
        seed: p.iv(4).max(0) as u32,
    };
    let direction = wind.force.try_normalize().unwrap_or(Vec3::X);
    let length = (wind.force.length() + wind.turbulence * 0.5).clamp(0.2, 2.0) * 0.4;
    let mut out = Geometry::with_capacity(2, 0);
    let color = Vec3::new(0.35, 0.76, 0.86);
    out.add_point(Vec3::ZERO, Vec3::Y, color, 0.035);
    out.add_point(direction * length, Vec3::Y, color, 0.035);
    out.wind = Some(wind);
    out
}

/// Build the distance constraints from a cloth mesh: every triangle edge is a
/// structural or shear constraint, and every interior edge adds a bending
/// constraint between the two opposite vertices.
pub fn build_constraints(positions: &[Vec3], indices: &[u32], stiffness: f32) -> Vec<Constraint> {
    let mut edges: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
    for triangle in indices.chunks_exact(3) {
        let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
        for (u, v, opposite) in [(a, b, c), (b, c, a), (c, a, b)] {
            let key = if u < v { (u, v) } else { (v, u) };
            let list = edges.entry(key).or_default();
            if !list.contains(&opposite) {
                list.push(opposite);
            }
        }
    }
    let stiffness = stiffness.clamp(0.02, 1.0);
    let mut structural = Vec::with_capacity(edges.len());
    let mut bending = Vec::new();
    for ((a, b), opposites) in &edges {
        let (ia, ib) = (*a as usize, *b as usize);
        if ia >= positions.len() || ib >= positions.len() {
            continue;
        }
        let rest = (positions[ia] - positions[ib]).length();
        if rest > 1e-7 {
            structural.push(Constraint {
                a: *a,
                b: *b,
                rest,
                stiffness,
            });
        }
        if opposites.len() == 2 {
            let (o1, o2) = (opposites[0], opposites[1]);
            if o1 != o2 && (o1 as usize) < positions.len() && (o2 as usize) < positions.len() {
                let rest = (positions[o1 as usize] - positions[o2 as usize]).length();
                if rest > 1e-7 {
                    bending.push(Constraint {
                        a: o1,
                        b: o2,
                        rest,
                        stiffness: stiffness * 0.30,
                    });
                }
            }
        }
    }
    structural.extend(bending);
    structural
}

fn pinned_points(geometry: &Geometry) -> Vec<bool> {
    let count = geometry.point_count();
    if let Some(values) = geometry.attributes.floats.get("pin") {
        let mut pinned = vec![false; count];
        for (index, value) in values.iter().take(count).enumerate() {
            pinned[index] = *value >= 0.5;
        }
        return pinned;
    }
    let mut pinned = vec![false; count];
    if let Some(members) = geometry.groups.points.get("pin") {
        for &index in members {
            if (index as usize) < count {
                pinned[index as usize] = true;
            }
        }
    }
    pinned
}

fn step_frame(
    config: &ClothConfig,
    rest: &[Vec3],
    pinned: &[bool],
    constraints: &[Constraint],
    wind: Option<&Wind>,
    state: &mut ClothState,
) {
    let extras = &config.extras;
    let grabs = &config.pins;
    let count = state.positions.len();
    if count == 0 || pinned.len() != count {
        state.frame += 1;
        return;
    }
    if state.broken.len() != extras.len() {
        state.broken.resize(extras.len(), false);
    }
    let dynamic: Vec<Option<Vec3>> = {
        let mut list = vec![None; count];
        for &(index, target) in grabs {
            if index < count {
                list[index] = Some(target);
            }
        }
        list
    };
    let substeps = config.substeps.clamp(1, 4) as usize;
    let dt = 1.0 / (config.fps.max(1.0) * substeps as f32);
    let time = state.frame as f32 / config.fps.max(1.0);
    let keep = (1.0 - config.damping.clamp(0.0, 0.99)).powf(1.0 / substeps as f32);
    let iterations = config.iterations.clamp(1, 32) as usize;
    // A small skin keeps the cloth triangles outside the sphere and floor so
    // the two surfaces do not z-fight or poke through each other.
    let skin = 0.02f32;
    let radius = config.sphere_radius.max(0.0);
    let hit_radius = radius + skin;
    let floor_limit = config.ground + skin;
    let center = config.sphere_center;
    for _ in 0..substeps {
        let previous = state.positions.clone();
        for index in 0..count {
            if pinned[index] {
                state.positions[index] = rest[index];
                state.velocities[index] = Vec3::ZERO;
                continue;
            }
            if let Some(target) = dynamic[index] {
                state.positions[index] = target;
                state.velocities[index] = Vec3::ZERO;
                continue;
            }
            let mut acceleration = Vec3::new(0.0, config.gravity, 0.0);
            if let Some(wind) = wind {
                acceleration += wind.force_at(state.positions[index], time);
            }
            state.velocities[index] = state.velocities[index] * keep + acceleration * dt;
            state.positions[index] += state.velocities[index] * dt;
        }
        for _ in 0..iterations {
            for constraint in constraints {
                let ia = constraint.a as usize;
                let ib = constraint.b as usize;
                if ia >= count || ib >= count {
                    continue;
                }
                let wa = if pinned[ia] { 0.0 } else { 1.0 };
                let wb = if pinned[ib] { 0.0 } else { 1.0 };
                let total = wa + wb;
                if total <= 0.0 {
                    continue;
                }
                let delta = state.positions[ib] - state.positions[ia];
                let distance = delta.length();
                if distance < 1e-8 {
                    continue;
                }
                let correction = (distance - constraint.rest) / distance * constraint.stiffness;
                if wa > 0.0 {
                    state.positions[ia] += delta * (correction * wa / total);
                }
                if wb > 0.0 {
                    state.positions[ib] -= delta * (correction * wb / total);
                }
            }
            // Spring, glue and soft constraints from the Constraint Network.
            for (extra_index, extra) in extras.iter().enumerate() {
                if state.broken.get(extra_index).copied().unwrap_or(false) {
                    continue;
                }
                let ia = extra.a as usize;
                if ia >= count {
                    continue;
                }
                if extra.b >= 0 {
                    let ib = extra.b as usize;
                    if ib >= count || ia == ib {
                        continue;
                    }
                    if extra.kind == crate::constraints::GLUE
                        && extra.break_distance > 0.0
                        && !pinned[ia]
                        && !pinned[ib]
                        && dynamic[ia].is_none()
                        && dynamic[ib].is_none()
                    {
                        let distance = state.positions[ia].distance(state.positions[ib]);
                        if distance > extra.rest + extra.break_distance {
                            if let Some(slot) = state.broken.get_mut(extra_index) {
                                *slot = true;
                            }
                            continue;
                        }
                    }
                    let wa = if pinned[ia] || dynamic[ia].is_some() {
                        0.0
                    } else {
                        1.0
                    };
                    let wb = if pinned[ib] || dynamic[ib].is_some() {
                        0.0
                    } else {
                        1.0
                    };
                    let total = wa + wb;
                    if total <= 0.0 {
                        continue;
                    }
                    let delta = state.positions[ib] - state.positions[ia];
                    let distance = delta.length();
                    if distance < 1e-8 {
                        continue;
                    }
                    let stiffness = if extra.kind == crate::constraints::GLUE {
                        1.0
                    } else {
                        extra.stiffness.clamp(0.0, 1.0)
                    };
                    let correction = (distance - extra.rest) / distance * stiffness;
                    if wa > 0.0 {
                        state.positions[ia] += delta * (correction * wa / total);
                    }
                    if wb > 0.0 {
                        state.positions[ib] -= delta * (correction * wb / total);
                    }
                } else if extra.kind == crate::constraints::SOFT {
                    if extra.falloff > 0.0 {
                        let center = rest[ia];
                        for j in 0..count {
                            if pinned[j] || dynamic[j].is_some() {
                                continue;
                            }
                            let distance = rest[j].distance(center);
                            if distance <= extra.falloff {
                                let weight = extra.stiffness.clamp(0.0, 1.0)
                                    * (1.0 - 0.5 * distance / extra.falloff);
                                state.positions[j] =
                                    state.positions[j].lerp(rest[j], weight.clamp(0.0, 1.0));
                            }
                        }
                    } else if !pinned[ia] && dynamic[ia].is_none() {
                        let weight = extra.stiffness.clamp(0.0, 1.0);
                        state.positions[ia] = state.positions[ia].lerp(extra.target, weight);
                    }
                }
            }
            // Collisions: ground plane and sphere.
            for index in 0..count {
                if pinned[index] {
                    state.positions[index] = rest[index];
                    continue;
                }
                if let Some(target) = dynamic[index] {
                    state.positions[index] = target;
                    continue;
                }
                let mut position = state.positions[index];
                let previous_position = previous[index];
                let grip = config.friction * 0.5;
                if position.y < floor_limit {
                    position.y = floor_limit;
                    position.x =
                        previous_position.x + (position.x - previous_position.x) * (1.0 - grip);
                    position.z =
                        previous_position.z + (position.z - previous_position.z) * (1.0 - grip);
                }
                if radius > 0.0 {
                    let offset = position - center;
                    let distance = offset.length();
                    if distance < hit_radius {
                        position = if distance > 1e-6 {
                            center + offset / distance * hit_radius
                        } else {
                            center + Vec3::Y * hit_radius
                        };
                        let normal = (position - center).normalize_or(Vec3::Y);
                        let step = position - previous_position;
                        let tangential = step - normal * step.dot(normal);
                        position -= tangential * grip;
                        let offset = position - center;
                        let distance = offset.length();
                        if distance < hit_radius && distance > 1e-6 {
                            position = center + offset / distance * hit_radius;
                        }
                    }
                }
                state.positions[index] = position;
            }
        }
        // Derive velocity from the constrained motion and apply contact
        // friction and damping.
        for index in 0..count {
            if pinned[index] {
                state.positions[index] = rest[index];
                state.velocities[index] = Vec3::ZERO;
                continue;
            }
            if let Some(target) = dynamic[index] {
                state.positions[index] = target;
                state.velocities[index] = Vec3::ZERO;
                continue;
            }
            let position = state.positions[index];
            let mut velocity = (position - previous[index]) / dt;
            if position.y <= floor_limit + 1e-4 && velocity.y < 0.0 {
                velocity.y = 0.0;
            }
            if radius > 0.0 {
                let offset = position - center;
                let distance = offset.length();
                if distance <= hit_radius + 1e-4 && distance > 1e-6 {
                    let normal = offset / distance;
                    let normal_speed = velocity.dot(normal).max(0.0);
                    let tangential = velocity - normal * velocity.dot(normal);
                    velocity = normal * normal_speed + tangential * (1.0 - config.friction);
                }
            }
            state.velocities[index] = velocity;
        }
    }
    state.frame += 1;
}

// ---- cache --------------------------------------------------------------------

/// `<directory>/cloth.0001.cloth`.
pub fn state_path(directory: &str, frame: i32) -> std::path::PathBuf {
    Path::new(directory).join(format!("cloth.{frame:04}.cloth"))
}

pub fn save_state(directory: &str, state: &ClothState) -> Result<(), String> {
    if directory.trim().is_empty() {
        return Err("Cloth Solve has no cache path; set one or turn Write off".to_string());
    }
    let path = state_path(directory, state.frame);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("Cloth Solve could not make {}: {error}", parent.display()))?;
    }
    let text = serde_json::to_string(state).map_err(|error| {
        format!(
            "Cloth Solve could not encode frame {}: {error}",
            state.frame
        )
    })?;
    std::fs::write(&path, text)
        .map_err(|error| format!("Cloth Solve could not write {}: {error}", path.display()))
}

pub fn load_state(directory: &str, frame: i32) -> Result<ClothState, String> {
    let path = state_path(directory, frame);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("Cloth Solve could not read {}: {error}", path.display()))?;
    let state: ClothState = serde_json::from_str(&text).map_err(|error| {
        format!(
            "Cloth Solve found a damaged cache file {}: {error}",
            path.display()
        )
    })?;
    if state.positions.len() != state.velocities.len() {
        return Err(format!(
            "Cloth Solve cache file {} has mismatched position and velocity counts",
            path.display()
        ));
    }
    Ok(state)
}

/// The newest saved state at or before `frame`.
pub fn latest_state(directory: &str, frame: i32) -> Option<(i32, ClothState)> {
    for candidate in (1..=frame).rev() {
        if state_path(directory, candidate).exists() {
            if let Ok(state) = load_state(directory, candidate) {
                return Some((candidate, state));
            }
        }
    }
    None
}

/// Simulate the cloth from the start frame to `target` (clamped to the frame
/// range). Resume reads the newest saved state at or before the target; Write
/// saves every stepped frame to the cache directory.
#[allow(clippy::too_many_arguments)]
pub fn cook(
    config: &ClothConfig,
    rest: &[Vec3],
    pinned: &[bool],
    constraints: &[Constraint],
    wind: Option<&Wind>,
    target: f32,
    cache: &str,
    resume: bool,
    write: bool,
) -> Result<ClothCook, String> {
    if (write || resume) && cache.trim().is_empty() {
        return Err(
            "Cloth Solve has no cache path; set one, or turn Write and Resume off".to_string(),
        );
    }
    let start = config.start_frame.max(1);
    let end = config.end_frame.max(start);
    let target_frame = (target.round() as i32).clamp(start, end);
    let count = rest.len();
    let initial = || ClothState {
        frame: start,
        positions: rest.to_vec(),
        velocities: vec![Vec3::ZERO; count],
        broken: vec![false; config.extras.len()],
    };
    let resumed = if resume {
        latest_state(cache, target_frame)
            .filter(|(_, state)| state.positions.len() == count && state.velocities.len() == count)
    } else {
        None
    };
    let (mut state, resumed_from) = match resumed {
        Some((frame, state)) => (state, Some(frame)),
        None => (initial(), None),
    };
    state.frame = state.frame.clamp(start, target_frame);
    let mut stepped = 0;
    if write && resumed_from.is_none() {
        save_state(cache, &state)?;
    }
    while state.frame < target_frame {
        step_frame(config, rest, pinned, constraints, wind, &mut state);
        stepped += 1;
        if write {
            save_state(cache, &state)?;
        }
    }
    Ok(ClothCook {
        state,
        resumed_from,
        stepped,
    })
}

/// Bake every frame in the solver frame range to the cache directory.
#[allow(dead_code)]
pub fn bake(
    config: &ClothConfig,
    rest: &[Vec3],
    pinned: &[bool],
    constraints: &[Constraint],
    wind: Option<&Wind>,
    directory: &str,
) -> Result<Vec<i32>, String> {
    if directory.trim().is_empty() {
        return Err("Cloth Solve bake needs a cache path".to_string());
    }
    let start = config.start_frame.max(1);
    let end = config.end_frame.max(start);
    let mut state = ClothState {
        frame: start,
        positions: rest.to_vec(),
        velocities: vec![Vec3::ZERO; rest.len()],
        broken: vec![false; config.extras.len()],
    };
    save_state(directory, &state)?;
    let mut frames = vec![start];
    while state.frame < end {
        step_frame(config, rest, pinned, constraints, wind, &mut state);
        save_state(directory, &state)?;
        frames.push(state.frame);
    }
    Ok(frames)
}

// ---- geometry -----------------------------------------------------------------

/// Cloth Solve node evaluation: takes cloth geometry in slot 0 and optional
/// Wind geometry in slot 1, and outputs the draped cloth mesh.
pub fn solve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = inputs.first().copied().flatten() else {
        return Geometry::new();
    };
    if geometry.point_count() == 0 {
        return Geometry::new();
    }
    let wind = inputs
        .get(1)
        .copied()
        .flatten()
        .and_then(|wind_geometry| wind_geometry.wind.clone());
    let mut config = ClothConfig::from_values(p);
    let rest = &geometry.positions;
    let pinned = pinned_points(geometry);
    let constraints = build_constraints(rest, &geometry.indices, config.stiffness);
    let parsed = inputs
        .get(2)
        .copied()
        .flatten()
        .map(crate::constraints::parse)
        .unwrap_or_default();
    for constraint in &parsed {
        let ia = constraint.a as usize;
        match constraint.kind {
            crate::constraints::PIN => {
                if ia < rest.len() {
                    config.pins.push((ia, constraint.target));
                }
            }
            crate::constraints::SPRING | crate::constraints::GLUE => {
                if constraint.b >= 0 && ia < rest.len() && (constraint.b as usize) < rest.len() {
                    config.extras.push(ClothExtra {
                        kind: constraint.kind,
                        a: constraint.a,
                        b: constraint.b,
                        target: constraint.target,
                        rest: constraint.rest_length,
                        stiffness: constraint.stiffness,
                        break_distance: constraint.break_distance,
                        falloff: constraint.falloff,
                    });
                }
            }
            crate::constraints::SOFT => {
                if ia < rest.len() {
                    config.extras.push(ClothExtra {
                        kind: constraint.kind,
                        a: constraint.a,
                        b: -1,
                        target: constraint.target,
                        rest: 0.0,
                        stiffness: constraint.stiffness,
                        break_distance: 0.0,
                        falloff: constraint.falloff,
                    });
                }
            }
            _ => {}
        }
    }
    let cache = p.string(14);
    let resume = p.bv(15);
    let write = p.bv(16);
    match cook(
        &config,
        rest,
        &pinned,
        &constraints,
        wind.as_ref(),
        p.f(0),
        cache,
        resume,
        write,
    ) {
        Ok(result) => {
            clear_last_error();
            let mut out = geometry.clone();
            out.positions = result.state.positions.clone();
            out.attributes
                .vectors
                .insert("v".to_string(), result.state.velocities.clone());
            out.compute_normals();
            out.wind = None;
            out.fluid = None;
            out.fluid_source = None;
            let pinned_count = pinned.iter().filter(|value| **value).count();
            out.detail_attributes
                .floats
                .insert("cloth_frame".to_string(), vec![result.state.frame as f32]);
            out.detail_attributes
                .floats
                .insert("cloth_pinned".to_string(), vec![pinned_count as f32]);
            out.detail_attributes.floats.insert(
                "cloth_resumed".to_string(),
                vec![
                    result
                        .resumed_from
                        .map(|frame| frame as f32)
                        .unwrap_or(-1.0),
                ],
            );
            out.detail_attributes
                .floats
                .insert("cloth_stepped".to_string(), vec![result.stepped as f32]);
            let broken_links: Vec<(u32, u32)> = config
                .extras
                .iter()
                .enumerate()
                .filter(|(index, extra)| {
                    extra.kind == crate::constraints::GLUE
                        && result.state.broken.get(*index).copied().unwrap_or(false)
                })
                .map(|(_, extra)| (extra.a, extra.b.max(0) as u32))
                .collect();
            out.attributes.floats.insert(
                "broken".to_string(),
                crate::constraints::broken_points(geometry, &broken_links),
            );
            out.detail_attributes.floats.insert(
                "constraint_broken".to_string(),
                vec![broken_links.len() as f32],
            );
            out.detail_attributes
                .floats
                .insert("constraint_count".to_string(), vec![parsed.len() as f32]);
            out
        }
        Err(error) => {
            record_error(&error);
            Geometry::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Graph;
    use crate::nodes::{self, NodeKind, Value};

    fn grid_values(columns: i32, rows: i32, width: f32, depth: f32, center: Vec3) -> Values {
        let kind = NodeKind::ClothGrid;
        let mut values = nodes::defaults(kind);
        values.0[0] = Value::Float(width);
        values.0[1] = Value::Float(depth);
        values.0[2] = Value::Int(columns);
        values.0[3] = Value::Int(rows);
        values.0[4] = Value::Vec3(center);
        values
    }

    fn solve_values(frame: f32) -> Values {
        let kind = NodeKind::ClothSolve;
        let mut values = nodes::defaults(kind);
        values.0[0] = Value::Float(frame);
        values.0[1] = Value::Float(-9.8);
        values.0[2] = Value::Float(0.9);
        values.0[3] = Value::Int(6);
        values.0[4] = Value::Float(0.05);
        values.0[5] = Value::Int(2);
        values.0[6] = Value::Float(24.0);
        values.0[7] = Value::Bool(true);
        values.0[8] = Value::Int(1);
        values.0[9] = Value::Int(30);
        values.0[10] = Value::Float(0.0);
        values.0[11] = Value::Vec3(Vec3::new(0.0, 0.55, 0.0));
        values.0[12] = Value::Float(0.55);
        values.0[13] = Value::Float(0.4);
        values.0[14] = Value::Text(String::new());
        values.0[15] = Value::Bool(false);
        values.0[16] = Value::Bool(false);
        values
    }

    fn wind_values(force: Vec3, turbulence: f32, seed: i32) -> Values {
        let kind = NodeKind::Wind;
        let mut values = nodes::defaults(kind);
        values.0[0] = Value::Vec3(force);
        values.0[1] = Value::Float(turbulence);
        values.0[2] = Value::Float(1.6);
        values.0[3] = Value::Float(1.2);
        values.0[4] = Value::Int(seed);
        values
    }

    fn pinned_grid(
        columns: i32,
        rows: i32,
        width: f32,
        depth: f32,
        center: Vec3,
        set: usize,
    ) -> Geometry {
        let grid = nodes::evaluate(
            NodeKind::ClothGrid,
            &[],
            &grid_values(columns, rows, width, depth, center),
        );
        let kind = NodeKind::ClothPin;
        let mut pin = nodes::defaults(kind);
        pin.0[0] = Value::Enum(set);
        nodes::evaluate(kind, &[Some(&grid)], &pin)
    }

    #[test]
    fn cloth_grid_and_pin_sets_mark_the_right_points() {
        let grid = nodes::evaluate(
            NodeKind::ClothGrid,
            &[],
            &grid_values(5, 4, 2.0, 1.6, Vec3::new(0.0, 2.0, 0.0)),
        );
        assert_eq!(grid.point_count(), 20);
        assert_eq!(grid.tri_count(), 4 * 3 * 2);
        assert_eq!(grid.attributes.vectors["uv"].len(), 20);
        assert_eq!(grid.attributes.floats["pin"], vec![0.0; 20]);
        let bounds = grid.bounds();
        assert!((bounds.size().x - 2.0).abs() < 1e-4);
        assert!((bounds.size().z - 1.6).abs() < 1e-4);
        assert!((bounds.min.y - 2.0).abs() < 1e-4);
        assert_eq!(nodes::def(NodeKind::ClothGrid).label, "Cloth Grid");

        let expected = [(0usize, 4usize), (1, 14), (2, 1), (3, 5), (4, 4)];
        for (set, count) in expected {
            let pinned = pinned_grid(5, 4, 2.0, 1.6, Vec3::new(0.0, 2.0, 0.0), set);
            let pin = &pinned.attributes.floats["pin"];
            let marked = pin.iter().filter(|value| **value >= 0.5).count();
            assert_eq!(marked, count, "pin set {set} count");
            assert_eq!(
                pinned.detail_attributes.floats["pin_count"][0],
                count as f32
            );
            assert_eq!(pinned.groups.points["pin"].len(), count);
        }
        let corners = pinned_grid(5, 4, 2.0, 1.6, Vec3::new(0.0, 2.0, 0.0), 0);
        let corner_members = &corners.groups.points["pin"];
        assert_eq!(corner_members, &[0, 4, 15, 19]);
        assert_eq!(nodes::def(NodeKind::ClothPin).label, "Cloth Pin");
    }

    #[test]
    fn solve_drapes_over_sphere_and_ground_with_pins_held() {
        let grid = nodes::evaluate(
            NodeKind::ClothGrid,
            &[],
            &grid_values(13, 13, 2.8, 2.8, Vec3::new(0.0, 1.2, 0.0)),
        );
        let pin_kind = NodeKind::ClothPin;
        let mut pin = nodes::defaults(pin_kind);
        pin.0[0] = Value::Enum(2);
        let pinned = nodes::evaluate(pin_kind, &[Some(&grid)], &pin);
        let pinned_count = pinned.attributes.floats["pin"]
            .iter()
            .filter(|value| **value >= 0.5)
            .count();
        assert_eq!(pinned_count, 1, "the centre pin set pins one point");

        let kind = NodeKind::ClothSolve;
        let rest = nodes::evaluate(kind, &[Some(&pinned), None], &solve_values(1.0));
        assert_eq!(
            rest.positions, grid.positions,
            "frame 1 is the resting grid"
        );

        let draped = nodes::evaluate(kind, &[Some(&pinned), None], &solve_values(45.0));
        assert_eq!(draped.point_count(), 169);
        assert_eq!(draped.tri_count(), 288);
        assert!(draped.normals.iter().all(|normal| normal.is_finite()));
        let center = Vec3::new(0.0, 0.55, 0.0);
        let radius = 0.55;
        for index in 0..draped.point_count() {
            let before = grid.positions[index];
            let after = draped.positions[index];
            if pinned.attributes.floats["pin"][index] >= 0.5 {
                assert!(
                    (after - before).length() < 1e-3,
                    "pinned centre {index} moved: {before:?} -> {after:?}"
                );
            } else {
                assert!(
                    after.y >= -1e-3,
                    "cloth point {index} went through the ground: {after:?}"
                );
                let distance = (after - center).length();
                assert!(
                    distance >= radius - 1e-3,
                    "cloth point {index} entered the sphere: {distance}"
                );
            }
        }
        let mut moved_points = 0usize;
        let mut sphere_points = 0usize;
        let mut ground_points = 0usize;
        for (index, position) in draped.positions.iter().enumerate() {
            if pinned.attributes.floats["pin"][index] >= 0.5 {
                continue;
            }
            let before = grid.positions[index];
            if position.y < before.y - 0.15 {
                moved_points += 1;
            }
            let distance = (*position - center).length();
            if position.y > center.y + radius * 0.25 && distance <= radius + 0.10 {
                sphere_points += 1;
            }
            if position.y <= 0.05 {
                ground_points += 1;
            }
        }
        assert!(
            moved_points > 100,
            "cloth must fall and drape: {moved_points}"
        );
        assert!(
            sphere_points > 8,
            "cloth must lie over the top of the sphere: {sphere_points}"
        );
        assert!(
            ground_points > 10,
            "cloth sides must reach the ground: {ground_points}"
        );
        let repeat = nodes::evaluate(kind, &[Some(&pinned), None], &solve_values(45.0));
        assert_eq!(
            draped.positions, repeat.positions,
            "the solve is deterministic"
        );
        assert_eq!(nodes::def(NodeKind::ClothSolve).label, "Cloth Solve");
    }

    #[test]
    fn wind_is_constant_plus_seeded_noise_and_moves_the_cloth() {
        let kind = NodeKind::Wind;
        let windy = nodes::evaluate(kind, &[], &wind_values(Vec3::new(1.5, 0.0, 0.5), 0.8, 3));
        let wind = windy.wind.as_ref().expect("wind payload");
        assert_eq!(wind.force, Vec3::new(1.5, 0.0, 0.5));
        let calm = nodes::evaluate(kind, &[], &wind_values(Vec3::new(1.5, 0.0, 0.5), 0.0, 3));
        let calm_wind = calm.wind.as_ref().expect("calm wind");
        let point = Vec3::new(0.3, 1.2, -0.4);
        assert_eq!(calm_wind.force_at(point, 0.0), calm_wind.force);
        assert_eq!(calm_wind.force_at(point, 2.0), calm_wind.force);
        let a = wind.force_at(point, 0.0);
        let b = wind.force_at(point, 1.5);
        assert!((a - wind.force).length() <= wind.turbulence * 1.8 + 1e-4);
        assert_ne!(a, b, "the noise must vary with time");
        let mut other = wind.clone();
        other.seed = 11;
        assert_ne!(a, other.force_at(point, 0.0), "seed changes the noise");
        assert_eq!(a, wind.force_at(point, 0.0), "wind is deterministic");
        assert_eq!(nodes::def(NodeKind::Wind).label, "Wind");

        let grid = nodes::evaluate(
            NodeKind::ClothGrid,
            &[],
            &grid_values(9, 9, 1.6, 1.6, Vec3::new(0.0, 1.8, 0.0)),
        );
        let pin_kind = NodeKind::ClothPin;
        let mut pin = nodes::defaults(pin_kind);
        pin.0[0] = Value::Enum(3);
        let pinned = nodes::evaluate(pin_kind, &[Some(&grid)], &pin);
        let solve_kind = NodeKind::ClothSolve;
        let still = nodes::evaluate(solve_kind, &[Some(&pinned), None], &solve_values(10.0));
        let push = nodes::evaluate(kind, &[], &wind_values(Vec3::new(12.0, 0.0, 0.0), 0.5, 3));
        let blown = nodes::evaluate(
            solve_kind,
            &[Some(&pinned), Some(&push)],
            &solve_values(10.0),
        );
        let free = |geometry: &Geometry| -> Vec<usize> {
            (0..geometry.point_count())
                .filter(|index| pinned.attributes.floats["pin"][*index] < 0.5)
                .collect()
        };
        let indices = free(&still);
        let mean_x = |geometry: &Geometry| -> f32 {
            indices
                .iter()
                .map(|index| geometry.positions[*index].x)
                .sum::<f32>()
                / indices.len() as f32
        };
        assert!(
            mean_x(&blown) > mean_x(&still) + 0.05,
            "wind must push the cloth: {} vs {}",
            mean_x(&blown),
            mean_x(&still)
        );
        let repeat = nodes::evaluate(
            solve_kind,
            &[Some(&pinned), Some(&push)],
            &solve_values(10.0),
        );
        assert_eq!(
            blown.positions, repeat.positions,
            "wind solve is deterministic"
        );
        let push_other =
            nodes::evaluate(kind, &[], &wind_values(Vec3::new(12.0, 0.0, 0.0), 0.5, 9));
        let blown_other = nodes::evaluate(
            solve_kind,
            &[Some(&pinned), Some(&push_other)],
            &solve_values(10.0),
        );
        assert_ne!(
            blown.positions, blown_other.positions,
            "a different wind seed gives a different cloth"
        );
    }

    #[test]
    fn cache_bakes_and_resumes_to_the_same_state() {
        let directory = std::env::temp_dir().join(format!(
            "stream-cloth-cache-{}-{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        let path = directory.to_string_lossy().to_string();
        let grid = nodes::evaluate(
            NodeKind::ClothGrid,
            &[],
            &grid_values(8, 8, 1.4, 1.4, Vec3::new(0.0, 1.4, 0.0)),
        );
        let pin_kind = NodeKind::ClothPin;
        let mut pin = nodes::defaults(pin_kind);
        pin.0[0] = Value::Enum(0);
        let pinned = nodes::evaluate(pin_kind, &[Some(&grid)], &pin);
        let config = ClothConfig::from_values(&solve_values(1.0));
        let rest = &pinned.positions;
        let pins = pinned_points(&pinned);
        let constraints = build_constraints(rest, &pinned.indices, config.stiffness);
        let mut short = config.clone();
        short.end_frame = 7;
        let frames = bake(&short, rest, &pins, &constraints, None, &path).expect("bake");
        assert_eq!(frames, vec![1, 2, 3, 4, 5, 6, 7]);
        for frame in 1..=7 {
            assert!(state_path(&path, frame).exists(), "missing frame {frame}");
        }
        let full = cook(
            &short,
            rest,
            &pins,
            &constraints,
            None,
            7.0,
            &path,
            false,
            false,
        )
        .expect("full cook");
        let resumed = cook(
            &short,
            rest,
            &pins,
            &constraints,
            None,
            7.0,
            &path,
            true,
            false,
        )
        .expect("resumed");
        assert_eq!(resumed.resumed_from, Some(7));
        assert_eq!(resumed.stepped, 0);
        assert_eq!(resumed.state.positions, full.state.positions);
        assert_eq!(resumed.state.velocities, full.state.velocities);
        let middle = cook(
            &short,
            rest,
            &pins,
            &constraints,
            None,
            4.0,
            &path,
            true,
            false,
        )
        .expect("frame 4");
        let middle_full = cook(
            &short,
            rest,
            &pins,
            &constraints,
            None,
            4.0,
            "",
            false,
            false,
        )
        .expect("frame 4 fresh");
        assert_eq!(middle.state.positions, middle_full.state.positions);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_scene_file_parses_and_evaluates_the_cloth_nodes() {
        let text = r#"{
            "app": "stream",
            "version": 2,
            "nodes": [
                {"title": "grid", "kind": "ClothGrid", "params": [
                    {"Float": 1.6}, {"Float": 1.6}, {"Int": 9}, {"Int": 9},
                    {"Vec3": [0.0, 1.6, 0.0]}
                ], "pos": [0.0, 0.0]},
                {"title": "pin", "kind": "ClothPin", "params": [
                    {"Enum": 0}, {"Text": "pin"}
                ], "pos": [220.0, 0.0]},
                {"title": "wind", "kind": "Wind", "params": [
                    {"Vec3": [2.0, 0.0, 0.5]}, {"Float": 0.6}, {"Float": 1.5},
                    {"Float": 1.2}, {"Int": 4}
                ], "pos": [220.0, 140.0]},
                {"title": "solve", "kind": "ClothSolve", "params": [
                    {"Float": 1.0}, {"Float": -9.8}, {"Float": 0.9},
                    {"Int": 6}, {"Float": 0.05}, {"Int": 2}, {"Float": 24.0},
                    {"Bool": false}, {"Int": 1}, {"Int": 12}, {"Float": 0.0},
                    {"Vec3": [0.0, 0.6, 0.0]}, {"Float": 0.6}, {"Float": 0.4},
                    {"Text": ""}, {"Bool": false}, {"Bool": false}
                ], "pos": [440.0, 0.0]}
            ],
            "edges": [
                {"from": 0, "to": 1, "slot": 0},
                {"from": 1, "to": 3, "slot": 0},
                {"from": 2, "to": 3, "slot": 1}
            ],
            "display": 3
        }"#;
        let (mut graph, _) = Graph::from_scene_json(text).expect("scene parses");
        graph.set_frame(1.0);
        let early = graph.evaluate().expect("frame 1 evaluates");
        assert_eq!(early.point_count(), 81);
        assert_eq!(early.tri_count(), 128);
        graph.set_frame(10.0);
        let late = graph.evaluate().expect("frame 10 evaluates");
        assert_eq!(late.point_count(), 81);
        assert_ne!(
            early.positions, late.positions,
            "cloth must move with the frame"
        );
        let mut fresh = Graph::from_scene_json(text).expect("scene parses again").0;
        fresh.set_frame(10.0);
        let repeat = fresh.evaluate().expect("repeat");
        assert_eq!(
            late.positions, repeat.positions,
            "graph evaluation is deterministic"
        );
        assert!(late.normals.iter().all(|normal| normal.is_finite()));
    }

    #[test]
    fn constraint_network_pins_and_soft_grabs_cloth() {
        let grid = nodes::evaluate(
            NodeKind::ClothGrid,
            &[None],
            &grid_values(5, 5, 1.6, 1.6, Vec3::new(0.0, 1.8, 0.0)),
        );
        let mut grouped = grid.clone();
        grouped.groups.points.insert("grab".to_string(), vec![0]);
        let mut pin_values = nodes::defaults(NodeKind::ConstraintNetwork);
        pin_values.0[crate::constraints::P_TYPE] = Value::Enum(crate::constraints::PIN as usize);
        pin_values.0[crate::constraints::P_GROUP] = Value::Text("grab".to_string());
        let pin_geo = nodes::evaluate(NodeKind::ConstraintNetwork, &[Some(&grouped)], &pin_values);
        assert_eq!(crate::constraints::parse(&pin_geo).len(), 1);
        let solve = NodeKind::ClothSolve;
        let pinned = nodes::evaluate(
            solve,
            &[Some(&grouped), None, Some(&pin_geo)],
            &solve_values(24.0),
        );
        assert!(
            pinned.positions[0].distance(grid.positions[0]) < 1e-3,
            "the Constraint Network pin must hold point 0 at its target"
        );
        assert!(
            pinned.positions[12].y < grid.positions[12].y - 0.03,
            "the rest of the cloth must fall"
        );

        let plain = nodes::evaluate(solve, &[Some(&grid), None, None], &solve_values(24.0));
        let mut soft_grouped = grid.clone();
        soft_grouped
            .groups
            .points
            .insert("soft".to_string(), vec![12]);
        let mut soft_values = nodes::defaults(NodeKind::ConstraintNetwork);
        soft_values.0[crate::constraints::P_TYPE] = Value::Enum(crate::constraints::SOFT as usize);
        soft_values.0[crate::constraints::P_GROUP] = Value::Text("soft".to_string());
        soft_values.0[crate::constraints::P_STIFFNESS] = Value::Float(0.95);
        soft_values.0[crate::constraints::P_FALLOFF] = Value::Float(0.45);
        let soft_geo = nodes::evaluate(
            NodeKind::ConstraintNetwork,
            &[Some(&soft_grouped)],
            &soft_values,
        );
        let soft = nodes::evaluate(
            solve,
            &[Some(&soft_grouped), None, Some(&soft_geo)],
            &solve_values(24.0),
        );
        assert!(
            soft.positions[12].y > plain.positions[12].y + 0.05,
            "the soft grab with falloff must hold its grabbed region closer to rest"
        );
    }
}
