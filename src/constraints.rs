//! Constraint geometry: one point per constraint, with the constraint type and
//! its settings stored as ordinary point attributes. The Constraint Network
//! SOP writes this geometry; the RBD Solve and Cloth Solve nodes read it from
//! their third input, so constraints save with the scene as node parameters and
//! travel to the solvers as geometry.

use std::collections::BTreeSet;

use glam::Vec3;

use crate::geometry::Geometry;
use crate::nodes::Values;

pub const PIN: u8 = 0;
pub const HINGE: u8 = 1;
pub const SPRING: u8 = 2;
pub const GLUE: u8 = 3;
pub const SOFT: u8 = 4;

/// Parameter indices of the Constraint Network SOP, in sheet order.
pub const P_TYPE: usize = 0;
pub const P_GROUP: usize = 1;
pub const P_MAX_DISTANCE: usize = 2;
pub const P_STIFFNESS: usize = 3;
pub const P_DAMPING: usize = 4;
pub const P_BREAK_IMPULSE: usize = 5;
pub const P_BREAK_DISTANCE: usize = 6;
pub const P_AXIS: usize = 7;
pub const P_ANGLE_MIN: usize = 8;
pub const P_ANGLE_MAX: usize = 9;
pub const P_TARGET_POINT: usize = 10;
pub const P_FALLOFF: usize = 11;

/// One constraint read from constraint geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct Constraint {
    pub kind: u8,
    /// Target point or rigid piece id.
    pub a: u32,
    /// Second target for a pair constraint, or -1 for a single target.
    pub b: i32,
    /// Rest position (single constraints) or hinge/soft goal.
    pub target: Vec3,
    pub rest_length: f32,
    pub stiffness: f32,
    pub damping: f32,
    pub break_impulse: f32,
    pub break_distance: f32,
    pub angle_min: f32,
    pub angle_max: f32,
    pub axis: Vec3,
    pub falloff: f32,
}

impl Constraint {
    pub fn is_pair(&self) -> bool {
        self.b >= 0 && matches!(self.kind, SPRING | GLUE)
    }
}

fn float_attr(geometry: &Geometry, name: &str, index: usize) -> Option<f32> {
    geometry
        .attributes
        .floats
        .get(name)
        .and_then(|column| column.get(index))
        .copied()
}

fn vector_attr(geometry: &Geometry, name: &str, index: usize) -> Vec3 {
    geometry
        .attributes
        .vectors
        .get(name)
        .and_then(|column| column.get(index))
        .copied()
        .unwrap_or(Vec3::ZERO)
}

/// Read the constraint list from constraint geometry. A geometry without a
/// `constraint_type` column has no constraints.
pub fn parse(geometry: &Geometry) -> Vec<Constraint> {
    let Some(types) = geometry.attributes.floats.get("constraint_type") else {
        return Vec::new();
    };
    let count = types.len().min(geometry.point_count());
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        out.push(Constraint {
            kind: types[index].round().clamp(0.0, 4.0) as u8,
            a: float_attr(geometry, "constraint_a", index)
                .unwrap_or(0.0)
                .round()
                .max(0.0) as u32,
            b: float_attr(geometry, "constraint_b", index)
                .unwrap_or(-1.0)
                .round() as i32,
            target: vector_attr(geometry, "constraint_target", index),
            rest_length: float_attr(geometry, "constraint_rest_length", index).unwrap_or(0.0),
            stiffness: float_attr(geometry, "constraint_stiffness", index).unwrap_or(0.0),
            damping: float_attr(geometry, "constraint_damping", index).unwrap_or(0.0),
            break_impulse: float_attr(geometry, "constraint_breaking_impulse", index)
                .unwrap_or(0.0),
            break_distance: float_attr(geometry, "constraint_breaking_distance", index)
                .unwrap_or(0.0),
            angle_min: float_attr(geometry, "constraint_angle_min", index).unwrap_or(0.0),
            angle_max: float_attr(geometry, "constraint_angle_max", index).unwrap_or(0.0),
            axis: vector_attr(geometry, "constraint_axis", index),
            falloff: float_attr(geometry, "constraint_falloff", index).unwrap_or(0.0),
        });
    }
    out
}

/// The `broken` attribute written back on the solver result: one point per
/// source point, true where a broken glue constraint touches its piece/point.
pub fn broken_points(geometry: &Geometry, broken_links: &[(u32, u32)]) -> Vec<f32> {
    let mut out = vec![0.0; geometry.point_count()];
    if broken_links.is_empty() {
        return out;
    }
    let ranges = crate::fracture::piece_ranges(geometry);
    if ranges.len() > 1 {
        for (piece, indices) in &ranges {
            if broken_links.iter().any(|(a, b)| a == piece || b == piece) {
                for &index in indices {
                    if let Some(slot) = out.get_mut(index as usize) {
                        *slot = 1.0;
                    }
                }
            }
        }
    } else {
        for &(a, b) in broken_links {
            if let Some(slot) = out.get_mut(a as usize) {
                *slot = 1.0;
            }
            if let Some(slot) = out.get_mut(b as usize) {
                *slot = 1.0;
            }
        }
    }
    out
}

struct Target {
    id: u32,
    position: Vec3,
}

fn targets(input: &Geometry, group: &str) -> Vec<Target> {
    let ranges = crate::fracture::piece_ranges(input);
    let is_rigid = ranges.len() > 1;
    let group_members: Option<BTreeSet<u32>> = if group.trim().is_empty() {
        None
    } else if let Some(members) = input.groups.points.get(group.trim()) {
        Some(members.iter().copied().collect())
    } else {
        group
            .trim()
            .parse::<u32>()
            .ok()
            .map(|id| BTreeSet::from([id]))
    };
    let mut out = Vec::new();
    if is_rigid {
        for (id, indices) in &ranges {
            let mut sum = Vec3::ZERO;
            let mut count = 0usize;
            let mut in_group = group_members.is_none();
            for &index in indices {
                if let Some(&position) = input.positions.get(index as usize) {
                    sum += position;
                    count += 1;
                }
                if group_members
                    .as_ref()
                    .is_some_and(|members| members.contains(&index) || members.contains(&id))
                {
                    in_group = true;
                }
            }
            if count > 0 && in_group {
                out.push(Target {
                    id: *id,
                    position: sum / count as f32,
                });
            }
        }
    } else {
        for (index, position) in input.positions.iter().enumerate() {
            if group_members
                .as_ref()
                .is_none_or(|members| members.contains(&(index as u32)))
            {
                out.push(Target {
                    id: index as u32,
                    position: *position,
                });
            }
        }
    }
    out
}

fn edges(input: &Geometry) -> Vec<(u32, u32)> {
    let mut set = BTreeSet::new();
    for triangle in input.indices.chunks_exact(3) {
        let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if u != v && (u as usize) < input.point_count() && (v as usize) < input.point_count() {
                set.insert(if u < v { (u, v) } else { (v, u) });
            }
        }
    }
    set.into_iter().collect()
}

/// Constraint Network node: read the input geometry and its point group, and
/// output constraint geometry with one point per constraint and all settings as
/// point attributes.
pub fn constraint_geometry(input: Option<&Geometry>, p: &Values) -> Geometry {
    let Some(input) = input else {
        return Geometry::new();
    };
    if input.point_count() == 0 {
        return Geometry::new();
    }
    let kind = p.iv(P_TYPE).clamp(0, 4) as u8;
    let group = p.string(P_GROUP);
    let max_distance = p.f(P_MAX_DISTANCE).max(0.0);
    let stiffness = p.f(P_STIFFNESS).clamp(0.0, 10.0);
    let damping = p.f(P_DAMPING).clamp(0.0, 10.0);
    let break_impulse = p.f(P_BREAK_IMPULSE).max(0.0);
    let break_distance = p.f(P_BREAK_DISTANCE).max(0.0);
    let axis = p.v(P_AXIS).normalize_or(Vec3::Y);
    let angle_min = p.f(P_ANGLE_MIN).to_radians();
    let angle_max = p.f(P_ANGLE_MAX).to_radians().max(angle_min);
    let target_point = p.iv(P_TARGET_POINT);
    let falloff = p.f(P_FALLOFF).max(0.0);
    let selected = targets(input, group);
    let rigid = crate::fracture::piece_ranges(input).len() > 1;
    let mut constraints: Vec<Constraint> = Vec::new();
    if matches!(kind, SPRING | GLUE) {
        if rigid {
            for i in 0..selected.len() {
                for j in i + 1..selected.len() {
                    let distance = selected[i].position.distance(selected[j].position);
                    if max_distance <= 0.0 || distance <= max_distance {
                        constraints.push(Constraint {
                            kind,
                            a: selected[i].id,
                            b: selected[j].id as i32,
                            target: (selected[i].position + selected[j].position) * 0.5,
                            rest_length: distance,
                            stiffness,
                            damping,
                            break_impulse,
                            break_distance,
                            angle_min,
                            angle_max,
                            axis,
                            falloff,
                        });
                    }
                }
            }
        } else {
            let members: BTreeSet<u32> = selected.iter().map(|target| target.id).collect();
            for (a, b) in edges(input) {
                if !members.contains(&a) || !members.contains(&b) {
                    continue;
                }
                let distance = input.positions[a as usize].distance(input.positions[b as usize]);
                if max_distance > 0.0 && distance > max_distance {
                    continue;
                }
                constraints.push(Constraint {
                    kind,
                    a,
                    b: b as i32,
                    target: (input.positions[a as usize] + input.positions[b as usize]) * 0.5,
                    rest_length: distance,
                    stiffness,
                    damping,
                    break_impulse,
                    break_distance,
                    angle_min,
                    angle_max,
                    axis,
                    falloff,
                });
            }
            if constraints.is_empty() && selected.len() > 1 {
                for i in 0..selected.len() {
                    for j in i + 1..selected.len() {
                        let distance = selected[i].position.distance(selected[j].position);
                        if max_distance > 0.0 && distance > max_distance {
                            continue;
                        }
                        constraints.push(Constraint {
                            kind,
                            a: selected[i].id,
                            b: selected[j].id as i32,
                            target: (selected[i].position + selected[j].position) * 0.5,
                            rest_length: distance,
                            stiffness,
                            damping,
                            break_impulse,
                            break_distance,
                            angle_min,
                            angle_max,
                            axis,
                            falloff,
                        });
                    }
                }
            }
        }
    } else {
        for target in &selected {
            let goal = if target_point >= 0 {
                if rigid {
                    selected
                        .iter()
                        .find(|candidate| candidate.id == target_point as u32)
                        .map_or(target.position, |candidate| candidate.position)
                } else {
                    input
                        .positions
                        .get(target_point as usize)
                        .copied()
                        .unwrap_or(target.position)
                }
            } else {
                target.position
            };
            constraints.push(Constraint {
                kind,
                a: target.id,
                b: -1,
                target: goal,
                rest_length: 0.0,
                stiffness,
                damping,
                break_impulse,
                break_distance,
                angle_min,
                angle_max,
                axis,
                falloff,
            });
        }
    }

    let count = constraints.len();
    let mut out = Geometry::with_capacity(count, 0);
    let mut types = Vec::with_capacity(count);
    let mut a_values = Vec::with_capacity(count);
    let mut b_values = Vec::with_capacity(count);
    let mut goals = Vec::with_capacity(count);
    let mut axes = Vec::with_capacity(count);
    let mut rest_lengths = Vec::with_capacity(count);
    let mut stiffnesses = Vec::with_capacity(count);
    let mut dampings = Vec::with_capacity(count);
    let mut break_impulses = Vec::with_capacity(count);
    let mut break_distances = Vec::with_capacity(count);
    let mut angle_mins = Vec::with_capacity(count);
    let mut angle_maxs = Vec::with_capacity(count);
    let mut falloffs = Vec::with_capacity(count);
    let mut broken = Vec::with_capacity(count);
    let mut pins = 0usize;
    let mut hinges = 0usize;
    let mut springs = 0usize;
    let mut glues = 0usize;
    let mut softs = 0usize;
    for constraint in &constraints {
        match constraint.kind {
            PIN => pins += 1,
            HINGE => hinges += 1,
            SPRING => springs += 1,
            GLUE => glues += 1,
            _ => softs += 1,
        }
        let color = match constraint.kind {
            PIN => Vec3::new(1.0, 0.32, 0.28),
            HINGE => Vec3::new(0.98, 0.72, 0.22),
            SPRING => Vec3::new(0.28, 0.82, 0.98),
            GLUE => Vec3::new(0.94, 0.44, 0.86),
            _ => Vec3::new(0.42, 0.94, 0.52),
        };
        let position = if constraint.is_pair() {
            constraint.target
        } else {
            constraint.target
        };
        out.add_point(position, Vec3::Y, color, 0.09);
        types.push(constraint.kind as f32);
        a_values.push(constraint.a as f32);
        b_values.push(constraint.b as f32);
        goals.push(constraint.target);
        axes.push(constraint.axis);
        rest_lengths.push(constraint.rest_length);
        stiffnesses.push(constraint.stiffness);
        dampings.push(constraint.damping);
        break_impulses.push(constraint.break_impulse);
        break_distances.push(constraint.break_distance);
        angle_mins.push(constraint.angle_min);
        angle_maxs.push(constraint.angle_max);
        falloffs.push(constraint.falloff);
        broken.push(0.0);
    }
    out.attributes
        .floats
        .insert("constraint_type".into(), types);
    out.attributes
        .floats
        .insert("constraint_a".into(), a_values);
    out.attributes
        .floats
        .insert("constraint_b".into(), b_values);
    out.attributes
        .floats
        .insert("constraint_rest_length".into(), rest_lengths);
    out.attributes
        .floats
        .insert("constraint_stiffness".into(), stiffnesses);
    out.attributes
        .floats
        .insert("constraint_damping".into(), dampings);
    out.attributes
        .floats
        .insert("constraint_breaking_impulse".into(), break_impulses);
    out.attributes
        .floats
        .insert("constraint_breaking_distance".into(), break_distances);
    out.attributes
        .floats
        .insert("constraint_angle_min".into(), angle_mins);
    out.attributes
        .floats
        .insert("constraint_angle_max".into(), angle_maxs);
    out.attributes
        .floats
        .insert("constraint_falloff".into(), falloffs);
    out.attributes.floats.insert("broken".into(), broken);
    out.attributes
        .vectors
        .insert("constraint_target".into(), goals);
    out.attributes
        .vectors
        .insert("constraint_axis".into(), axes);
    out.detail_attributes
        .floats
        .insert("constraint_count".into(), vec![count as f32]);
    out.detail_attributes
        .floats
        .insert("constraint_pin".into(), vec![pins as f32]);
    out.detail_attributes
        .floats
        .insert("constraint_hinge".into(), vec![hinges as f32]);
    out.detail_attributes
        .floats
        .insert("constraint_spring".into(), vec![springs as f32]);
    out.detail_attributes
        .floats
        .insert("constraint_glue".into(), vec![glues as f32]);
    out.detail_attributes
        .floats
        .insert("constraint_soft".into(), vec![softs as f32]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::{self, NodeKind};

    fn cloth_grid() -> Geometry {
        let mut values = nodes::defaults(NodeKind::ClothGrid);
        values.0[0] = nodes::Value::Float(1.0);
        values.0[1] = nodes::Value::Float(1.0);
        values.0[2] = nodes::Value::Int(3);
        values.0[3] = nodes::Value::Int(3);
        nodes::evaluate(NodeKind::ClothGrid, &[None], &values)
    }

    fn constraint_values(kind: i32) -> Values {
        let mut values = nodes::defaults(NodeKind::ConstraintNetwork);
        values.0[P_TYPE] = nodes::Value::Enum(kind as usize);
        values
    }

    #[test]
    fn constraint_network_writes_spring_and_glue_edges() {
        let grid = cloth_grid();
        let spring = nodes::evaluate(
            NodeKind::ConstraintNetwork,
            &[Some(&grid)],
            &constraint_values(SPRING as i32),
        );
        assert_eq!(
            spring.detail_attributes.floats["constraint_spring"][0] as usize,
            16
        );
        let parsed = parse(&spring);
        assert_eq!(parsed.len(), 16);
        assert!(
            parsed
                .iter()
                .all(|c| c.kind == SPRING && c.rest_length > 0.0)
        );
        let glue = nodes::evaluate(
            NodeKind::ConstraintNetwork,
            &[Some(&grid)],
            &constraint_values(GLUE as i32),
        );
        assert_eq!(parse(&glue).len(), 16);
        assert_eq!(glue.attributes.floats["broken"].len(), 16);
    }

    #[test]
    fn constraint_network_writes_single_target_constraints() {
        let grid = cloth_grid();
        let mut values = constraint_values(PIN as i32);
        values.0[P_GROUP] = nodes::Value::Text("first".to_string());
        let mut grouped = grid.clone();
        grouped.groups.points.insert("first".to_string(), vec![0]);
        let pin = nodes::evaluate(NodeKind::ConstraintNetwork, &[Some(&grouped)], &values);
        let parsed = parse(&pin);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].kind, PIN);
        assert_eq!(parsed[0].a, 0);
        assert!(parsed[0].target.distance(grid.positions[0]) < 1e-5);
        let mut hinge = constraint_values(HINGE as i32);
        hinge.0[P_GROUP] = nodes::Value::Text("first".to_string());
        hinge.0[P_ANGLE_MIN] = nodes::Value::Float(-20.0);
        hinge.0[P_ANGLE_MAX] = nodes::Value::Float(35.0);
        let hinge_geo = nodes::evaluate(NodeKind::ConstraintNetwork, &[Some(&grouped)], &hinge);
        let parsed = parse(&hinge_geo);
        assert_eq!(parsed.len(), 1);
        assert!((parsed[0].angle_min - (-20.0f32).to_radians()).abs() < 1e-5);
        assert!((parsed[0].angle_max - 35.0f32.to_radians()).abs() < 1e-5);
        assert_eq!(parsed[0].axis, Vec3::Y);
        let mut soft = constraint_values(SOFT as i32);
        soft.0[P_GROUP] = nodes::Value::Text("first".to_string());
        soft.0[P_FALLOFF] = nodes::Value::Float(0.5);
        let soft_geo = nodes::evaluate(NodeKind::ConstraintNetwork, &[Some(&grouped)], &soft);
        assert_eq!(parse(&soft_geo)[0].falloff, 0.5);
        assert_eq!(
            nodes::def(NodeKind::ConstraintNetwork).label,
            "Constraint Network"
        );
    }
}
