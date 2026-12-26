//! Curve, polygon and topology operators for the second SOP batch.

use std::collections::{HashMap, HashSet};

use glam::{Mat4, Vec3};

use crate::geometry::{Geometry, MAX_POINTS};
use crate::nodes::{NodeKind, Values};
use crate::sop_extra::{
    Builder, boundary_edges, boundary_loops, circle_points, edges, face_normal, point_path,
    primary, rebuild, segments, slot, weld,
};
use crate::sop_ops;

pub(crate) fn run(kind: NodeKind, inputs: &[Option<&Geometry>], p: &Values) -> Option<Geometry> {
    let input = primary(inputs);
    Some(match kind {
        NodeKind::Sprite => sprite(p.f(0)),
        NodeKind::PointGenerate => point_generate(p.iv(0), p.f(1)),
        NodeKind::Spiral => spiral(p.f(0), p.f(1), p.iv(2)),
        NodeKind::SuperQuad => super_quad(p.iv(0), p.f(1)),
        NodeKind::Starburst => starburst(p.iv(0), p.f(1)),
        NodeKind::DrawCurve => sop_ops::curve(p.string(0), p.bv(1)),
        NodeKind::LSystem => l_system(p.iv(0), p.f(1), p.f(2)),
        NodeKind::PolyPath => {
            let source = input?;
            point_path(&source.positions, p.bv(0))
        }
        NodeKind::PolySpline => poly_spline(input?, p.iv(0), p.bv(1)),
        NodeKind::TriBezier => tri_bezier(p.iv(0)),
        NodeKind::CircleFromEdges => circle_from_edges(input, p.f(0)),
        NodeKind::CircleSpline => circle_points(Vec3::ZERO, p.f(0), p.iv(1).max(3) as u32, true),
        NodeKind::CopyToCurves => copy_onto(slot(inputs, 0), slot(inputs, 1), p.f(0), false)?,
        NodeKind::Instance => copy_onto(slot(inputs, 0), slot(inputs, 1), p.f(0), true)?,
        NodeKind::Stitch => stitch(input?, p.f(0)),
        NodeKind::PolySplit => sop_ops::refine(input?, p.iv(0)),
        NodeKind::PolyCut => poly_cut(input?, p.f(0), p.ev(1)),
        NodeKind::PolyDoctor => poly_doctor(input?, p.f(0)),
        NodeKind::Triangulate2D => triangulate_2d(input?),
        NodeKind::TriDivide => split(input?, p.iv(0), true),
        NodeKind::PolySoup => poly_soup(input?),
        NodeKind::PolyBridge => poly_bridge(slot(inputs, 0), slot(inputs, 1))?,
        NodeKind::PolyExpand2D => poly_expand_2d(input?, p.f(0)),
        NodeKind::PolyHinge => poly_hinge(input?, p.f(0), p.string(1)),
        NodeKind::PolyPatch => poly_patch(input?),
        NodeKind::PolyLoft => {
            let first = slot(inputs, 0)?;
            let second = slot(inputs, 1)?;
            sop_ops::loft(Some(first), Some(second), p.iv(0).max(2) as u32)
        }
        NodeKind::Unsubdivide => stitch(input?, p.f(0)),
        NodeKind::EdgeDivide => split(input?, p.iv(0), true),
        NodeKind::PointWeld => stitch(input?, p.f(0)),
        NodeKind::Chain => point_path(&input?.positions, false),
        NodeKind::ConnectAdjacentPieces => {
            connect_pieces(slot(inputs, 0), slot(inputs, 1), p.f(0))?
        }
        NodeKind::EdgeFracture => edge_fracture(input?, p.string(0)),
        NodeKind::SeparatePieces => separate_pieces(input?),
        NodeKind::LinearReduce => linear_reduce(input?, p.f(0)),
        NodeKind::ExtractContours => contours(input?),
        NodeKind::ExtractCentroid => centroid(input?),
        NodeKind::EnumeratePairs => enumerate_pairs(input?),
        _ => return None,
    })
}

fn sprite(size: f32) -> Geometry {
    let half = size.abs().clamp(0.01, 100.0) * 0.5;
    let mut out = Geometry::with_capacity(4, 2);
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        out.add_point(Vec3::new(x * half, y * half, 0.0), Vec3::Z, Vec3::ONE, 1.0);
    }
    out.add_tri(0, 1, 2);
    out.add_tri(0, 2, 3);
    out
}

fn point_generate(count: i32, radius: f32) -> Geometry {
    let count = count.clamp(1, 100_000) as usize;
    let radius = radius.abs();
    let mut out = Geometry::with_capacity(count, 0);
    for index in 0..count {
        let t = (index as f32 + 0.5) / count as f32;
        let y = 1.0 - 2.0 * t;
        let ring = (1.0 - y * y).max(0.0).sqrt();
        let angle = index as f32 * 2.399_963_1;
        out.add_point(
            Vec3::new(angle.cos() * ring, y, angle.sin() * ring) * radius,
            Vec3::Y,
            Vec3::ONE,
            1.0,
        );
    }
    out
}

fn spiral(turns: f32, radius: f32, count: i32) -> Geometry {
    let count = count.clamp(4, 4096) as usize;
    let turns = turns.clamp(0.1, 100.0);
    let mut points = Vec::with_capacity(count);
    for index in 0..count {
        let t = index as f32 / (count - 1) as f32;
        let angle = t * turns * std::f32::consts::TAU;
        points.push(Vec3::new(angle.cos(), 0.0, angle.sin()) * radius * t);
    }
    point_path(&points, false)
}

fn super_quad(segments: i32, exponent: f32) -> Geometry {
    let segments = segments.clamp(4, 96) as usize;
    let exponent = exponent.clamp(0.05, 4.0);
    let rings = segments / 2;
    let mut out = Geometry::with_capacity((rings + 1) * (segments + 1), rings * segments * 2);
    let power = |value: f32| value.signum() * value.abs().powf(exponent);
    for ring in 0..=rings {
        let v = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * ring as f32 / rings as f32;
        for side in 0..=segments {
            let u = std::f32::consts::TAU * side as f32 / segments as f32;
            let cv = power(v.cos());
            let position = Vec3::new(power(u.cos()) * cv, power(v.sin()), power(u.sin()) * cv);
            out.add_point(position, position.normalize_or(Vec3::Y), Vec3::ONE, 1.0);
        }
    }
    let stride = segments + 1;
    for ring in 0..rings {
        for side in 0..segments {
            let a = (ring * stride + side) as u32;
            let b = a + 1;
            let c = ((ring + 1) * stride + side + 1) as u32;
            let d = c - 1;
            out.add_tri(a, b, c);
            out.add_tri(a, c, d);
        }
    }
    out
}

fn starburst(count: i32, radius: f32) -> Geometry {
    let count = count.clamp(3, 512) as usize;
    let mut points = Vec::with_capacity(count * 2);
    for index in 0..count * 2 {
        let angle = std::f32::consts::TAU * index as f32 / (count * 2) as f32;
        let r = if index % 2 == 0 {
            radius
        } else {
            radius * 0.45
        };
        points.push(Vec3::new(angle.cos(), 0.0, angle.sin()) * r);
    }
    point_path(&points, true)
}

fn l_system(depth: i32, angle: f32, length: f32) -> Geometry {
    let depth = depth.clamp(1, 4);
    let angle = angle.clamp(1.0, 90.0).to_radians();
    let length = length.clamp(0.01, 10.0);
    let mut pattern = String::from("F");
    for _ in 0..depth {
        let mut next = String::with_capacity(pattern.len() * 3);
        for ch in pattern.chars() {
            if ch == 'F' {
                next.push_str("F[+F]F[-F]F");
            } else {
                next.push(ch);
            }
        }
        pattern = next;
    }
    let mut position = Vec3::ZERO;
    let mut heading = 0.0_f32;
    let mut stack = Vec::new();
    let mut pairs = Vec::new();
    for ch in pattern.chars() {
        match ch {
            'F' => {
                let next = position + Vec3::new(heading.cos(), 0.0, heading.sin()) * length;
                pairs.push((position, next));
                position = next;
            }
            '+' => heading += angle,
            '-' => heading -= angle,
            '[' => stack.push((position, heading)),
            ']' => {
                if let Some((saved_position, saved_heading)) = stack.pop() {
                    position = saved_position;
                    heading = saved_heading;
                }
            }
            _ => {}
        }
        if pairs.len() > 20_000 {
            break;
        }
    }
    segments(&pairs)
}

fn poly_spline(source: &Geometry, divisions: i32, closed: bool) -> Geometry {
    let count = source.point_count();
    if count < 2 {
        return source.clone();
    }
    let divisions = divisions.clamp(1, 16) as usize;
    let span_count = if closed { count } else { count - 1 };
    let mut points = Vec::with_capacity(span_count * divisions + 1);
    let sample = |index: isize| -> Vec3 {
        let count = count as isize;
        let wrapped = index.rem_euclid(count) as usize;
        source.positions[wrapped]
    };
    for span in 0..span_count {
        let p0 = sample(span as isize - 1);
        let p1 = sample(span as isize);
        let p2 = sample(span as isize + 1);
        let p3 = sample(span as isize + 2);
        for step in 0..divisions {
            let t = step as f32 / divisions as f32;
            let t2 = t * t;
            let t3 = t2 * t;
            points.push(
                (p1 * 2.0
                    + (p2 - p0) * t
                    + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2
                    + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3)
                    * 0.5,
            );
        }
    }
    points.push(source.positions[if closed { 0 } else { count - 1 }]);
    point_path(&points, false)
}

fn tri_bezier(divisions: i32) -> Geometry {
    let n = divisions.clamp(1, 48) as usize;
    let corner = [Vec3::ZERO, Vec3::X * 1.5, Vec3::Z * 1.5];
    let control = Vec3::new(0.5, 0.55, 0.5);
    let mut out = Geometry::with_capacity((n + 1) * (n + 2) / 2, n * n);
    let mut index = vec![vec![u32::MAX; n + 1]; n + 1];
    for i in 0..=n {
        for j in 0..=(n - i) {
            let k = n - i - j;
            let (u, v, w) = (
                i as f32 / n as f32,
                j as f32 / n as f32,
                k as f32 / n as f32,
            );
            let position = corner[0] * u * u
                + corner[1] * v * v
                + corner[2] * w * w
                + control * (2.0 * (u * v + v * w + w * u));
            index[i][j] = out.add_point(position, Vec3::Y, Vec3::ONE, 1.0);
        }
    }
    for i in 0..n {
        for j in 0..(n - i) {
            out.add_tri(index[i][j], index[i + 1][j], index[i][j + 1]);
            if i + j + 2 <= n {
                out.add_tri(index[i + 1][j], index[i + 1][j + 1], index[i][j + 1]);
            }
        }
    }
    out.compute_normals();
    out
}

fn circle_from_edges(input: Option<&Geometry>, radius: f32) -> Geometry {
    let center = input
        .map(|geo| {
            let mut seen = HashSet::new();
            let points: Vec<Vec3> = boundary_edges(geo)
                .into_iter()
                .flat_map(|(a, b)| [a, b])
                .filter(|index| seen.insert(*index))
                .filter_map(|index| geo.positions.get(index as usize).copied())
                .collect();
            if !points.is_empty() {
                points.iter().copied().sum::<Vec3>() / points.len() as f32
            } else if geo.point_count() > 0 {
                geo.positions.iter().copied().sum::<Vec3>() / geo.point_count() as f32
            } else {
                Vec3::ZERO
            }
        })
        .unwrap_or(Vec3::ZERO);
    circle_points(center, radius, 48, true)
}

fn copy_onto(
    profile: Option<&Geometry>,
    targets: Option<&Geometry>,
    scale: f32,
    use_pscale: bool,
) -> Option<Geometry> {
    let profile = profile?;
    let targets = targets?;
    let profile_points = profile.point_count();
    if profile_points == 0 || profile_points.saturating_mul(targets.point_count()) > MAX_POINTS {
        return Some(profile.clone());
    }
    let mut builder = Builder::new(profile, 0, profile.tri_count() * targets.point_count());
    for (target_index, target) in targets.positions.iter().enumerate() {
        let target_scale = if use_pscale {
            targets.pscale.get(target_index).copied().unwrap_or(1.0) * scale
        } else {
            scale
        };
        let base = builder.out.point_count() as u32;
        for point in 0..profile_points {
            let position = *target + profile.positions[point] * target_scale;
            builder.point(
                position,
                profile.normals.get(point).copied().unwrap_or(Vec3::Y),
                profile.colors.get(point).copied().unwrap_or(Vec3::ONE),
                profile.pscale.get(point).copied().unwrap_or(1.0) * target_scale,
                point,
            );
        }
        for tri in profile.indices.chunks_exact(3) {
            builder
                .out
                .add_tri(base + tri[0], base + tri[1], base + tri[2]);
        }
    }
    Some(builder.finish())
}

fn stitch(source: &Geometry, distance: f32) -> Geometry {
    let reps = weld(source, distance.max(1e-6));
    if source.tri_count() == 0 {
        let mut builder = Builder::new(source, 0, 0);
        let mut map = vec![u32::MAX; source.point_count()];
        for index in 0..source.point_count() {
            let rep = reps[index] as usize;
            if map[rep] == u32::MAX {
                map[rep] = builder.point(
                    source.positions[index],
                    source.normals.get(index).copied().unwrap_or(Vec3::Y),
                    source.colors.get(index).copied().unwrap_or(Vec3::ONE),
                    source.pscale.get(index).copied().unwrap_or(1.0),
                    index,
                );
            }
        }
        let mut out = builder.finish();
        for (name, members) in &source.groups.points {
            let mut mapped: Vec<u32> = members
                .iter()
                .filter_map(|index| {
                    let rep = *reps.get(*index as usize)? as usize;
                    let new = *map.get(rep)?;
                    (new != u32::MAX).then_some(new)
                })
                .collect();
            mapped.sort_unstable();
            mapped.dedup();
            out.groups.points.insert(name.clone(), mapped);
        }
        return out;
    }
    rebuild(source, &triangles(source), &reps)
}

/// Split each connected component into its own point copy, so triangles that
/// only share a point index become separate pieces.
fn separate_pieces(source: &Geometry) -> Geometry {
    if source.tri_count() == 0 {
        return source.clone();
    }
    fn find(parent: &mut [usize], mut index: usize) -> usize {
        while parent[index] != index {
            let grand = parent[parent[index]];
            parent[index] = grand;
            index = grand;
        }
        index
    }
    let reps = weld(source, 1e-5);
    let triangle_count = source.tri_count();
    let mut parent: Vec<usize> = (0..triangle_count).collect();
    let mut first_edge: HashMap<(u32, u32), usize> = HashMap::new();
    for (index, tri) in source.indices.chunks_exact(3).enumerate() {
        let p = [
            reps.get(tri[0] as usize).copied().unwrap_or(tri[0]),
            reps.get(tri[1] as usize).copied().unwrap_or(tri[1]),
            reps.get(tri[2] as usize).copied().unwrap_or(tri[2]),
        ];
        for edge in 0..3 {
            let (a, b) = (p[edge], p[(edge + 1) % 3]);
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(other) = first_edge.get(&key) {
                let root_a = find(&mut parent, index);
                let root_b = find(&mut parent, *other);
                if root_a != root_b {
                    parent[root_a] = root_b;
                }
            } else {
                first_edge.insert(key, index);
            }
        }
    }
    let mut builder = Builder::new(source, 0, triangle_count);
    let mut map: HashMap<(usize, u32), u32> = HashMap::new();
    for (index, tri) in source.indices.chunks_exact(3).enumerate() {
        let root = find(&mut parent, index);
        let mut mapped = [0_u32; 3];
        for (corner, old) in tri.iter().enumerate() {
            let old = *old;
            if old as usize >= source.point_count() {
                mapped[corner] = u32::MAX;
                continue;
            }
            mapped[corner] = *map.entry((root, old)).or_insert_with(|| {
                builder.point(
                    source.positions[old as usize],
                    source.normals.get(old as usize).copied().unwrap_or(Vec3::Y),
                    source
                        .colors
                        .get(old as usize)
                        .copied()
                        .unwrap_or(Vec3::ONE),
                    source.pscale.get(old as usize).copied().unwrap_or(1.0),
                    old as usize,
                )
            });
        }
        if mapped[0] != mapped[1] && mapped[1] != mapped[2] && mapped[2] != mapped[0] {
            builder.out.add_tri(mapped[0], mapped[1], mapped[2]);
        }
    }
    builder.finish()
}

fn triangles(source: &Geometry) -> Vec<[u32; 3]> {
    source
        .indices
        .chunks_exact(3)
        .map(|tri| [tri[0], tri[1], tri[2]])
        .collect()
}

fn split(source: &Geometry, iterations: i32, edges_split: bool) -> Geometry {
    let mut current = source.clone();
    let iterations = iterations.clamp(1, 3) as usize;
    for _ in 0..iterations {
        if current.point_count() * 4 > MAX_POINTS {
            break;
        }
        let mut builder = Builder::new(&current, 0, current.tri_count() * 4);
        for tri in current.indices.chunks_exact(3) {
            let a = tri[0] as usize;
            let b = tri[1] as usize;
            let c = tri[2] as usize;
            if a >= current.point_count()
                || b >= current.point_count()
                || c >= current.point_count()
            {
                continue;
            }
            if edges_split {
                let ab = (current.positions[a] + current.positions[b]) * 0.5;
                let bc = (current.positions[b] + current.positions[c]) * 0.5;
                let ca = (current.positions[c] + current.positions[a]) * 0.5;
                let normal = face_normal(&current, a, b, c);
                let color = (current.colors[a] + current.colors[b] + current.colors[c]) / 3.0;
                let pscale = (current.pscale[a] + current.pscale[b] + current.pscale[c]) / 3.0;
                let pa = builder.point(
                    current.positions[a],
                    current.normals[a],
                    current.colors[a],
                    current.pscale[a],
                    a,
                );
                let pb = builder.point(
                    current.positions[b],
                    current.normals[b],
                    current.colors[b],
                    current.pscale[b],
                    b,
                );
                let pc = builder.point(
                    current.positions[c],
                    current.normals[c],
                    current.colors[c],
                    current.pscale[c],
                    c,
                );
                let pab = builder.point(ab, normal, color, pscale, a);
                let pbc = builder.point(bc, normal, color, pscale, b);
                let pca = builder.point(ca, normal, color, pscale, c);
                builder.out.add_tri(pa, pab, pca);
                builder.out.add_tri(pab, pb, pbc);
                builder.out.add_tri(pca, pbc, pc);
                builder.out.add_tri(pab, pbc, pca);
            } else {
                let center =
                    (current.positions[a] + current.positions[b] + current.positions[c]) / 3.0;
                let normal = face_normal(&current, a, b, c);
                let color = (current.colors[a] + current.colors[b] + current.colors[c]) / 3.0;
                let pscale = (current.pscale[a] + current.pscale[b] + current.pscale[c]) / 3.0;
                let pa = builder.point(
                    current.positions[a],
                    current.normals[a],
                    current.colors[a],
                    current.pscale[a],
                    a,
                );
                let pb = builder.point(
                    current.positions[b],
                    current.normals[b],
                    current.colors[b],
                    current.pscale[b],
                    b,
                );
                let pc = builder.point(
                    current.positions[c],
                    current.normals[c],
                    current.colors[c],
                    current.pscale[c],
                    c,
                );
                let pd = builder.point(center, normal, color, pscale, a);
                builder.out.add_tri(pa, pb, pd);
                builder.out.add_tri(pb, pc, pd);
                builder.out.add_tri(pc, pa, pd);
            }
        }
        current = builder.finish();
    }
    current
}

fn original_point(builder: &mut Builder, source: &Geometry, remap: &mut [u32], index: u32) -> u32 {
    let index = index as usize;
    if remap[index] == u32::MAX {
        remap[index] = builder.point(
            source.positions[index],
            source.normals.get(index).copied().unwrap_or(Vec3::Y),
            source.colors.get(index).copied().unwrap_or(Vec3::ONE),
            source.pscale.get(index).copied().unwrap_or(1.0),
            index,
        );
    }
    remap[index]
}

/// Cut every logical polygon with the plane and keep both sides. Each side
/// receives one polygon per input polygon, with the cut points shared along
/// that polygon; a quad cut in two gives two polygons, not four triangles.
fn poly_cut(source: &Geometry, position: f32, axis: usize) -> Geometry {
    let axis = axis.min(2);
    let coordinate = |point: Vec3| match axis {
        0 => point.x,
        1 => point.y,
        _ => point.z,
    };
    let faces = source.logical_polygons();
    let mut builder = Builder::new(source, source.point_count(), source.tri_count() * 2);
    let mut original = vec![u32::MAX; source.point_count()];
    let mut cuts: HashMap<(u32, u32), u32> = HashMap::new();
    for face in faces {
        if face.len() < 3
            || face
                .iter()
                .any(|index| *index as usize >= source.point_count())
        {
            continue;
        }
        let distances: Vec<f32> = face
            .iter()
            .map(|index| coordinate(source.positions[*index as usize]) - position)
            .collect();
        let all_zero = distances.iter().all(|value| value.abs() <= 1e-6);
        if all_zero {
            let ring: Vec<u32> = face
                .iter()
                .map(|index| original_point(&mut builder, source, &mut original, *index))
                .collect();
            builder.out.add_polygon(&ring);
            continue;
        }
        let has_positive = distances.iter().any(|value| *value > 1e-6);
        let has_negative = distances.iter().any(|value| *value < -1e-6);
        let sides: &[bool] = match (has_positive, has_negative) {
            (true, true) => &[true, false],
            (true, false) => &[true],
            (false, true) => &[false],
            (false, false) => &[true],
        };
        for &positive in sides {
            let inside = |value: f32| {
                if positive {
                    value >= -1e-6
                } else {
                    value <= 1e-6
                }
            };
            let mut polygon: Vec<u32> = Vec::with_capacity(face.len() + 1);
            for corner in 0..face.len() {
                let next = (corner + 1) % face.len();
                let (a, b) = (face[corner], face[next]);
                let (da, db) = (distances[corner], distances[next]);
                if inside(da) {
                    polygon.push(original_point(&mut builder, source, &mut original, a));
                }
                if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
                    let key = if a < b { (a, b) } else { (b, a) };
                    let cut = *cuts.entry(key).or_insert_with(|| {
                        let t = da / (da - db);
                        let pa = source.positions[a as usize];
                        let pb = source.positions[b as usize];
                        let color = source
                            .colors
                            .get(a as usize)
                            .copied()
                            .unwrap_or(Vec3::ONE)
                            .lerp(
                                source.colors.get(b as usize).copied().unwrap_or(Vec3::ONE),
                                t,
                            );
                        let normal = source
                            .normals
                            .get(a as usize)
                            .copied()
                            .unwrap_or(Vec3::Y)
                            .lerp(
                                source.normals.get(b as usize).copied().unwrap_or(Vec3::Y),
                                t,
                            )
                            .normalize_or(Vec3::Y);
                        let from_scale = source.pscale.get(a as usize).copied().unwrap_or(1.0);
                        let to_scale = source.pscale.get(b as usize).copied().unwrap_or(1.0);
                        let pscale = from_scale + (to_scale - from_scale) * t;
                        builder.point(pa.lerp(pb, t), normal, color, pscale, a as usize)
                    });
                    polygon.push(cut);
                }
            }
            if polygon.len() > 1 && polygon.first() == polygon.last() {
                polygon.pop();
            }
            let mut clean: Vec<u32> = Vec::with_capacity(polygon.len());
            for point in polygon {
                if clean.last() != Some(&point) {
                    clean.push(point);
                }
            }
            if clean.len() > 1 && clean.first() == clean.last() {
                clean.pop();
            }
            if clean.len() >= 3 {
                builder.out.add_polygon(&clean);
            }
        }
    }
    builder.finish()
}

fn poly_doctor(source: &Geometry, distance: f32) -> Geometry {
    stitch(source, distance)
}

fn triangulate_2d(source: &Geometry) -> Geometry {
    let loops = boundary_loops(source);
    if loops.is_empty() {
        return source.clone();
    }
    let mut builder = Builder::new(source, 0, loops.iter().map(Vec::len).sum());
    for loop_points in loops {
        let mut points = Vec::with_capacity(loop_points.len());
        for index in &loop_points {
            let index = *index as usize;
            points.push((index, source.positions[index]));
            builder.point(
                source.positions[index],
                source.normals.get(index).copied().unwrap_or(Vec3::Y),
                source.colors.get(index).copied().unwrap_or(Vec3::ONE),
                source.pscale.get(index).copied().unwrap_or(1.0),
                index,
            );
        }
        let center = points.iter().map(|(_, p)| *p).sum::<Vec3>() / points.len() as f32;
        let center_index = builder.point(center, Vec3::Y, Vec3::ONE, 1.0, points[0].0);
        let base = builder.out.point_count() as u32 - points.len() as u32 - 1;
        for step in 0..points.len() {
            let next = (step + 1) % points.len();
            builder
                .out
                .add_tri(base + step as u32, base + next as u32, center_index);
        }
    }
    builder.finish()
}

fn poly_soup(source: &Geometry) -> Geometry {
    let faces = source.logical_polygons();
    let mut builder = Builder::new(source, 0, source.tri_count());
    for face in faces {
        if face.len() < 3
            || face
                .iter()
                .any(|index| *index as usize >= source.point_count())
        {
            continue;
        }
        let mut map: HashMap<u32, u32> = HashMap::new();
        let mut ring = Vec::with_capacity(face.len());
        for old in face {
            let new = *map.entry(old).or_insert_with(|| {
                let index = old as usize;
                builder.point(
                    source.positions[index],
                    source.normals.get(index).copied().unwrap_or(Vec3::Y),
                    source.colors.get(index).copied().unwrap_or(Vec3::ONE),
                    source.pscale.get(index).copied().unwrap_or(1.0),
                    index,
                )
            });
            if ring.last() != Some(&new) {
                ring.push(new);
            }
        }
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() >= 3 {
            builder.out.add_polygon(&ring);
        }
    }
    builder.finish()
}

fn poly_bridge(first: Option<&Geometry>, second: Option<&Geometry>) -> Option<Geometry> {
    let first = first?;
    let second = second?;
    let count = first.point_count().min(second.point_count());
    if count < 2 {
        return Some(first.clone());
    }
    let mut builder = Builder::new(first, 0, (count - 1) * 2);
    for index in 0..count {
        let position = first.positions[index];
        builder.point(
            position,
            first.normals.get(index).copied().unwrap_or(Vec3::Y),
            first.colors.get(index).copied().unwrap_or(Vec3::ONE),
            1.0,
            index,
        );
    }
    for index in 0..count {
        let position = second.positions[index];
        builder.point(
            position,
            second.normals.get(index).copied().unwrap_or(Vec3::Y),
            second.colors.get(index).copied().unwrap_or(Vec3::ONE),
            1.0,
            index,
        );
    }
    for index in 0..count - 1 {
        let a = index as u32;
        let b = a + 1;
        let c = (count + index + 1) as u32;
        let d = c - 1;
        builder.out.add_tri(a, b, c);
        builder.out.add_tri(a, c, d);
    }
    Some(builder.finish())
}

fn poly_expand_2d(source: &Geometry, distance: f32) -> Geometry {
    let loops = boundary_loops(source);
    if loops.is_empty() {
        return source.clone();
    }
    let mut out = source.clone();
    let distance = distance.abs();
    for loop_points in loops {
        let center = loop_points
            .iter()
            .filter_map(|index| source.positions.get(*index as usize))
            .copied()
            .sum::<Vec3>()
            / loop_points.len().max(1) as f32;
        for index in loop_points {
            if let Some(position) = out.positions.get_mut(index as usize) {
                let offset = center - *position;
                let flat = Vec3::new(offset.x, 0.0, offset.z);
                *position += flat.normalize_or_zero() * distance;
            }
        }
    }
    out
}

fn poly_hinge(source: &Geometry, angle: f32, group: &str) -> Geometry {
    let mut out = source.clone();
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
    if members.is_empty() {
        return out;
    }
    let center = members
        .iter()
        .filter_map(|index| source.positions.get(*index))
        .copied()
        .sum::<Vec3>()
        / members.len() as f32;
    let matrix = Mat4::from_translation(center)
        * Mat4::from_rotation_x(angle.to_radians())
        * Mat4::from_translation(-center);
    for index in members {
        if let Some(position) = out.positions.get_mut(index) {
            *position = matrix.transform_point3(*position);
        }
    }
    out
}

fn poly_patch(source: &Geometry) -> Geometry {
    let loops = boundary_loops(source);
    if loops.is_empty() {
        return source.clone();
    }
    let mut builder = Builder::new(source, 0, loops.iter().map(Vec::len).sum());
    for loop_points in loops {
        let base = builder.out.point_count() as u32;
        for index in &loop_points {
            let index = *index as usize;
            builder.point(
                source.positions[index],
                source.normals.get(index).copied().unwrap_or(Vec3::Y),
                source.colors.get(index).copied().unwrap_or(Vec3::ONE),
                1.0,
                index,
            );
        }
        for step in 1..loop_points.len() - 1 {
            builder
                .out
                .add_tri(base, base + step as u32, base + step as u32 + 1);
        }
    }
    builder.finish()
}

fn connect_pieces(
    first: Option<&Geometry>,
    second: Option<&Geometry>,
    distance: f32,
) -> Option<Geometry> {
    let first = first?;
    let second = second?;
    if first.point_count().saturating_mul(second.point_count()) > 4_000_000 {
        return Some(first.clone());
    }
    let limit = distance.abs().max(1e-6);
    let mut pairs = Vec::new();
    for a in &first.positions {
        let mut best = limit;
        let mut target = None;
        for b in &second.positions {
            let squared = (*a - *b).length_squared();
            if squared <= best * best {
                best = squared.sqrt();
                target = Some(*b);
            }
        }
        if let Some(b) = target {
            pairs.push((*a, b));
        }
    }
    Some(segments(&pairs))
}

fn edge_fracture(source: &Geometry, group: &str) -> Geometry {
    if group.trim().is_empty() || !source.groups.points.contains_key(group.trim()) {
        return source.clone();
    }
    let members: std::collections::HashSet<u32> = source
        .groups
        .points
        .get(group.trim())
        .map(|list| list.iter().copied().collect())
        .unwrap_or_default();
    let mut builder = Builder::new(source, 0, source.tri_count());
    let mut remap = vec![u32::MAX; source.point_count()];
    for tri in source.indices.chunks_exact(3) {
        let fracture = tri.iter().any(|index| members.contains(index));
        let mut mapped = [0_u32; 3];
        for (corner, index) in tri.iter().enumerate() {
            let index = *index as usize;
            if index >= source.point_count() {
                mapped[corner] = u32::MAX;
                continue;
            }
            let point = if fracture {
                builder.point(
                    source.positions[index],
                    source.normals.get(index).copied().unwrap_or(Vec3::Y),
                    source.colors.get(index).copied().unwrap_or(Vec3::ONE),
                    source.pscale.get(index).copied().unwrap_or(1.0),
                    index,
                )
            } else {
                if remap[index] == u32::MAX {
                    remap[index] = builder.point(
                        source.positions[index],
                        source.normals.get(index).copied().unwrap_or(Vec3::Y),
                        source.colors.get(index).copied().unwrap_or(Vec3::ONE),
                        source.pscale.get(index).copied().unwrap_or(1.0),
                        index,
                    );
                }
                remap[index]
            };
            mapped[corner] = point;
        }
        if mapped[0] != mapped[1] && mapped[1] != mapped[2] && mapped[2] != mapped[0] {
            builder.out.add_tri(mapped[0], mapped[1], mapped[2]);
        }
    }
    builder.finish()
}

fn linear_reduce(source: &Geometry, tolerance: f32) -> Geometry {
    if source.tri_count() > 0 || source.point_count() < 3 {
        return source.clone();
    }
    let tolerance = tolerance.abs().max(1e-6);
    let mut kept = vec![source.positions[0]];
    for index in 1..source.point_count() - 1 {
        let previous = *kept.last().unwrap();
        let current = source.positions[index];
        let next = source.positions[index + 1];
        let line = (next - previous).normalize_or_zero();
        let offset = (current - previous) - line * (current - previous).dot(line);
        if offset.length() > tolerance {
            kept.push(current);
        }
    }
    if let Some(last) = source.positions.last() {
        kept.push(*last);
    }
    point_path(&kept, false)
}

fn contours(source: &Geometry) -> Geometry {
    let pairs: Vec<(Vec3, Vec3)> = boundary_edges(source)
        .into_iter()
        .filter_map(|(a, b)| {
            Some((
                *source.positions.get(a as usize)?,
                *source.positions.get(b as usize)?,
            ))
        })
        .collect();
    segments(&pairs)
}

fn centroid(source: &Geometry) -> Geometry {
    if source.point_count() == 0 {
        return Geometry::new();
    }
    let center = source.positions.iter().copied().sum::<Vec3>() / source.point_count() as f32;
    let mut out = Geometry::with_capacity(1, 0);
    out.add_point(center, Vec3::Y, Vec3::ONE, 1.0);
    out
}

fn enumerate_pairs(source: &Geometry) -> Geometry {
    let mut out = source.clone();
    let list = edges(source);
    let mut first = vec![-1.0_f32; source.point_count()];
    let mut count = vec![0.0_f32; source.point_count()];
    for (index, (a, b)) in list.iter().enumerate() {
        for point in [*a as usize, *b as usize] {
            if point < first.len() {
                if first[point] < 0.0 {
                    first[point] = index as f32;
                }
                count[point] += 1.0;
            }
        }
    }
    out.attributes.floats.insert("pair".to_string(), first);
    out.attributes
        .floats
        .insert("pair_count".to_string(), count);
    out
}
