//! Effects systems that were missing from the SOP library: a crowd steering
//! solver and an automatic rig with linear blend skinning. The MPM snow, sand
//! and mud solver and the tetrahedral FEM soft body moved to `src/softbody.rs`
//! as full SOP solvers with colliders, material presets and CFL control.
//!
//! Every solver is deterministic. The state at time `t` is rebuilt from t = 0
//! with fixed substeps, so scrubbing and playback give the same result every
//! time. They write ordinary `Geometry` points or triangles, so the rest of the
//! SOP library can consume their output without a second mesh type.

use glam::{Mat3, Vec2, Vec3};

use crate::geometry::{self, Geometry};

fn hash01(mut value: u32, seed: u32) -> f32 {
    value = value.wrapping_add(seed).wrapping_mul(0x9e37_79b9);
    value ^= value >> 16;
    value = value.wrapping_mul(0x85eb_ca6b);
    value ^= value >> 13;
    (value & 0x00ff_ffff) as f32 / 0x0100_0000 as f32
}

// ---- crowd ----------------------------------------------------------------

struct HeightField {
    min: Vec2,
    size: Vec2,
    cells: usize,
    heights: Vec<f32>,
}

impl HeightField {
    fn from_geometry(geo: &Geometry) -> Option<Self> {
        if geo.positions.is_empty() {
            return None;
        }
        let bounds = geo.bounds();
        let min = Vec2::new(bounds.min.x, bounds.min.z);
        let size = Vec2::new(bounds.size().x, bounds.size().z).max(Vec2::splat(0.001));
        let cells = 64usize;
        let mut heights = vec![f32::NEG_INFINITY; (cells + 1) * (cells + 1)];
        for point in &geo.positions {
            let u = ((point.x - min.x) / size.x).clamp(0.0, 1.0);
            let v = ((point.z - min.y) / size.y).clamp(0.0, 1.0);
            let x = (u * cells as f32).round() as usize;
            let y = (v * cells as f32).round() as usize;
            let slot = &mut heights[y * (cells + 1) + x];
            *slot = slot.max(point.y);
        }
        // Fill empty cells from their neighbours so a sparse input still makes
        // a continuous walking surface.
        for _ in 0..4 {
            let previous = heights.clone();
            for y in 0..=cells {
                for x in 0..=cells {
                    let index = y * (cells + 1) + x;
                    if previous[index].is_finite() {
                        continue;
                    }
                    let mut sum = 0.0;
                    let mut count = 0;
                    for dy in -1..=1i32 {
                        for dx in -1..=1i32 {
                            let nx = x as i32 + dx;
                            let ny = y as i32 + dy;
                            if nx < 0 || ny < 0 || nx > cells as i32 || ny > cells as i32 {
                                continue;
                            }
                            let value = previous[ny as usize * (cells + 1) + nx as usize];
                            if value.is_finite() {
                                sum += value;
                                count += 1;
                            }
                        }
                    }
                    if count > 0 {
                        heights[index] = sum / count as f32;
                    }
                }
            }
        }
        for value in &mut heights {
            if !value.is_finite() {
                *value = 0.0;
            }
        }
        Some(Self {
            min,
            size,
            cells,
            heights,
        })
    }

    fn height(&self, x: f32, z: f32) -> f32 {
        let u = ((x - self.min.x) / self.size.x).clamp(0.0, 1.0) * self.cells as f32;
        let v = ((z - self.min.y) / self.size.y).clamp(0.0, 1.0) * self.cells as f32;
        let x0 = u.floor() as usize;
        let y0 = v.floor() as usize;
        let x1 = (x0 + 1).min(self.cells);
        let y1 = (y0 + 1).min(self.cells);
        let tx = u - x0 as f32;
        let ty = v - y0 as f32;
        let at = |x: usize, y: usize| self.heights[y * (self.cells + 1) + x];
        let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
        let bottom = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
        top * (1.0 - ty) + bottom * ty
    }
}

/// Crowd agents with seek, arrive and separation steering. Terrain is an
/// optional input: agents walk on its height field, or on the ground plane.
pub fn crowd(
    terrain: Option<&Geometry>,
    time: f32,
    agents: u32,
    radius: f32,
    goal: Vec3,
    speed: f32,
    separation: f32,
    seed: u32,
) -> Geometry {
    let count = agents.clamp(1, 2_000) as usize;
    let radius = radius.clamp(0.1, 100.0);
    let speed = speed.clamp(0.0, 20.0);
    let separation = separation.clamp(0.0, 10.0);
    let field = terrain.and_then(HeightField::from_geometry);
    let height = |x: f32, z: f32| field.as_ref().map_or(0.0, |field| field.height(x, z));
    let mut positions = Vec::with_capacity(count);
    let mut velocities = vec![Vec3::ZERO; count];
    for index in 0..count {
        let angle = index as f32 / count as f32 * std::f32::consts::TAU
            + (hash01(index as u32, seed) - 0.5) * 0.3;
        let ring = radius * (0.85 + hash01(index as u32, seed ^ 0x1234_5678) * 0.3);
        let x = angle.cos() * ring;
        let z = angle.sin() * ring;
        positions.push(Vec3::new(x, height(x, z), z));
    }
    if time > 0.0 {
        let steps = (time * 60.0).round().clamp(0.0, 600.0) as usize;
        let dt = 1.0 / 60.0;
        for _ in 0..steps {
            let mut steer = vec![Vec3::ZERO; count];
            for i in 0..count {
                let to_goal = Vec2::new(goal.x - positions[i].x, goal.z - positions[i].z);
                let distance = to_goal.length();
                if distance > 0.35 {
                    let desired = Vec3::new(to_goal.x, 0.0, to_goal.y).normalize_or_zero()
                        * speed
                        * (distance / 2.0).min(1.0);
                    steer[i] = desired - velocities[i] * 0.8;
                } else {
                    steer[i] = -velocities[i] * 1.4;
                }
            }
            if separation > 0.0 {
                for i in 0..count {
                    for j in i + 1..count {
                        let offset = positions[i] - positions[j];
                        let distance = offset.length();
                        if distance > 0.001 && distance < separation {
                            let push = offset / (distance * distance) * 0.25;
                            steer[i] += push;
                            steer[j] -= push;
                        }
                    }
                }
            }
            for i in 0..count {
                velocities[i] += steer[i] * dt;
                let max_speed = speed.max(0.1) * 1.4;
                if velocities[i].length() > max_speed {
                    velocities[i] = velocities[i].normalize_or_zero() * max_speed;
                }
                positions[i] += velocities[i] * dt;
                let ground = height(positions[i].x, positions[i].z);
                positions[i].y = ground;
            }
        }
    }
    let mut out = Geometry::with_capacity(count, 0);
    let mut velocity_attr = Vec::with_capacity(count);
    let mut heading_attr = Vec::with_capacity(count);
    let mut ids = Vec::with_capacity(count);
    let mut state = Vec::with_capacity(count);
    for (index, position) in positions.iter().enumerate() {
        let arrived = Vec2::new(position.x - goal.x, position.z - goal.z).length() < 0.6;
        let color = if arrived {
            Vec3::new(0.55, 0.85, 0.55)
        } else {
            Vec3::new(0.9, 0.62, 0.3)
        };
        // One marker per agent. Copy to Points can instance a body from
        // `pscale` and turn it along `heading`.
        out.add_point(*position, Vec3::Y, color, 0.35);
        let heading = if velocities[index].length_squared() > 1e-6 {
            Vec3::new(velocities[index].x, 0.0, velocities[index].z).normalize_or(Vec3::Z)
        } else {
            Vec3::Z
        };
        velocity_attr.push(velocities[index]);
        heading_attr.push(heading);
        ids.push(index as f32);
        state.push(if arrived { 1.0 } else { 0.0 });
    }
    out.attributes
        .vectors
        .insert("v".to_string(), velocity_attr);
    out.attributes
        .vectors
        .insert("heading".to_string(), heading_attr);
    out.attributes.floats.insert("agent_id".to_string(), ids);
    out.attributes.floats.insert("state".to_string(), state);
    out.detail_attributes
        .floats
        .insert("crowd_agents".to_string(), vec![count as f32]);
    out
}

// ---- rig ------------------------------------------------------------------

fn segment_distance(point: Vec3, a: Vec3, b: Vec3) -> f32 {
    let span = b - a;
    let length_squared = span.length_squared();
    if length_squared < 1e-8 {
        return point.distance(a);
    }
    let t = ((point - a).dot(span) / length_squared).clamp(0.0, 1.0);
    point.distance(a + span * t)
}

/// Automatic rigging: build a bone chain through the bounds, bind every point
/// to the nearest bones with an inverse-distance weight, and deform with linear
/// blend skinning. `bend` and `twist` are in degrees and spread along the chain.
pub fn rig(
    input: Option<&Geometry>,
    bones: u32,
    bend: f32,
    twist: f32,
    offset: Vec3,
    falloff: f32,
) -> Geometry {
    let Some(source) = input.filter(|geo| !geo.positions.is_empty()) else {
        return Geometry::new();
    };
    let mut out = source.clone();
    let count = bones.clamp(1, 32) as usize;
    let bounds = source.bounds();
    let bottom = Vec3::new(bounds.center().x, bounds.min.y, bounds.center().z);
    let top = Vec3::new(bounds.center().x, bounds.max.y, bounds.center().z);
    let span = top - bottom;
    let heads: Vec<Vec3> = (0..count)
        .map(|index| bottom + span * (index as f32 / count as f32))
        .collect();
    let tails: Vec<Vec3> = heads
        .iter()
        .enumerate()
        .map(|(index, _head)| {
            if index + 1 < count {
                heads[index + 1]
            } else {
                top
            }
        })
        .collect();
    let falloff = falloff.clamp(1.0, 12.0);
    let bend = bend.to_radians();
    let twist = twist.to_radians();
    // Every bone gets a cumulative fraction of the pose, so the chain bends as
    // a whole instead of each bone rotating independently.
    let transforms: Vec<glam::Mat4> = heads
        .iter()
        .enumerate()
        .map(|(index, head)| {
            let t = (index + 1) as f32 / count as f32;
            let rotation =
                glam::Mat4::from_rotation_y(twist * t) * glam::Mat4::from_rotation_x(bend * t);
            glam::Mat4::from_translation(*head) * rotation * glam::Mat4::from_translation(-*head)
        })
        .collect();
    let mut weights_out = Vec::with_capacity(out.point_count());
    let mut bones_out = Vec::with_capacity(out.point_count());
    for index in 0..out.point_count() {
        let point = source.positions[index];
        let mut weights = Vec::with_capacity(count);
        for bone in 0..count {
            let distance = segment_distance(point, heads[bone], tails[bone]);
            weights.push(1.0 / (distance + 0.05).powf(falloff));
        }
        let total: f32 = weights.iter().sum();
        let total = total.max(1e-8);
        let mut skinned = Vec3::ZERO;
        let mut dominant = 0usize;
        let mut dominant_weight = 0.0f32;
        for (bone, weight) in weights.iter().enumerate() {
            let normalized = weight / total;
            skinned += transforms[bone].transform_point3(point) * normalized;
            if normalized > dominant_weight {
                dominant = bone;
                dominant_weight = normalized;
            }
        }
        out.positions[index] = skinned + offset;
        weights_out.push(dominant_weight);
        bones_out.push(dominant as f32);
    }
    out.attributes
        .floats
        .insert("rig_weight".to_string(), weights_out);
    out.attributes
        .floats
        .insert("rig_bone".to_string(), bones_out);
    out.compute_normals();
    out.detail_attributes
        .floats
        .insert("rig_bones".to_string(), vec![count as f32]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_finite(geo: &Geometry) {
        for point in &geo.positions {
            assert!(point.is_finite(), "non-finite point {point:?}");
        }
    }

    #[test]
    fn crowd_seeks_the_goal_and_keeps_its_distance() {
        let goal = Vec3::new(0.0, 0.0, 0.0);
        let start = crowd(None, 0.0, 24, 5.0, goal, 2.0, 0.8, 4);
        assert_eq!(start.detail_attributes.floats["crowd_agents"], vec![24.0]);
        let heading = &start.attributes.vectors["heading"][0];
        assert!(
            (heading.length() - 1.0).abs() < 1e-5,
            "a moving agent has a unit heading"
        );
        let arrived = crowd(None, 6.0, 24, 5.0, goal, 2.5, 0.0, 4);
        let radius = arrived
            .positions
            .iter()
            .map(|point| Vec2::new(point.x, point.z).length())
            .fold(0.0f32, f32::max);
        assert!(radius < 1.5, "agents converge on the goal: {radius}");

        let spaced = crowd(None, 4.0, 20, 4.0, goal, 2.0, 1.2, 4);
        let mut closest = f32::INFINITY;
        let feet: Vec<Vec3> = spaced.positions.clone();
        for i in 0..feet.len() {
            for j in i + 1..feet.len() {
                closest = closest.min(feet[i].distance(feet[j]));
            }
        }
        assert!(closest > 0.35, "separation keeps agents apart: {closest}");
    }

    #[test]
    fn crowd_walks_on_a_terrain_height_field() {
        let terrain = crate::sop_labs::heightfield(6.0, 24, 1.0, 1.0, 2, 2, false);
        let result = crowd(Some(&terrain), 1.0, 10, 1.5, Vec3::ZERO, 1.0, 0.0, 2);
        let expected = HeightField::from_geometry(&terrain).unwrap();
        for (index, point) in result.positions.iter().enumerate() {
            let ground = expected.height(point.x, point.z);
            assert!(
                (point.y - ground).abs() < 0.4,
                "agent {index} at {point:?} should stand near {ground}"
            );
        }
    }

    #[test]
    fn rig_binds_every_point_and_deforms_the_top() {
        let source = geometry::box_mesh(Vec3::new(0.8, 2.0, 0.8), 3);
        let rest = rig(Some(&source), 4, 0.0, 0.0, Vec3::ZERO, 3.0);
        for (left, right) in rest.positions.iter().zip(&source.positions) {
            assert!((*left - *right).length() < 1e-5);
        }
        let weights = &rest.attributes.floats["rig_weight"];
        assert_eq!(weights.len(), source.point_count());
        assert!(weights.iter().all(|weight| *weight > 0.0 && *weight <= 1.0));

        let bent = rig(Some(&source), 4, 55.0, 0.0, Vec3::ZERO, 3.0);
        let top = source
            .positions
            .iter()
            .position(|point| point.y > 0.9)
            .expect("a top point");
        assert!(
            (bent.positions[top] - source.positions[top]).length() > 0.05,
            "the bend moves the top of the box"
        );
        let moved = rig(Some(&source), 4, 0.0, 0.0, Vec3::new(1.0, 0.0, 0.0), 3.0);
        for (left, right) in moved.positions.iter().zip(&source.positions) {
            assert!((*left - (*right + Vec3::X)).length() < 1e-5);
        }
    }

    #[test]
    fn rig_is_deterministic() {
        let source = geometry::sphere_mesh(0.6, 8);
        let a = rig(Some(&source), 3, 20.0, 10.0, Vec3::ZERO, 2.0);
        let b = rig(Some(&source), 3, 20.0, 10.0, Vec3::ZERO, 2.0);
        assert_eq!(a.positions, b.positions);
    }
}
