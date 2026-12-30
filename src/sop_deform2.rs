//! Deformers, UV tools and utility nodes for the second SOP batch.

use std::collections::HashMap;

use glam::Vec3;

use crate::geometry::Geometry;
use crate::nodes::{NodeKind, Values};
use crate::sop_extra::{
    edges, face_normal, float_column, point_path, primary, segments, slot, vector_column, weld,
};

pub(crate) fn run(kind: NodeKind, inputs: &[Option<&Geometry>], p: &Values) -> Option<Geometry> {
    let input = primary(inputs);
    Some(match kind {
        NodeKind::Inflate => along_normals(input?, p.f(0)),
        NodeKind::Deflate => along_normals(input?, -p.f(0).abs()),
        NodeKind::Bulge => bulge(input?, p.v(0), p.f(1), p.f(2)),
        NodeKind::Shrinkwrap => shrinkwrap(input?, slot(inputs, 1)?),
        NodeKind::Ray => ray(input?, slot(inputs, 1)?, p.v(0)),
        NodeKind::SoftPeak => soft_peak(input?, p.f(0), p.f(1), p.v(2)),
        NodeKind::SoftTransform => soft_transform(input?, p.v(0), p.f(1)),
        NodeKind::DeltaMush => delta_mush(input?, p.iv(0), p.f(1)),
        NodeKind::EdgeRelax => relax(input?, p.iv(0), p.f(1)),
        NodeKind::EdgeStraighten => edge_straighten(input?),
        NodeKind::Laplacian => relax(input?, p.iv(0), p.f(1)),
        NodeKind::Comb => comb(input?, p.v(0), p.f(1), p.f(2)),
        NodeKind::WindingNumber => winding_number(input?, p.string(0)),
        NodeKind::Flatten => flatten(input?, p.ev(0), p.f(1)),
        NodeKind::Fractal => fractal(input?, p.f(0), p.iv(1), p.f(2)),
        NodeKind::Sculpt => sculpt(input?, p.v(0), p.f(1), p.f(2)),
        NodeKind::Trail => trail(input?, p.f(0)),
        NodeKind::SequenceBlend => blend(slot(inputs, 0), slot(inputs, 1), p.f(0))?,
        NodeKind::BlendShapes => blend(slot(inputs, 0), slot(inputs, 1), p.f(0))?,
        NodeKind::MatchSize => match_size(slot(inputs, 0), slot(inputs, 1))?,
        NodeKind::SwitchIf => switch_if(slot(inputs, 0), slot(inputs, 1), p.f(0), p.f(1))?,
        NodeKind::AttributeFromParameters => attribute_from_parameters(input?, p.string(0), p.f(1)),
        NodeKind::SplineCap => spline_cap(input?),
        NodeKind::EdgeEqualize => edge_equalize(input?, p.iv(0)),
        NodeKind::Visibility => visibility(input?, p.string(0), p.f(1)),
        NodeKind::UvLayout => uv_layout(input?, p.f(0)),
        NodeKind::UvTexture => uv_texture(input?, p.ev(0), p.f(1), p.string(2), p.string(3)),
        NodeKind::UvFuse => uv_fuse(input?, p.string(0)),
        NodeKind::UvRelax => uv_relax(input?, p.iv(0)),
        NodeKind::UvPelt => uv_pelt(input?, p.v(0), p.f(1), p.string(2)),
        NodeKind::UvAutoSeam => uv_auto_seam(input?, p.f(0)),
        NodeKind::CurveIntersect => curve_intersect(input?),
        NodeKind::ObjectMerge => merge(inputs),
        NodeKind::UnpackPoints => unpack_points(input?),
        NodeKind::EdgeTransport => edge_transport(input?, p.string(0)),
        _ => return None,
    })
}

fn along_normals(source: &Geometry, distance: f32) -> Geometry {
    let mut out = source.clone();
    for (index, position) in out.positions.iter_mut().enumerate() {
        *position += source.normals.get(index).copied().unwrap_or(Vec3::Y) * distance;
    }
    out
}

fn bulge(source: &Geometry, center: Vec3, radius: f32, strength: f32) -> Geometry {
    let mut out = source.clone();
    let radius = radius.abs().max(1e-4);
    for (index, position) in out.positions.iter_mut().enumerate() {
        let offset = *position - center;
        let falloff = (1.0 - offset.length() / radius).clamp(0.0, 1.0);
        *position += source.normals.get(index).copied().unwrap_or(Vec3::Y) * strength * falloff;
    }
    out
}

fn shrinkwrap(target: &Geometry, source: &Geometry) -> Geometry {
    let mut out = target.clone();
    if source.point_count() == 0
        || target.point_count().saturating_mul(source.point_count()) > 4_000_000
    {
        return out;
    }
    for position in &mut out.positions {
        let mut best = f32::INFINITY;
        let mut nearest = *position;
        for candidate in &source.positions {
            let distance = position.distance_squared(*candidate);
            if distance < best {
                best = distance;
                nearest = *candidate;
            }
        }
        *position = nearest;
    }
    out
}

fn ray(target: &Geometry, source: &Geometry, direction: Vec3) -> Geometry {
    let mut out = target.clone();
    if source.point_count() == 0
        || target.point_count().saturating_mul(source.point_count()) > 4_000_000
    {
        return out;
    }
    let direction = direction.normalize_or(Vec3::Y);
    for position in &mut out.positions {
        let mut best = f32::INFINITY;
        let mut nearest = *position;
        for candidate in &source.positions {
            let delta = *candidate - *position;
            let along = delta.dot(direction).max(0.0);
            let perpendicular = (delta - direction * along).length_squared();
            if perpendicular < best {
                best = perpendicular;
                nearest = *candidate;
            }
        }
        *position = nearest;
    }
    out
}

fn soft_peak(source: &Geometry, distance: f32, radius: f32, center: Vec3) -> Geometry {
    let mut out = source.clone();
    let radius = radius.abs().max(1e-4);
    for (index, position) in out.positions.iter_mut().enumerate() {
        let falloff = (1.0 - position.distance(center) / radius).clamp(0.0, 1.0);
        *position += source.normals.get(index).copied().unwrap_or(Vec3::Y) * distance * falloff;
    }
    out
}

fn soft_transform(source: &Geometry, offset: Vec3, radius: f32) -> Geometry {
    let mut out = source.clone();
    let radius = radius.abs().max(1e-4);
    for position in &mut out.positions {
        let falloff = (1.0 - position.length() / radius).clamp(0.0, 1.0);
        *position += offset * falloff;
    }
    out
}

fn neighbours(source: &Geometry) -> Vec<Vec<u32>> {
    let mut list: Vec<Vec<u32>> = vec![Vec::new(); source.point_count()];
    for (a, b) in edges(source) {
        list[a as usize].push(b);
        list[b as usize].push(a);
    }
    list
}

fn relax(source: &Geometry, iterations: i32, strength: f32) -> Geometry {
    let mut out = source.clone();
    let list = neighbours(source);
    let strength = strength.clamp(0.0, 1.0);
    for _ in 0..iterations.clamp(1, 64) {
        let previous = out.positions.clone();
        for (index, position) in out.positions.iter_mut().enumerate() {
            let members = &list[index];
            if members.is_empty() {
                continue;
            }
            let average = members
                .iter()
                .map(|neighbour| previous[*neighbour as usize])
                .sum::<Vec3>()
                / members.len() as f32;
            *position = previous[index].lerp(average, strength);
        }
    }
    out
}

fn edge_equalize(source: &Geometry, iterations: i32) -> Geometry {
    let list = edges(source);
    if list.is_empty() {
        return source.clone();
    }
    let average = list
        .iter()
        .map(|(a, b)| source.positions[*a as usize].distance(source.positions[*b as usize]))
        .sum::<f32>()
        / list.len() as f32;
    let mut out = source.clone();
    for _ in 0..iterations.clamp(1, 64) {
        let previous = out.positions.clone();
        let mut sums = vec![(Vec3::ZERO, 0_u32); out.point_count()];
        for (a, b) in &list {
            let (a, b) = (*a as usize, *b as usize);
            let midpoint = (previous[a] + previous[b]) * 0.5;
            let direction = (previous[b] - previous[a]).normalize_or(Vec3::X);
            sums[a].0 += midpoint - direction * (average * 0.5);
            sums[a].1 += 1;
            sums[b].0 += midpoint + direction * (average * 0.5);
            sums[b].1 += 1;
        }
        for (index, position) in out.positions.iter_mut().enumerate() {
            if sums[index].1 > 0 {
                *position = sums[index].0 / sums[index].1 as f32;
            }
        }
    }
    out
}

fn delta_mush(source: &Geometry, iterations: i32, strength: f32) -> Geometry {
    let smoothed = relax(source, iterations, 0.5);
    let mut out = smoothed;
    let strength = strength.clamp(0.0, 1.0);
    for index in 0..out.point_count() {
        let delta = source.positions[index] - out.positions[index];
        out.positions[index] += delta * strength;
    }
    out
}

fn edge_straighten(source: &Geometry) -> Geometry {
    if source.tri_count() > 0 || source.point_count() < 3 {
        return source.clone();
    }
    let mut out = source.clone();
    let count = source.point_count();
    let first = source.positions[0];
    let last = source.positions[count - 1];
    for (index, position) in out.positions.iter_mut().enumerate() {
        let t = index as f32 / (count - 1) as f32;
        *position = first.lerp(last, t);
    }
    out
}

fn comb(source: &Geometry, direction: Vec3, frequency: f32, amplitude: f32) -> Geometry {
    let mut out = source.clone();
    let direction = direction.normalize_or(Vec3::Y);
    for position in &mut out.positions {
        let wave = (position.x * frequency + position.z * frequency).sin();
        *position += direction * wave * amplitude;
    }
    out
}

fn winding_number(source: &Geometry, name: &str) -> Geometry {
    let mut out = source.clone();
    if source.tri_count() * source.point_count() > 4_000_000 {
        return out;
    }
    let mut inside = Vec::with_capacity(source.point_count());
    for point in &source.positions {
        let mut hits = 0;
        for tri in source.indices.chunks_exact(3) {
            let (Some(a), Some(b), Some(c)) = (
                source.positions.get(tri[0] as usize),
                source.positions.get(tri[1] as usize),
                source.positions.get(tri[2] as usize),
            ) else {
                continue;
            };
            let normal = (*b - *a).cross(*c - *a);
            if normal.length_squared() < 1e-12 {
                continue;
            }
            // Moller-Trumbore along +X.
            let edge1 = *b - *a;
            let edge2 = *c - *a;
            let h = Vec3::X.cross(edge2);
            let determinant = edge1.dot(h);
            if determinant.abs() < 1e-9 {
                continue;
            }
            let inverse = 1.0 / determinant;
            let s = *point - *a;
            let u = inverse * s.dot(h);
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let q = s.cross(edge1);
            let v = inverse * Vec3::X.dot(q);
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = inverse * edge2.dot(q);
            if t > 1e-6 {
                hits += 1;
            }
        }
        inside.push((hits % 2) as f32);
    }
    out.attributes
        .floats
        .insert(name.trim().to_string(), inside);
    out
}

fn flatten(source: &Geometry, axis: usize, offset: f32) -> Geometry {
    let mut out = source.clone();
    for position in &mut out.positions {
        match axis.min(2) {
            0 => position.x = offset,
            1 => position.y = offset,
            _ => position.z = offset,
        }
    }
    out
}

fn fractal_value(point: Vec3, scale: f32) -> f32 {
    let x = point.x * scale;
    let y = point.y * scale;
    let z = point.z * scale;
    let first = (x * 1.7).sin() * (y * 2.1).cos() * (z * 1.3).sin();
    let second = (x * 3.9 + 1.7).sin() * (y * 4.3 + 2.1).cos() * (z * 3.1).sin();
    let third = (x * 8.1 + 3.3).sin() * (y * 7.7 + 1.9).cos() * (z * 9.3).sin();
    (first + second * 0.5 + third * 0.25) / 1.75
}

fn fractal(source: &Geometry, scale: f32, octaves: i32, amplitude: f32) -> Geometry {
    let mut out = source.clone();
    let octaves = octaves.clamp(1, 6) as usize;
    for (index, position) in out.positions.iter_mut().enumerate() {
        let mut value = 0.0;
        let mut weight = 1.0;
        let mut total = 0.0;
        for octave in 0..octaves {
            value += fractal_value(*position, scale * (octave as f32 + 1.0)) * weight;
            total += weight;
            weight *= 0.5;
        }
        *position += source.normals.get(index).copied().unwrap_or(Vec3::Y)
            * (value / total.max(1e-6))
            * amplitude;
    }
    out
}

fn sculpt(source: &Geometry, center: Vec3, radius: f32, strength: f32) -> Geometry {
    let mut out = source.clone();
    let radius = radius.abs().max(1e-4);
    for (index, position) in out.positions.iter_mut().enumerate() {
        let falloff = (1.0 - position.distance(center) / radius).clamp(0.0, 1.0);
        *position +=
            source.normals.get(index).copied().unwrap_or(Vec3::Y) * strength * falloff * falloff;
    }
    out
}

fn trail(source: &Geometry, distance: f32) -> Geometry {
    if source.point_count() < 2 {
        return point_path(&source.positions, false);
    }
    let limit = distance.abs().max(0.001);
    let mut pairs = Vec::new();
    for pair in source.positions.windows(2) {
        if pair[0].distance(pair[1]) <= limit {
            pairs.push((pair[0], pair[1]));
        }
    }
    segments(&pairs)
}

fn blend(first: Option<&Geometry>, second: Option<&Geometry>, amount: f32) -> Option<Geometry> {
    let first = first?;
    let second = second?;
    if first.point_count() != second.point_count() {
        return Some(first.clone());
    }
    let amount = amount.clamp(0.0, 1.0);
    let mut out = first.clone();
    for index in 0..out.point_count() {
        out.positions[index] = first.positions[index].lerp(second.positions[index], amount);
    }
    Some(out)
}

fn match_size(first: Option<&Geometry>, second: Option<&Geometry>) -> Option<Geometry> {
    let first = first?;
    let second = second?;
    if first.point_count() == 0 || second.point_count() == 0 {
        return Some(first.clone());
    }
    let source = crate::sop_extra::bounds(first);
    let target = crate::sop_extra::bounds(second);
    let source_size = (source.1 - source.0).max(Vec3::splat(1e-6));
    let target_size = target.1 - target.0;
    let scale = Vec3::new(
        target_size.x / source_size.x,
        target_size.y / source_size.y,
        target_size.z / source_size.z,
    );
    let mut out = first.clone();
    for position in &mut out.positions {
        *position = target.0 + (*position - source.0) * scale;
    }
    Some(out)
}

fn switch_if(
    first: Option<&Geometry>,
    second: Option<&Geometry>,
    value: f32,
    threshold: f32,
) -> Option<Geometry> {
    if value >= threshold {
        Some(first?.clone())
    } else {
        Some(
            second
                .cloned()
                .or_else(|| first.cloned())
                .unwrap_or_default(),
        )
    }
}

fn attribute_from_parameters(source: &Geometry, name: &str, value: f32) -> Geometry {
    let mut out = source.clone();
    out.attributes
        .floats
        .insert(name.trim().to_string(), vec![value; source.point_count()]);
    out
}

fn spline_cap(source: &Geometry) -> Geometry {
    if source.tri_count() > 0 || source.point_count() < 3 {
        return source.clone();
    }
    let center = source.positions.iter().copied().sum::<Vec3>() / source.point_count() as f32;
    let mut out = source.clone();
    let center_index = out.add_point(center, Vec3::Y, Vec3::ONE, 1.0);
    for index in 0..source.point_count() as u32 {
        let next = (index + 1) % source.point_count() as u32;
        out.add_tri(index, next, center_index);
    }
    out
}

fn visibility(source: &Geometry, group: &str, value: f32) -> Geometry {
    let mut out = source.clone();
    let mut column = vec![1.0_f32; source.point_count()];
    if !group.trim().is_empty() {
        column.iter_mut().for_each(|entry| *entry = 0.0);
        if let Some(members) = source.groups.points.get(group.trim()) {
            for index in members {
                if let Some(entry) = column.get_mut(*index as usize) {
                    *entry = value;
                }
            }
        }
    } else {
        column.iter_mut().for_each(|entry| *entry = value);
    }
    out.attributes
        .floats
        .insert("visibility".to_string(), column);
    out
}

fn uv_layout(source: &Geometry, padding: f32) -> Geometry {
    let mut out = source.clone();
    let uvs = vector_column(source, "uv");
    if uvs.is_empty() {
        return out;
    }
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for uv in &uvs {
        min = min.min(*uv);
        max = max.max(*uv);
    }
    let size = (max - min).max(Vec3::splat(1e-6));
    let padding = padding.clamp(0.0, 0.45);
    let laid_out: Vec<Vec3> = uvs
        .iter()
        .map(|uv| {
            Vec3::new(
                padding + (uv.x - min.x) / size.x * (1.0 - padding * 2.0),
                padding + (uv.y - min.y) / size.y * (1.0 - padding * 2.0),
                0.0,
            )
        })
        .collect();
    out.attributes.vectors.insert("uv".to_string(), laid_out);
    out
}

fn uv_texture(
    source: &Geometry,
    axis: usize,
    scale: f32,
    uv_name: &str,
    second_name: &str,
) -> Geometry {
    let mut out = source.clone();
    let uv_name = if uv_name.trim().is_empty() {
        "uv"
    } else {
        uv_name.trim()
    };
    let second_name = second_name.trim();
    let scale = if scale.abs() < 1e-6 { 1.0 } else { scale };
    let uvs: Vec<Vec3> = source
        .positions
        .iter()
        .map(|point| match axis.min(2) {
            0 => Vec3::new(point.z * scale, point.y * scale, 0.0),
            1 => Vec3::new(point.x * scale, point.z * scale, 0.0),
            _ => Vec3::new(point.x * scale, point.y * scale, 0.0),
        })
        .collect();
    out.attributes
        .vectors
        .insert(uv_name.to_string(), uvs.clone());
    // A second UV set with swapped axes, so a material can pick uv or uv2.
    if !second_name.is_empty() && second_name != uv_name {
        let uv2s: Vec<Vec3> = uvs
            .iter()
            .map(|uv| Vec3::new(uv.y + 0.5, uv.x + 0.5, 0.0))
            .collect();
        out.attributes.vectors.insert(second_name.to_string(), uv2s);
    }
    // A real per-point tangent frame from the UV derivatives, so a texture
    // and normal map sample the same surface the viewport previews.
    let count = source.point_count();
    let mut tangent_acc = vec![Vec3::ZERO; count];
    let mut bitangent_acc = vec![Vec3::ZERO; count];
    for tri in source.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= count || b >= count || c >= count {
            continue;
        }
        let e1 = source.positions[b] - source.positions[a];
        let e2 = source.positions[c] - source.positions[a];
        let d1 = Vec3::new(uvs[b].x - uvs[a].x, uvs[b].y - uvs[a].y, 0.0);
        let d2 = Vec3::new(uvs[c].x - uvs[a].x, uvs[c].y - uvs[a].y, 0.0);
        let det = d1.x * d2.y - d2.x * d1.y;
        if det.abs() < 1e-10 {
            continue;
        }
        let tangent = (e1 * d2.y - e2 * d1.y) / det;
        let bitangent = (e2 * d1.x - e1 * d2.x) / det;
        for index in [a, b, c] {
            tangent_acc[index] += tangent;
            bitangent_acc[index] += bitangent;
        }
    }
    let tangents: Vec<Vec3> = (0..count)
        .map(|index| {
            let n = source
                .normals
                .get(index)
                .copied()
                .filter(|value| value.length_squared() > 1e-8)
                .unwrap_or(Vec3::Y)
                .normalize_or(Vec3::Y);
            let t = tangent_acc[index] - n * n.dot(tangent_acc[index]);
            if t.length_squared() > 1e-12 {
                t.normalize()
            } else if n.x.abs() < 0.9 {
                n.cross(Vec3::X).normalize_or(Vec3::X)
            } else {
                n.cross(Vec3::Z).normalize_or(Vec3::Z)
            }
        })
        .collect();
    let bitangents: Vec<Vec3> = (0..count)
        .map(|index| {
            let n = source
                .normals
                .get(index)
                .copied()
                .filter(|value| value.length_squared() > 1e-8)
                .unwrap_or(Vec3::Y)
                .normalize_or(Vec3::Y);
            let t = tangents[index];
            let b = bitangent_acc[index]
                - n * n.dot(bitangent_acc[index])
                - t * t.dot(bitangent_acc[index]);
            if b.length_squared() > 1e-12 {
                b.normalize()
            } else {
                n.cross(t).normalize_or(Vec3::Z)
            }
        })
        .collect();
    out.attributes
        .vectors
        .insert("tangent".to_string(), tangents);
    out.attributes
        .vectors
        .insert("bitangent".to_string(), bitangents);
    out
}

fn uv_fuse(source: &Geometry, name: &str) -> Geometry {
    let mut out = source.clone();
    let reps = weld(source, 1e-5);
    let name = if name.trim().is_empty() {
        "uv"
    } else {
        name.trim()
    };
    let uvs = vector_column(source, name);
    if uvs.is_empty() {
        return out;
    }
    let mut sums = vec![(Vec3::ZERO, 0_u32); source.point_count()];
    for (index, uv) in uvs.iter().enumerate() {
        let rep = reps[index] as usize;
        sums[rep].0 += *uv;
        sums[rep].1 += 1;
    }
    let fused: Vec<Vec3> = (0..source.point_count())
        .map(|index| {
            let rep = reps[index] as usize;
            if sums[rep].1 == 0 {
                uvs[index]
            } else {
                sums[rep].0 / sums[rep].1 as f32
            }
        })
        .collect();
    out.attributes.vectors.insert(name.to_string(), fused);
    out
}

fn uv_relax(source: &Geometry, iterations: i32) -> Geometry {
    let mut out = source.clone();
    let list = neighbours(source);
    let mut uvs = vector_column(source, "uv");
    if uvs.is_empty() {
        return out;
    }
    for _ in 0..iterations.clamp(1, 64) {
        let previous = uvs.clone();
        for (index, uv) in uvs.iter_mut().enumerate() {
            let members = &list[index];
            if members.is_empty() {
                continue;
            }
            let average = members
                .iter()
                .map(|neighbour| previous[*neighbour as usize])
                .sum::<Vec3>()
                / members.len() as f32;
            *uv = previous[index].lerp(average, 0.5);
        }
    }
    out.attributes.vectors.insert("uv".to_string(), uvs);
    out
}

fn uv_pelt(source: &Geometry, center: Vec3, radius: f32, name: &str) -> Geometry {
    let mut out = source.clone();
    let name = if name.trim().is_empty() {
        "uv"
    } else {
        name.trim()
    };
    let radius = radius.abs().max(1e-4);
    let uvs: Vec<Vec3> = source
        .positions
        .iter()
        .map(|point| {
            let offset = *point - center;
            let angle = offset.z.atan2(offset.x);
            let distance = offset.length() / radius;
            Vec3::new(angle / std::f32::consts::TAU + 0.5, distance, 0.0)
        })
        .collect();
    out.attributes.vectors.insert(name.to_string(), uvs);
    out
}

fn uv_auto_seam(source: &Geometry, angle: f32) -> Geometry {
    let mut out = source.clone();
    let limit = angle.clamp(0.0, 180.0).to_radians();
    let mut seam: Vec<f32> = vec![0.0; source.point_count()];
    let mut by_edge: HashMap<(u32, u32), Vec<Vec3>> = HashMap::new();
    for tri in source.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= source.point_count() || b >= source.point_count() || c >= source.point_count() {
            continue;
        }
        let normal = face_normal(source, a, b, c);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let key = if u < v {
                (u as u32, v as u32)
            } else {
                (v as u32, u as u32)
            };
            by_edge.entry(key).or_default().push(normal);
        }
    }
    for ((a, b), normals) in by_edge {
        if normals.len() == 2 {
            let dot = normals[0].dot(normals[1]).clamp(-1.0, 1.0);
            if dot.acos() > limit {
                seam[a as usize] = 1.0;
                seam[b as usize] = 1.0;
            }
        }
    }
    out.attributes.floats.insert("seam".to_string(), seam);
    out
}

fn curve_intersect(source: &Geometry) -> Geometry {
    let mut out = source.clone();
    if source.point_count() > 2000 || source.tri_count() > 0 {
        return out;
    }
    let points = &source.positions;
    for i in 0..points.len().saturating_sub(1) {
        for j in (i + 2)..points.len().saturating_sub(1) {
            let (a, b) = (points[i], points[i + 1]);
            let (c, d) = (points[j], points[j + 1]);
            let denominator = (b.x - a.x) * (d.z - c.z) - (b.z - a.z) * (d.x - c.x);
            if denominator.abs() < 1e-9 {
                continue;
            }
            let t = ((c.x - a.x) * (d.z - c.z) - (c.z - a.z) * (d.x - c.x)) / denominator;
            let u = ((c.x - a.x) * (b.z - a.z) - (c.z - a.z) * (b.x - a.x)) / denominator;
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                let point = Vec3::new(
                    a.x + (b.x - a.x) * t,
                    (a.y + b.y) * 0.5,
                    a.z + (b.z - a.z) * t,
                );
                out.add_point(point, Vec3::Y, Vec3::ONE, 1.0);
            }
        }
    }
    out
}

fn merge(inputs: &[Option<&Geometry>]) -> Geometry {
    let present: Vec<&Geometry> = inputs.iter().filter_map(|value| *value).collect();
    let Some(first) = present.first() else {
        return Geometry::new();
    };
    let mut out = (*first).clone();
    for source in &present[1..] {
        let base = out.point_count() as u32;
        for (index, position) in source.positions.iter().enumerate() {
            out.add_point(
                *position,
                source.normals.get(index).copied().unwrap_or(Vec3::Y),
                source.colors.get(index).copied().unwrap_or(Vec3::ONE),
                source.pscale.get(index).copied().unwrap_or(1.0),
            );
        }
        for tri in source.indices.chunks_exact(3) {
            out.add_tri(base + tri[0], base + tri[1], base + tri[2]);
        }
        let merged_points = out.point_count();
        for (name, column) in &source.attributes.floats {
            let target = out.attributes.floats.entry(name.clone()).or_default();
            target.resize(merged_points - source.point_count(), 0.0);
            target.extend(column.iter().copied());
        }
        for (name, column) in &source.attributes.vectors {
            let target = out.attributes.vectors.entry(name.clone()).or_default();
            target.resize(merged_points - source.point_count(), Vec3::ZERO);
            target.extend(column.iter().copied());
        }
        for (name, members) in &source.groups.points {
            let target = out.groups.points.entry(name.clone()).or_default();
            target.extend(members.iter().map(|index| base + index));
            target.sort_unstable();
        }
    }
    out
}

fn unpack_points(source: &Geometry) -> Geometry {
    let mut out = Geometry::with_capacity(source.tri_count() * 3, source.tri_count());
    for tri in source.indices.chunks_exact(3) {
        let mut mapped = [0_u32; 3];
        for (corner, index) in tri.iter().enumerate() {
            let index = *index as usize;
            if index >= source.point_count() {
                mapped[corner] = u32::MAX;
                continue;
            }
            mapped[corner] = out.add_point(
                source.positions[index],
                source.normals.get(index).copied().unwrap_or(Vec3::Y),
                source.colors.get(index).copied().unwrap_or(Vec3::ONE),
                source.pscale.get(index).copied().unwrap_or(1.0),
            );
        }
        if mapped[0] != mapped[1] && mapped[1] != mapped[2] && mapped[2] != mapped[0] {
            out.add_tri(mapped[0], mapped[1], mapped[2]);
        }
    }
    out
}

fn edge_transport(source: &Geometry, name: &str) -> Geometry {
    let mut out = source.clone();
    let values = float_column(source, name);
    let list = neighbours(source);
    let transported: Vec<f32> = (0..source.point_count())
        .map(|index| {
            let members = &list[index];
            if members.is_empty() {
                values[index]
            } else {
                let average = members
                    .iter()
                    .map(|neighbour| values[*neighbour as usize])
                    .sum::<f32>()
                    / members.len() as f32;
                (values[index] + average) * 0.5
            }
        })
        .collect();
    out.attributes
        .floats
        .insert(name.trim().to_string(), transported);
    out
}
