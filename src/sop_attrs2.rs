//! Attribute and group operators for the second SOP batch.

use std::collections::{HashMap, HashSet, VecDeque};

use glam::{Mat3, Vec3};

use crate::geometry::Geometry;
use crate::nodes::{NodeKind, Values};
use crate::sop_extra::{Builder, edges, float_column, primary, rebuild, slot, vector_column};

pub(crate) fn run(kind: NodeKind, inputs: &[Option<&Geometry>], p: &Values) -> Option<Geometry> {
    let input = primary(inputs);
    Some(match kind {
        NodeKind::AttributePromote => attribute_promote(input?, p.string(0), p.string(1)),
        NodeKind::AttributeSort => attribute_sort(input?, p.string(0), p.bv(1)),
        NodeKind::AttributeFade => attribute_fade(input?, p.string(0), p.f(1), p.f(2)),
        NodeKind::AttributeMirror => attribute_mirror(input?, p.string(0), p.ev(1)),
        NodeKind::AttributeCast => attribute_cast(input?, p.string(0), p.ev(1)),
        NodeKind::AttributeComposite => {
            attribute_composite(input?, p.string(0), p.string(1), p.string(2), p.string(3))
        }
        NodeKind::AttributeSwap => attribute_swap(input?, p.string(0), p.string(1)),
        NodeKind::AttributeCombine => {
            attribute_combine(slot(inputs, 0), slot(inputs, 1), p.string(0))?
        }
        NodeKind::AttributeExpression => attribute_expression(input?, p.string(0), p.f(1), p.f(2)),
        NodeKind::AttributeFill => attribute_fill(input?, p.string(0), p.f(1), p.string(2)),
        NodeKind::AttributeRemap => {
            attribute_remap(input?, p.string(0), p.f(1), p.f(2), p.f(3), p.f(4))
        }
        NodeKind::AttributeReorient => attribute_reorient(input?, p.string(0), p.v(1)),
        NodeKind::AttributeAdjustColor => attribute_color(input?, p.f(0), p.f(1)),
        NodeKind::DistanceAlongGeometry => distance_along(input?, p.iv(0), p.string(1)),
        NodeKind::DistanceFromGeometry => distance_from(input?, slot(inputs, 1)?, p.string(0)),
        NodeKind::Proximity => proximity(input?, slot(inputs, 1)?, p.string(0)),
        NodeKind::TransformByAttribute => transform_by_attribute(input?, p.string(0), p.f(1)),
        NodeKind::RestPosition => rest_position(input?, p.string(0)),
        NodeKind::BlastByAttribute => blast_by_attribute(input?, p.string(0), p.f(1)),
        NodeKind::AttributeTransferByUV => {
            attribute_transfer_by_uv(input?, slot(inputs, 1)?, p.string(0), p.string(1))
        }
        NodeKind::ExtractTransform => extract_transform(input?),
        NodeKind::GroupFindPath => group_find_path(input?, p.iv(0), p.iv(1), p.string(2)),
        NodeKind::GroupRange => group_range(input?, p.iv(0), p.iv(1), p.string(2)),
        NodeKind::GroupExpression => group_expression(input?, p.string(0), p.string(1), p.f(2)),
        NodeKind::GroupInvert => group_invert(input?, p.string(0)),
        NodeKind::GroupPromote => group_promote(input?, p.string(0), p.string(1)),
        NodeKind::GroupFromAttributeBoundary => {
            group_attribute_boundary(input?, p.string(0), p.f(1), p.string(2))
        }
        NodeKind::GroupsFromName => groups_from_attribute(input?, p.string(0)),
        _ => return None,
    })
}

fn add_group(geo: &mut Geometry, name: &str, mut members: Vec<u32>) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    members.retain(|index| (*index as usize) < geo.point_count());
    members.sort_unstable();
    members.dedup();
    geo.groups.points.insert(name.to_string(), members);
}

fn attribute_promote(source: &Geometry, name: &str, to: &str) -> Geometry {
    let mut out = source.clone();
    if name.trim().is_empty() || to.trim().is_empty() {
        return out;
    }
    if let Some(column) = source.attributes.floats.get(name.trim()) {
        out.attributes.vectors.insert(
            to.trim().to_string(),
            column.iter().map(|v| Vec3::splat(*v)).collect(),
        );
    } else if let Some(column) = source.attributes.vectors.get(name.trim()) {
        out.attributes.floats.insert(
            to.trim().to_string(),
            column.iter().map(|v| v.length()).collect(),
        );
    }
    out.attributes.remove(name.trim());
    out
}

fn attribute_sort(source: &Geometry, name: &str, descending: bool) -> Geometry {
    let values = float_column(source, name);
    if source.point_count() == 0 {
        return source.clone();
    }
    let mut order: Vec<usize> = (0..source.point_count()).collect();
    order.sort_by(|a, b| {
        let ordering = values[*a]
            .partial_cmp(&values[*b])
            .unwrap_or(std::cmp::Ordering::Equal);
        if descending {
            ordering.reverse()
        } else {
            ordering
        }
    });
    let mut remap = vec![0_u32; source.point_count()];
    let mut out = Geometry::with_capacity(source.point_count(), source.tri_count());
    for (new, old) in order.iter().enumerate() {
        remap[*old] = new as u32;
        out.add_point(
            source.positions[*old],
            source.normals.get(*old).copied().unwrap_or(Vec3::Y),
            source.colors.get(*old).copied().unwrap_or(Vec3::ONE),
            source.pscale.get(*old).copied().unwrap_or(1.0),
        );
    }
    for (name, column) in &source.attributes.floats {
        out.attributes.floats.insert(
            name.clone(),
            order
                .iter()
                .map(|old| column.get(*old).copied().unwrap_or(0.0))
                .collect(),
        );
    }
    for (name, column) in &source.attributes.vectors {
        out.attributes.vectors.insert(
            name.clone(),
            order
                .iter()
                .map(|old| column.get(*old).copied().unwrap_or(Vec3::ZERO))
                .collect(),
        );
    }
    for tri in source.indices.chunks_exact(3) {
        out.add_tri(
            remap.get(tri[0] as usize).copied().unwrap_or(0),
            remap.get(tri[1] as usize).copied().unwrap_or(0),
            remap.get(tri[2] as usize).copied().unwrap_or(0),
        );
    }
    for (name, members) in &source.groups.points {
        let mut mapped: Vec<u32> = members
            .iter()
            .filter_map(|index| remap.get(*index as usize).copied())
            .collect();
        mapped.sort_unstable();
        out.groups.points.insert(name.clone(), mapped);
    }
    // The triangle order is unchanged, so vertex columns and vertex groups
    // keep their corner indices. Edge groups follow the point remap.
    out.vertex_attributes = source.vertex_attributes.clone();
    out.vertex_groups = source.vertex_groups.clone();
    for (name, members) in &source.edge_groups.edges {
        let mut mapped: Vec<[u32; 2]> = members
            .iter()
            .filter_map(|edge| {
                let a = remap.get(edge[0] as usize).copied()?;
                let b = remap.get(edge[1] as usize).copied()?;
                Some(if a < b { [a, b] } else { [b, a] })
            })
            .collect();
        mapped.sort_unstable();
        mapped.dedup();
        out.edge_groups.edges.insert(name.clone(), mapped);
    }
    out
}

fn attribute_fade(source: &Geometry, name: &str, from: f32, to: f32) -> Geometry {
    let mut out = source.clone();
    let column = float_column(source, name);
    let range = (to - from).abs().max(1e-6);
    let faded: Vec<f32> = column
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let t = ((source.positions[index].length() - from) / range).clamp(0.0, 1.0);
            *value * (1.0 - t)
        })
        .collect();
    if let Some(target) = out.attributes.floats.get_mut(name.trim()) {
        *target = faded;
    } else {
        out.attributes.floats.insert(name.trim().to_string(), faded);
    }
    out
}

fn attribute_mirror(source: &Geometry, name: &str, axis: usize) -> Geometry {
    let mut out = source.clone();
    if let Some(column) = out.attributes.vectors.get_mut(name.trim()) {
        for value in column {
            match axis.min(2) {
                0 => value.x = -value.x,
                1 => value.y = -value.y,
                _ => value.z = -value.z,
            }
        }
    }
    out
}

fn attribute_cast(source: &Geometry, name: &str, mode: usize) -> Geometry {
    let mut out = source.clone();
    if mode == 0 {
        if let Some(column) = source.attributes.floats.get(name.trim()) {
            out.attributes.vectors.insert(
                name.trim().to_string(),
                column.iter().map(|v| Vec3::splat(*v)).collect(),
            );
        }
    } else if let Some(column) = source.attributes.vectors.get(name.trim()) {
        out.attributes.floats.insert(
            name.trim().to_string(),
            column.iter().map(|v| v.length()).collect(),
        );
    }
    out
}

fn attribute_composite(source: &Geometry, x: &str, y: &str, z: &str, to: &str) -> Geometry {
    let mut out = source.clone();
    if to.trim().is_empty() {
        return out;
    }
    let x = float_column(source, x);
    let y = float_column(source, y);
    let z = float_column(source, z);
    let combined: Vec<Vec3> = (0..source.point_count())
        .map(|index| {
            Vec3::new(
                x.get(index).copied().unwrap_or(0.0),
                y.get(index).copied().unwrap_or(0.0),
                z.get(index).copied().unwrap_or(0.0),
            )
        })
        .collect();
    out.attributes
        .vectors
        .insert(to.trim().to_string(), combined);
    out
}

fn attribute_swap(source: &Geometry, a: &str, b: &str) -> Geometry {
    let mut out = source.clone();
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() || b.is_empty() || a == b {
        return out;
    }
    if let (Some(first), Some(second)) = (
        out.attributes.floats.get(a).cloned(),
        out.attributes.floats.get(b).cloned(),
    ) {
        out.attributes.floats.insert(a.to_string(), second);
        out.attributes.floats.insert(b.to_string(), first);
    } else if let (Some(first), Some(second)) = (
        out.attributes.vectors.get(a).cloned(),
        out.attributes.vectors.get(b).cloned(),
    ) {
        out.attributes.vectors.insert(a.to_string(), second);
        out.attributes.vectors.insert(b.to_string(), first);
    }
    out
}

fn attribute_combine(
    target: Option<&Geometry>,
    source: Option<&Geometry>,
    prefix: &str,
) -> Option<Geometry> {
    let target = target?;
    let source = source?;
    let mut out = target.clone();
    let prefix = prefix.trim();
    for (name, column) in &source.attributes.floats {
        if column.len() != target.point_count() {
            continue;
        }
        let key = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}{name}")
        };
        out.attributes.floats.insert(key, column.clone());
    }
    for (name, column) in &source.attributes.vectors {
        if column.len() != target.point_count() {
            continue;
        }
        let key = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}{name}")
        };
        out.attributes.vectors.insert(key, column.clone());
    }
    Some(out)
}

fn attribute_expression(source: &Geometry, name: &str, gain: f32, bias: f32) -> Geometry {
    let mut out = source.clone();
    let column = float_column(source, name);
    let adjusted: Vec<f32> = column.iter().map(|value| *value * gain + bias).collect();
    out.attributes
        .floats
        .insert(name.trim().to_string(), adjusted);
    out
}

fn attribute_fill(source: &Geometry, name: &str, value: f32, group: &str) -> Geometry {
    let mut out = source.clone();
    if name.trim().is_empty() {
        return out;
    }
    let column = out
        .attributes
        .floats
        .entry(name.trim().to_string())
        .or_default();
    column.resize(source.point_count(), 0.0);
    let members: Vec<usize> = if group.trim().is_empty() {
        (0..source.point_count()).collect()
    } else {
        source
            .groups
            .points
            .get(group.trim())
            .map(|list| list.iter().map(|index| *index as usize).collect())
            .unwrap_or_default()
    };
    for index in members {
        if index < column.len() {
            column[index] = value;
        }
    }
    out
}

fn attribute_remap(
    source: &Geometry,
    name: &str,
    in_min: f32,
    in_max: f32,
    out_min: f32,
    out_max: f32,
) -> Geometry {
    let mut out = source.clone();
    let range = (in_max - in_min).abs().max(1e-6);
    let column = float_column(source, name);
    let mapped: Vec<f32> = column
        .iter()
        .map(|value| {
            let t =
                ((*value - in_min) / if in_max >= in_min { range } else { -range }).clamp(0.0, 1.0);
            out_min + (out_max - out_min) * t
        })
        .collect();
    out.attributes
        .floats
        .insert(name.trim().to_string(), mapped);
    out
}

fn attribute_reorient(source: &Geometry, name: &str, angles: Vec3) -> Geometry {
    let mut out = source.clone();
    let matrix = Mat3::from_rotation_z(angles.z.to_radians())
        * Mat3::from_rotation_y(angles.y.to_radians())
        * Mat3::from_rotation_x(angles.x.to_radians());
    if let Some(column) = out.attributes.vectors.get_mut(name.trim()) {
        for value in column {
            *value = matrix * *value;
        }
    }
    out
}

fn attribute_color(source: &Geometry, gain: f32, offset: f32) -> Geometry {
    let mut out = source.clone();
    for color in &mut out.colors {
        *color = (*color * gain + Vec3::splat(offset)).clamp(Vec3::ZERO, Vec3::ONE);
    }
    if let Some(column) = out.attributes.vectors.get_mut("Cd") {
        for value in column {
            *value = (*value * gain + Vec3::splat(offset)).clamp(Vec3::ZERO, Vec3::ONE);
        }
    }
    out
}

fn distance_along(source: &Geometry, start: i32, name: &str) -> Geometry {
    let count = source.point_count();
    let mut out = source.clone();
    if count == 0 {
        return out;
    }
    let start = start.clamp(0, count as i32 - 1) as usize;
    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (a, b) in edges(source) {
        adjacency[a as usize].push(b as usize);
        adjacency[b as usize].push(a as usize);
    }
    let mut distance = vec![f32::INFINITY; count];
    distance[start] = 0.0;
    let mut queue = VecDeque::from([start]);
    while let Some(point) = queue.pop_front() {
        for neighbour in &adjacency[point] {
            let step = source.positions[point].distance(source.positions[*neighbour]);
            if distance[*neighbour] > distance[point] + step {
                distance[*neighbour] = distance[point] + step;
                queue.push_back(*neighbour);
            }
        }
    }
    for value in &mut distance {
        if !value.is_finite() {
            *value = -1.0;
        }
    }
    out.attributes
        .floats
        .insert(name.trim().to_string(), distance);
    out
}

fn distance_from(target: &Geometry, source: &Geometry, name: &str) -> Geometry {
    let mut out = target.clone();
    if target.point_count().saturating_mul(source.point_count()) > 4_000_000 {
        return out;
    }
    let mut column = Vec::with_capacity(target.point_count());
    for point in &target.positions {
        let mut best = f32::INFINITY;
        for candidate in &source.positions {
            best = best.min(point.distance_squared(*candidate));
        }
        column.push(best.sqrt());
    }
    out.attributes
        .floats
        .insert(name.trim().to_string(), column);
    out
}

fn proximity(target: &Geometry, source: &Geometry, name: &str) -> Geometry {
    let mut out = target.clone();
    if target.point_count().saturating_mul(source.point_count()) > 4_000_000 {
        return out;
    }
    let mut nearest = vec![0.0_f32; target.point_count()];
    for (index, point) in target.positions.iter().enumerate() {
        let mut best = f32::INFINITY;
        for (candidate, candidate_position) in source.positions.iter().enumerate() {
            let distance = point.distance_squared(*candidate_position);
            if distance < best {
                best = distance;
                nearest[index] = candidate as f32;
            }
        }
    }
    out.attributes
        .floats
        .insert(name.trim().to_string(), nearest);
    out
}

fn transform_by_attribute(source: &Geometry, name: &str, scale: f32) -> Geometry {
    let mut out = source.clone();
    let offsets = vector_column(source, name);
    for (index, position) in out.positions.iter_mut().enumerate() {
        *position += offsets.get(index).copied().unwrap_or(Vec3::ZERO) * scale;
    }
    out
}

fn rest_position(source: &Geometry, name: &str) -> Geometry {
    let mut out = source.clone();
    out.attributes
        .vectors
        .insert(name.trim().to_string(), source.positions.clone());
    out
}

fn blast_by_attribute(source: &Geometry, name: &str, threshold: f32) -> Geometry {
    let values = float_column(source, name);
    let keep: Vec<bool> = values.iter().map(|value| *value <= threshold).collect();
    if source.tri_count() == 0 {
        let mut builder = Builder::new(source, 0, 0);
        for index in 0..source.point_count() {
            if keep[index] {
                builder.point(
                    source.positions[index],
                    source.normals.get(index).copied().unwrap_or(Vec3::Y),
                    source.colors.get(index).copied().unwrap_or(Vec3::ONE),
                    source.pscale.get(index).copied().unwrap_or(1.0),
                    index,
                );
            }
        }
        return builder.finish();
    }
    let reps: Vec<u32> = (0..source.point_count())
        .map(|index| if keep[index] { index as u32 } else { u32::MAX })
        .collect();
    let triangles: Vec<[u32; 3]> = source
        .indices
        .chunks_exact(3)
        .map(|tri| [tri[0], tri[1], tri[2]])
        .collect();
    rebuild(source, &triangles, &reps)
}

fn attribute_transfer_by_uv(
    target: &Geometry,
    source: &Geometry,
    name: &str,
    uv: &str,
) -> Geometry {
    let mut out = target.clone();
    if target.point_count().saturating_mul(source.point_count()) > 4_000_000 {
        return out;
    }
    let target_uv = vector_column(target, uv);
    let source_uv = vector_column(source, uv);
    let use_uv = !target_uv.is_empty() && !source_uv.is_empty();
    let source_float = source.attributes.floats.get(name.trim()).cloned();
    let source_vector = source.attributes.vectors.get(name.trim()).cloned();
    let mut floats = Vec::with_capacity(target.point_count());
    let mut vectors = Vec::with_capacity(target.point_count());
    for index in 0..target.point_count() {
        let target_coord = if use_uv {
            target_uv.get(index).copied().unwrap_or(Vec3::ZERO)
        } else {
            target.positions[index]
        };
        let mut best = f32::INFINITY;
        let mut nearest = 0;
        for (candidate, coord) in source_uv.iter().enumerate() {
            if !use_uv {
                break;
            }
            let distance = target_coord.distance_squared(*coord);
            if distance < best {
                best = distance;
                nearest = candidate;
            }
        }
        if !use_uv && !source.positions.is_empty() {
            for (candidate, position) in source.positions.iter().enumerate() {
                let distance = target_coord.distance_squared(*position);
                if distance < best {
                    best = distance;
                    nearest = candidate;
                }
            }
        }
        if let Some(column) = &source_float {
            floats.push(column.get(nearest).copied().unwrap_or(0.0));
        }
        if let Some(column) = &source_vector {
            vectors.push(column.get(nearest).copied().unwrap_or(Vec3::ZERO));
        }
    }
    if source_float.is_some() {
        out.attributes
            .floats
            .insert(name.trim().to_string(), floats);
    }
    if source_vector.is_some() {
        out.attributes
            .vectors
            .insert(name.trim().to_string(), vectors);
    }
    out
}

fn extract_transform(source: &Geometry) -> Geometry {
    let mut out = source.clone();
    let center = if source.point_count() == 0 {
        Vec3::ZERO
    } else {
        source.positions.iter().copied().sum::<Vec3>() / source.point_count() as f32
    };
    let size = crate::sop_extra::bounds(source);
    out.attributes
        .vectors
        .insert("t".to_string(), vec![center; source.point_count()]);
    out.attributes
        .vectors
        .insert("r".to_string(), vec![size.1 - size.0; source.point_count()]);
    out.attributes
        .vectors
        .insert("s".to_string(), vec![Vec3::ONE; source.point_count()]);
    out
}

fn group_find_path(source: &Geometry, start: i32, end: i32, name: &str) -> Geometry {
    let mut out = source.clone();
    let count = source.point_count();
    if count == 0 {
        return out;
    }
    let start = start.clamp(0, count as i32 - 1) as usize;
    let end = end.clamp(0, count as i32 - 1) as usize;
    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (a, b) in edges(source) {
        adjacency[a as usize].push(b as usize);
        adjacency[b as usize].push(a as usize);
    }
    let mut parent: HashMap<usize, usize> = HashMap::new();
    let mut queue = VecDeque::from([start]);
    let mut seen = HashSet::from([start]);
    let mut found = start == end;
    while let Some(point) = queue.pop_front() {
        if point == end {
            found = true;
            break;
        }
        for neighbour in &adjacency[point] {
            if seen.insert(*neighbour) {
                parent.insert(*neighbour, point);
                queue.push_back(*neighbour);
            }
        }
    }
    if found {
        let mut members = vec![end as u32];
        let mut current = end;
        while current != start {
            let Some(previous) = parent.get(&current) else {
                break;
            };
            current = *previous;
            members.push(current as u32);
        }
        add_group(&mut out, name, members);
    }
    out
}

fn group_range(source: &Geometry, start: i32, end: i32, name: &str) -> Geometry {
    let mut out = source.clone();
    if source.point_count() == 0 {
        return out;
    }
    let low = start.clamp(0, source.point_count() as i32 - 1) as u32;
    let high = end.clamp(0, source.point_count() as i32 - 1) as u32;
    let (low, high) = if low <= high {
        (low, high)
    } else {
        (high, low)
    };
    add_group(&mut out, name, (low..=high).collect());
    out
}

fn group_expression(source: &Geometry, name: &str, attribute: &str, threshold: f32) -> Geometry {
    let mut out = source.clone();
    let values = float_column(source, attribute);
    let members = values
        .iter()
        .enumerate()
        .filter_map(|(index, value)| (*value >= threshold).then_some(index as u32))
        .collect();
    add_group(&mut out, name, members);
    out
}

fn group_invert(source: &Geometry, name: &str) -> Geometry {
    let mut out = source.clone();
    let members: HashSet<u32> = source
        .groups
        .points
        .get(name.trim())
        .map(|list| list.iter().copied().collect())
        .unwrap_or_default();
    let inverted = (0..source.point_count() as u32)
        .filter(|index| !members.contains(index))
        .collect();
    add_group(&mut out, name, inverted);
    out
}

fn group_promote(source: &Geometry, from: &str, to: &str) -> Geometry {
    let mut out = source.clone();
    let mut members: HashSet<u32> = source
        .groups
        .points
        .get(from.trim())
        .map(|list| list.iter().copied().collect())
        .unwrap_or_default();
    let mut adjacency: Vec<Vec<u32>> = vec![Vec::new(); source.point_count()];
    for (a, b) in edges(source) {
        adjacency[a as usize].push(b);
        adjacency[b as usize].push(a);
    }
    let seeds: Vec<u32> = members.iter().copied().collect();
    for seed in seeds {
        for neighbour in &adjacency[seed as usize] {
            members.insert(*neighbour);
        }
    }
    add_group(&mut out, to, members.into_iter().collect());
    out
}

fn group_attribute_boundary(
    source: &Geometry,
    attribute: &str,
    threshold: f32,
    name: &str,
) -> Geometry {
    let mut out = source.clone();
    let values = float_column(source, attribute);
    let mut adjacency: Vec<Vec<u32>> = vec![Vec::new(); source.point_count()];
    for (a, b) in edges(source) {
        adjacency[a as usize].push(b);
        adjacency[b as usize].push(a);
    }
    let members = (0..source.point_count())
        .filter(|index| {
            let inside = values.get(*index).copied().unwrap_or(0.0) >= threshold;
            adjacency[*index].iter().any(|neighbour| {
                let other = values.get(*neighbour as usize).copied().unwrap_or(0.0) >= threshold;
                inside != other
            })
        })
        .map(|index| index as u32)
        .collect();
    add_group(&mut out, name, members);
    out
}

fn groups_from_attribute(source: &Geometry, attribute: &str) -> Geometry {
    let mut out = source.clone();
    let values = float_column(source, attribute);
    let mut buckets: HashMap<i32, Vec<u32>> = HashMap::new();
    for (index, value) in values.iter().enumerate() {
        let key = (value * 1000.0).round() as i32;
        if !buckets.contains_key(&key) && buckets.len() >= 512 {
            continue;
        }
        buckets.entry(key).or_default().push(index as u32);
    }
    let mut keys: Vec<i32> = buckets.keys().copied().collect();
    keys.sort_unstable();
    for key in keys {
        if let Some(members) = buckets.remove(&key) {
            add_group(&mut out, &format!("{}{}", attribute.trim(), key), members);
        }
    }
    out
}
