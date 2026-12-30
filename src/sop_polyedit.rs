//! Polygon drawing and editing operators: PolyDraw, PolyFill, PolyFrame,
//! PolyExpand2D, PolyPath and PolyKnit. Every operator emits logical polygons
//! or polylines through the topology sidecar, so a quad stays a quad and a
//! drawn n-gon stays one polygon primitive.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use glam::Vec3;

use crate::attributes::Attributes;
use crate::geometry::{Geometry, MAX_POINTS, Topology, TopologyPrim};
use crate::sop_extra::weld;

const EPSILON: f32 = 1e-5;

pub(crate) fn append_copy_attributes(out: &mut Geometry, src: &Geometry, source: usize) {
    for (name, column) in out.attributes.floats.iter_mut() {
        let value = src
            .attributes
            .floats
            .get(name)
            .and_then(|column| column.get(source))
            .copied()
            .unwrap_or(0.0);
        column.push(value);
    }
    for (name, column) in out.attributes.ints.iter_mut() {
        let value = src
            .attributes
            .ints
            .get(name)
            .and_then(|column| column.get(source))
            .copied()
            .unwrap_or(0);
        column.push(value);
    }
    for (name, column) in out.attributes.vectors.iter_mut() {
        let value = src
            .attributes
            .vectors
            .get(name)
            .and_then(|column| column.get(source))
            .copied()
            .unwrap_or(Vec3::ZERO);
        column.push(value);
    }
    for (name, column) in out.attributes.arrays.iter_mut() {
        let value = src
            .attributes
            .arrays
            .get(name)
            .and_then(|column| column.get(source))
            .cloned()
            .unwrap_or_default();
        column.push(value);
    }
    for (name, column) in out.attributes.vector_arrays.iter_mut() {
        let value = src
            .attributes
            .vector_arrays
            .get(name)
            .and_then(|column| column.get(source))
            .cloned()
            .unwrap_or_default();
        column.push(value);
    }
    for (name, column) in out.attributes.strings.iter_mut() {
        let value = src
            .attributes
            .strings
            .get(name)
            .and_then(|column| column.get(source))
            .cloned()
            .unwrap_or_default();
        column.push(value);
    }
    for (name, column) in out.attributes.dicts.iter_mut() {
        let value = src
            .attributes
            .dicts
            .get(name)
            .and_then(|column| column.get(source))
            .cloned()
            .unwrap_or_default();
        column.push(value);
    }
    for (name, column) in out.attributes.string_arrays.iter_mut() {
        let value = src
            .attributes
            .string_arrays
            .get(name)
            .and_then(|column| column.get(source))
            .cloned()
            .unwrap_or_default();
        column.push(value);
    }
}

pub(crate) fn append_copy_point(
    out: &mut Geometry,
    src: &Geometry,
    source: usize,
    position: Vec3,
) -> u32 {
    let normal = src.normals.get(source).copied().unwrap_or(Vec3::Y);
    let color = src.colors.get(source).copied().unwrap_or(Vec3::ONE);
    let scale = src.pscale.get(source).copied().unwrap_or(1.0);
    let index = out.add_point(position, normal, color, scale);
    append_copy_attributes(out, src, source);
    index
}

fn clear_faces(out: &mut Geometry) {
    out.indices.clear();
    out.topology = None;
    out.prim_attributes = Attributes::default();
    out.vertex_attributes = Attributes::default();
    out.vertex_groups = Default::default();
    out.edge_groups = Default::default();
    out.prim_groups.clear();
}

fn new_polyline(points: &[Vec3]) -> Geometry {
    let mut out = Geometry::with_capacity(points.len(), 0);
    for position in points {
        out.add_point(*position, Vec3::Y, Vec3::ONE, 1.0);
    }
    if points.len() >= 2 {
        out.topology = Some(Topology {
            prims: vec![TopologyPrim {
                kind: "polyline".to_string(),
                points: (0..points.len() as u32).collect(),
                triangles: Vec::new(),
            }],
        });
    }
    out
}

// ---- PolyDraw ---------------------------------------------------------------

/// World-space point for a construction-plane coordinate: plane 0 is ground
/// XZ (height is Y), plane 1 is XY (height is Z), plane 2 is YZ (height is X).
fn plane_point(plane: usize, height: f32, a: f32, b: f32, offset: f32) -> Vec3 {
    match plane {
        1 => Vec3::new(a, b, height + offset),
        2 => Vec3::new(height + offset, a, b),
        _ => Vec3::new(a, height + offset, b),
    }
}

fn plane_axes(plane: usize) -> (Vec3, Vec3, Vec3) {
    match plane {
        1 => (Vec3::X, Vec3::Y, Vec3::Z),
        2 => (Vec3::Y, Vec3::Z, Vec3::X),
        _ => (Vec3::X, Vec3::Z, Vec3::Y),
    }
}

/// Pair of plane coordinates and normal offset from a world position.
fn plane_coords(plane: usize, height: f32, position: Vec3) -> (f32, f32, f32) {
    match plane {
        1 => (position.x, position.y, position.z - height),
        2 => (position.y, position.z, position.x - height),
        _ => (position.x, position.z, position.y - height),
    }
}

fn parse_draw_points(text: &str) -> Vec<(f32, f32, f32)> {
    let mut points = Vec::new();
    for chunk in text.split([';', '\n', '\r']) {
        let numbers: Vec<f32> = chunk
            .split(|c: char| c == ',' || c.is_whitespace() || c == '(' || c == ')')
            .filter(|token| !token.is_empty())
            .filter_map(|token| token.parse::<f32>().ok())
            .filter(|value| value.is_finite())
            .collect();
        if numbers.len() >= 2 {
            points.push((
                numbers[0],
                numbers[1],
                numbers.get(2).copied().unwrap_or(0.0),
            ));
        }
        if points.len() >= MAX_POINTS {
            break;
        }
    }
    points
}

pub fn draw_points(plane: usize, height: f32, text: &str) -> Vec<Vec3> {
    parse_draw_points(text)
        .into_iter()
        .map(|(a, b, offset)| plane_point(plane, height, a, b, offset))
        .collect()
}

/// Format world points as the PolyDraw node's `Points` parameter, using the
/// construction plane's own two coordinates and an optional third offset.
pub fn draw_text(plane: usize, height: f32, points: &[Vec3]) -> String {
    points
        .iter()
        .map(|point| {
            let (a, b, offset) = plane_coords(plane, height, *point);
            if offset.abs() > 1e-4 {
                format!("{a:.3}, {b:.3}, {offset:.3}")
            } else {
                format!("{a:.3}, {b:.3}")
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn poly_draw(
    plane: usize,
    height: f32,
    points_text: &str,
    closed: bool,
    fill: bool,
    divisions: i32,
    group: &str,
) -> Geometry {
    let raw = draw_points(plane, height, points_text);
    let divisions = divisions.clamp(1, 64) as usize;
    if raw.is_empty() {
        return Geometry::new();
    }
    let mut ring: Vec<Vec3> = Vec::new();
    if raw.len() == 1 || divisions == 1 {
        ring = raw.clone();
    } else {
        let spans = if closed { raw.len() } else { raw.len() - 1 };
        for span in 0..spans {
            let a = raw[span];
            let b = raw[(span + 1) % raw.len()];
            for step in 0..divisions {
                let t = step as f32 / divisions as f32;
                ring.push(a.lerp(b, t));
            }
        }
        if !closed {
            ring.push(raw[raw.len() - 1]);
        }
    }
    if ring.len() < 2 {
        return new_polyline(&ring);
    }
    if closed && fill && ring.len() >= 3 {
        let mut out = Geometry::with_capacity(ring.len(), ring.len().saturating_sub(2));
        for position in &ring {
            out.add_point(*position, Vec3::Y, Vec3::ONE, 1.0);
        }
        let mut order: Vec<u32> = (0..ring.len() as u32).collect();
        // Make the face point along the construction plane's normal.
        let (_, _, normal) = plane_axes(plane);
        let mut newell = Vec3::ZERO;
        for index in 0..ring.len() {
            let a = ring[index];
            let b = ring[(index + 1) % ring.len()];
            newell += a.cross(b);
        }
        if newell.dot(normal) < 0.0 {
            order.reverse();
        }
        out.add_polygon(&order);
        if !group.trim().is_empty() {
            out.prim_groups.insert(group.trim().to_string(), vec![0]);
        }
        out.compute_normals();
        out
    } else {
        let mut display = ring.clone();
        if closed && display.len() > 2 {
            display.push(display[0]);
        }
        new_polyline(&display)
    }
}

// ---- PolyFill ---------------------------------------------------------------

/// Logical faces with their logical primitive index. Composite primitives are
/// expanded to render triangles but keep their parent prim index.
pub(crate) fn faces_with_prim_ids(geo: &Geometry, group: &str) -> Vec<(usize, Vec<u32>)> {
    let allowed: Option<HashSet<usize>> = if group.trim().is_empty() {
        None
    } else {
        Some(
            geo.prim_group(group)
                .into_iter()
                .map(|index| index as usize)
                .collect(),
        )
    };
    let mut faces = Vec::new();
    if let Some(topology) = geo.active_topology() {
        for (prim, record) in topology.prims.iter().enumerate() {
            if allowed.as_ref().is_some_and(|set| !set.contains(&prim)) {
                continue;
            }
            if record.kind == "point" || record.kind == "volume" || record.is_polyline() {
                continue;
            }
            if record.triangles.is_empty() && record.points.len() >= 3 {
                faces.push((prim, record.points.clone()));
            } else {
                for tri in record.render_triangles() {
                    faces.push((prim, tri.to_vec()));
                }
            }
        }
    } else {
        for (prim, tri) in geo.indices.chunks_exact(3).enumerate() {
            if allowed.as_ref().is_some_and(|set| !set.contains(&prim)) {
                continue;
            }
            faces.push((prim, tri.to_vec()));
        }
    }
    faces
}

/// Closed boundary loops of the selected faces, as welded point indices in
/// face-edge direction (region on the left).
fn selected_boundary_loops(geo: &Geometry, faces: &[(usize, Vec<u32>)]) -> Vec<Vec<u32>> {
    let count = geo.point_count();
    let reps = weld(geo, EPSILON);
    let mut counts: HashMap<(u32, u32), usize> = HashMap::new();
    let mut directed: Vec<(u32, u32)> = Vec::new();
    for (_, ring) in faces {
        if ring.len() < 3 {
            continue;
        }
        for index in 0..ring.len() {
            let a = ring[index] as usize;
            let b = ring[(index + 1) % ring.len()] as usize;
            if a >= count || b >= count || a == b {
                continue;
            }
            let ra = reps[a];
            let rb = reps[b];
            if ra == rb {
                continue;
            }
            let key = if ra < rb { (ra, rb) } else { (rb, ra) };
            *counts.entry(key).or_insert(0) += 1;
            directed.push((ra, rb));
        }
    }
    let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
    for (a, b) in directed {
        let key = if a < b { (a, b) } else { (b, a) };
        if counts.get(&key).copied().unwrap_or(0) == 1 {
            next.entry(a).or_default().push(b);
        }
    }
    if next.is_empty() {
        return Vec::new();
    }
    let mut used: HashSet<(u32, u32)> = HashSet::new();
    let mut starts: Vec<u32> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut loops = Vec::new();
    for start in starts {
        loop {
            let mut loop_points = Vec::new();
            let mut current = start;
            let mut closed = false;
            for _ in 0..=count {
                loop_points.push(current);
                let candidates = next.get(&current).cloned().unwrap_or_default();
                let mut stepped = None;
                for candidate in candidates {
                    if used.insert((current, candidate)) {
                        stepped = Some(candidate);
                        break;
                    }
                }
                let Some(candidate) = stepped else {
                    break;
                };
                current = candidate;
                if current == start {
                    closed = true;
                    break;
                }
            }
            if !closed || loop_points.len() < 3 {
                break;
            }
            loops.push(loop_points);
        }
    }
    loops
}

fn rebuild_without(out: &mut Geometry, src: &Geometry, selected: &HashSet<usize>) {
    let all = faces_with_prim_ids(src, "");
    clear_faces(out);
    for (prim, ring) in all {
        if !selected.contains(&prim) {
            out.add_polygon(&ring);
        }
    }
}

pub fn poly_fill(
    geo: &Geometry,
    group: &str,
    mode: usize,
    keep_original: bool,
    reverse: bool,
) -> Geometry {
    let faces = faces_with_prim_ids(geo, group);
    if faces.is_empty() || geo.point_count() == 0 {
        return geo.clone();
    }
    let loops = selected_boundary_loops(geo, &faces);
    if loops.is_empty() {
        return geo.clone();
    }
    let mut out = geo.clone();
    if !keep_original {
        let selected: HashSet<usize> = faces.iter().map(|(prim, _)| *prim).collect();
        rebuild_without(&mut out, geo, &selected);
    }
    for loop_points in loops {
        // The fill runs opposite to the boundary faces so the winding closes.
        let mut ring = loop_points;
        ring.reverse();
        if reverse {
            ring.reverse();
        }
        if mode == 0 {
            out.add_polygon(&ring);
        } else {
            let mut center = Vec3::ZERO;
            for point in &ring {
                center += geo.positions[*point as usize];
            }
            center /= ring.len() as f32;
            let hub = append_copy_point(&mut out, geo, ring[0] as usize, center);
            let mut triangles = Vec::with_capacity(ring.len());
            for index in 0..ring.len() {
                let a = ring[index];
                let b = ring[(index + 1) % ring.len()];
                triangles.push([hub, a, b]);
            }
            out.add_polygon_with_triangles(&ring, &triangles);
        }
    }
    out.compute_normals();
    out
}

// ---- PolyFrame --------------------------------------------------------------

fn path_tangent(geo: &Geometry, point: usize, count: usize) -> Vec3 {
    let position = geo.positions[point];
    let delta = if count < 2 {
        Vec3::X
    } else if point == 0 {
        geo.positions[1] - position
    } else if point + 1 == count {
        position - geo.positions[point - 1]
    } else {
        geo.positions[point + 1] - geo.positions[point - 1]
    };
    delta.normalize_or(Vec3::X)
}

pub fn poly_frame(
    geo: &Geometry,
    normal_name: &str,
    tangent_name: &str,
    bitangent_name: &str,
    normal_source: usize,
    edge_mode: usize,
    orthogonal: bool,
) -> Geometry {
    let mut out = geo.clone();
    let count = geo.point_count();
    if count == 0 {
        return out;
    }
    let mut neighbours: Vec<Vec<u32>> = vec![Vec::new(); count];
    let mut face_normals = vec![Vec3::ZERO; count];
    for tri in geo.indices.chunks_exact(3) {
        let [ia, ib, ic] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        if ia >= count || ib >= count || ic >= count {
            continue;
        }
        for (a, b) in [(ia, ib), (ib, ic), (ic, ia), (ia, ic), (ic, ib), (ib, ia)] {
            if !neighbours[a].contains(&(b as u32)) {
                neighbours[a].push(b as u32);
            }
        }
        let cross =
            (geo.positions[ib] - geo.positions[ia]).cross(geo.positions[ic] - geo.positions[ia]);
        face_normals[ia] += cross;
        face_normals[ib] += cross;
        face_normals[ic] += cross;
    }
    let point_path = geo.tri_count() == 0;
    let mut normals = Vec::with_capacity(count);
    let mut tangents = Vec::with_capacity(count);
    let mut bitangents = Vec::with_capacity(count);
    for point in 0..count {
        let stored = geo.normals.get(point).copied().unwrap_or(Vec3::Y);
        let mut normal = if normal_source == 1 && !point_path {
            let summed = face_normals[point];
            if summed.length_squared() > 1e-12 {
                summed.normalize()
            } else {
                stored
            }
        } else {
            stored
        };
        if normal.length_squared() < 1e-12 {
            normal = Vec3::Y;
        } else {
            normal = normal.normalize();
        }
        let mut tangent = if point_path {
            path_tangent(geo, point, count)
        } else {
            let mut best: Option<(f32, Vec3)> = None;
            for neighbour in &neighbours[point] {
                let delta = geo.positions[*neighbour as usize] - geo.positions[point];
                let length = delta.length();
                if length < 1e-7 {
                    continue;
                }
                match edge_mode {
                    1 => {
                        best = Some((0.0, delta));
                        break;
                    }
                    2 => {
                        if best.is_none_or(|(current, _)| length < current) {
                            best = Some((length, delta));
                        }
                    }
                    _ => {
                        if best.is_none_or(|(current, _)| length > current) {
                            best = Some((length, delta));
                        }
                    }
                }
            }
            best.map(|(_, delta)| delta)
                .unwrap_or_else(|| path_tangent(geo, point, count))
        };
        if orthogonal {
            let projected = tangent - normal * tangent.dot(normal);
            tangent = if projected.length_squared() > 1e-10 {
                projected.normalize()
            } else {
                let fallback = if normal.x.abs() < 0.9 {
                    Vec3::X
                } else {
                    Vec3::Z
                };
                (fallback - normal * fallback.dot(normal)).normalize_or(Vec3::X)
            };
        } else {
            tangent = tangent.normalize_or(Vec3::X);
        }
        let mut bitangent = normal.cross(tangent);
        bitangent = if bitangent.length_squared() > 1e-10 {
            bitangent.normalize()
        } else {
            Vec3::Z
        };
        normals.push(normal);
        tangents.push(tangent);
        bitangents.push(bitangent);
    }
    if !normal_name.trim().is_empty() {
        out.attributes
            .vectors
            .insert(normal_name.trim().to_string(), normals);
    }
    if !tangent_name.trim().is_empty() {
        out.attributes
            .vectors
            .insert(tangent_name.trim().to_string(), tangents);
    }
    if !bitangent_name.trim().is_empty() {
        out.attributes
            .vectors
            .insert(bitangent_name.trim().to_string(), bitangents);
    }
    out
}

// ---- PolyExpand2D -----------------------------------------------------------

fn plane_2d(plane: usize, position: Vec3) -> (f32, f32) {
    match plane {
        1 => (position.x, position.y),
        2 => (position.y, position.z),
        _ => (position.x, position.z),
    }
}

fn plane_vector(plane: usize, du: f32, dv: f32) -> Vec3 {
    match plane {
        1 => Vec3::new(du, dv, 0.0),
        2 => Vec3::new(0.0, du, dv),
        _ => Vec3::new(du, 0.0, dv),
    }
}

pub fn poly_expand_2d(
    source: &Geometry,
    group: &str,
    distance: f32,
    plane: usize,
    walls: bool,
    keep_original: bool,
    output_group: &str,
) -> Geometry {
    let faces = faces_with_prim_ids(source, group);
    if faces.is_empty() || source.point_count() == 0 || distance.abs() < 1e-6 {
        return source.clone();
    }
    let loops = selected_boundary_loops(source, &faces);
    if loops.is_empty() {
        return source.clone();
    }
    let mut out = source.clone();
    if !keep_original {
        let selected: HashSet<usize> = faces.iter().map(|(prim, _)| *prim).collect();
        rebuild_without(&mut out, source, &selected);
    }
    let mut created_prims = Vec::new();
    for loop_points in loops {
        let n = loop_points.len();
        if n < 3 {
            continue;
        }
        let coords: Vec<(f32, f32)> = loop_points
            .iter()
            .map(|index| plane_2d(plane, source.positions[*index as usize]))
            .collect();
        let mut area = 0.0f32;
        for index in 0..n {
            let a = coords[index];
            let b = coords[(index + 1) % n];
            area += a.0 * b.1 - b.0 * a.1;
        }
        let sign = if area >= 0.0 { 1.0 } else { -1.0 };
        let mut edge_normals = Vec::with_capacity(n);
        for index in 0..n {
            let a = coords[index];
            let b = coords[(index + 1) % n];
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let length = (dx * dx + dy * dy).sqrt().max(1e-8);
            edge_normals.push((dy / length * sign, -dx / length * sign));
        }
        let mut offset_points = Vec::with_capacity(n);
        for index in 0..n {
            let previous = edge_normals[(index + n - 1) % n];
            let next = edge_normals[index];
            let mut mx = previous.0 + next.0;
            let mut my = previous.1 + next.1;
            let length = (mx * mx + my * my).sqrt();
            if length < 1e-6 {
                mx = next.0;
                my = next.1;
            } else {
                mx /= length;
                my /= length;
            }
            let denominator = (mx * next.0 + my * next.1).max(0.25);
            let step = distance / denominator;
            let (du, dv) = (mx * step, my * step);
            let base = source.positions[loop_points[index] as usize];
            offset_points.push(append_copy_point(
                &mut out,
                source,
                loop_points[index] as usize,
                base + plane_vector(plane, du, dv),
            ));
        }
        if walls {
            for index in 0..n {
                let next = (index + 1) % n;
                let a = loop_points[index];
                let b = loop_points[next];
                let off_a = offset_points[index];
                let off_b = offset_points[next];
                created_prims.push(out.logical_prim_count() as u32);
                out.add_polygon(&[a, off_a, off_b, b]);
            }
        }
        created_prims.push(out.logical_prim_count() as u32);
        out.add_polygon(&offset_points);
    }
    if !output_group.trim().is_empty() && !created_prims.is_empty() {
        out.prim_groups
            .entry(output_group.trim().to_string())
            .or_default()
            .extend(created_prims);
    }
    out.compute_normals();
    out
}

// ---- PolyPath ---------------------------------------------------------------

pub fn poly_path(
    source: &Geometry,
    start: i32,
    end: i32,
    follow_edges: bool,
    divisions: i32,
    closed: bool,
    reverse: bool,
) -> Geometry {
    let count = source.point_count();
    if count == 0 {
        return Geometry::new();
    }
    let start = start.clamp(0, count as i32 - 1) as usize;
    let end = if end < 0 {
        count - 1
    } else {
        end.clamp(0, count as i32 - 1) as usize
    };
    let mut points: Vec<Vec3> = Vec::new();
    if follow_edges && source.tri_count() > 0 && start != end {
        let reps = weld(source, EPSILON);
        let mut adjacency: Vec<Vec<(u32, f32)>> = vec![Vec::new(); count];
        for tri in source.indices.chunks_exact(3) {
            let vertices = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            if vertices.iter().any(|index| *index >= count) {
                continue;
            }
            for edge in 0..3 {
                let a = vertices[edge];
                let b = vertices[(edge + 1) % 3];
                let ra = reps[a];
                let rb = reps[b];
                if ra == rb {
                    continue;
                }
                let length = source.positions[a].distance(source.positions[b]);
                adjacency[ra as usize].push((rb, length));
                adjacency[rb as usize].push((ra, length));
            }
        }
        let goal = reps[end];
        let origin = reps[start];
        let mut distance = vec![f32::INFINITY; count];
        let mut previous: Vec<Option<u32>> = vec![None; count];
        let mut heap: BinaryHeap<(Reverse<u64>, u32)> = BinaryHeap::new();
        distance[origin as usize] = 0.0;
        heap.push((Reverse(0), origin));
        while let Some((Reverse(cost), current)) = heap.pop() {
            if (cost as f32) / 1e6 > distance[current as usize] + 1e-6 {
                continue;
            }
            if current == goal {
                break;
            }
            for &(next, weight) in &adjacency[current as usize] {
                let candidate = distance[current as usize] + weight;
                if candidate + 1e-6 < distance[next as usize] {
                    distance[next as usize] = candidate;
                    previous[next as usize] = Some(current);
                    heap.push((Reverse((candidate * 1e6) as u64), next));
                }
            }
        }
        if distance[goal as usize].is_finite() {
            let mut chain = vec![end];
            let mut current = goal;
            let mut guard = 0usize;
            while current != origin && guard <= count {
                guard += 1;
                let Some(back) = previous[current as usize] else {
                    break;
                };
                // Walk back through welded positions to a real source point.
                let source_point = (0..count)
                    .find(|index| reps[*index] == back)
                    .unwrap_or(start);
                chain.push(source_point);
                current = back;
            }
            chain.push(start);
            chain.reverse();
            points = chain
                .into_iter()
                .map(|index| source.positions[index])
                .collect();
        }
    }
    if points.is_empty() {
        if start <= end {
            points = (start..=end).map(|index| source.positions[index]).collect();
        } else {
            points = (end..=start)
                .rev()
                .map(|index| source.positions[index])
                .collect();
        }
    }
    if reverse {
        points.reverse();
    }
    let divisions = divisions.clamp(1, 64) as usize;
    if divisions > 1 && points.len() >= 2 {
        let mut subdivided = Vec::with_capacity((points.len() - 1) * divisions + 1);
        for index in 0..points.len() - 1 {
            let a = points[index];
            let b = points[index + 1];
            for step in 0..divisions {
                let t = step as f32 / divisions as f32;
                subdivided.push(a.lerp(b, t));
            }
        }
        subdivided.push(points[points.len() - 1]);
        points = subdivided;
    }
    if closed && points.len() > 1 {
        points.push(points[0]);
    }
    let mut out = new_polyline(&points);
    out.detail_attributes = source.detail_attributes.clone();
    out
}

// ---- PolyKnit ---------------------------------------------------------------

fn resample_curve(curve: &[Vec3], target: usize) -> Vec<Vec3> {
    if curve.len() == target || curve.len() < 2 || target < 2 {
        return curve.to_vec();
    }
    let mut lengths = Vec::with_capacity(curve.len());
    let mut total = 0.0f32;
    for pair in curve.windows(2) {
        total += pair[0].distance(pair[1]);
        lengths.push(total);
    }
    if total < 1e-8 {
        return vec![curve[0]; target];
    }
    let mut result = Vec::with_capacity(target);
    let mut segment = 0usize;
    for index in 0..target {
        let wanted = total * index as f32 / (target - 1) as f32;
        while segment + 1 < lengths.len() && lengths[segment] < wanted {
            segment += 1;
        }
        let start = if segment == 0 {
            0.0
        } else {
            lengths[segment - 1]
        };
        let end = lengths[segment];
        let span = (end - start).max(1e-8);
        let t = ((wanted - start) / span).clamp(0.0, 1.0);
        result.push(curve[segment].lerp(curve[segment + 1], t));
    }
    result
}

pub fn poly_knit(
    source: &Geometry,
    group: &str,
    close: bool,
    flip_alternate: bool,
    divisions: i32,
    keep_curves: bool,
) -> Geometry {
    let allowed: Option<HashSet<usize>> = if group.trim().is_empty() {
        None
    } else {
        Some(
            source
                .prim_group(group)
                .into_iter()
                .map(|index| index as usize)
                .collect(),
        )
    };
    let mut curves: Vec<Vec<Vec3>> = Vec::new();
    if let Some(topology) = source.active_topology() {
        for (prim, record) in topology.prims.iter().enumerate() {
            if allowed.as_ref().is_some_and(|set| !set.contains(&prim)) {
                continue;
            }
            if !record.is_polyline() || record.points.len() < 2 {
                continue;
            }
            let mut points = Vec::with_capacity(record.points.len());
            let mut valid = true;
            for index in &record.points {
                match source.positions.get(*index as usize) {
                    Some(position) => points.push(*position),
                    None => {
                        valid = false;
                        break;
                    }
                }
            }
            if valid {
                curves.push(points);
            }
        }
    }
    if curves.is_empty() && source.tri_count() > 0 && group.trim().is_empty() {
        for mut loop_points in crate::sop_extra::boundary_loops(source) {
            if loop_points.len() >= 3 {
                loop_points.push(loop_points[0]);
            }
            if loop_points.len() >= 3 {
                curves.push(
                    loop_points
                        .iter()
                        .filter_map(|index| source.positions.get(*index as usize).copied())
                        .collect(),
                );
            }
        }
    }
    if curves.len() < 2 {
        return source.clone();
    }
    if flip_alternate {
        for (index, curve) in curves.iter_mut().enumerate() {
            if index % 2 == 1 {
                curve.reverse();
            }
        }
    }
    let divisions = divisions.clamp(1, 16) as usize;
    let longest = curves.iter().map(Vec::len).max().unwrap_or(0);
    let target = ((longest.saturating_sub(1)) * divisions + 1).clamp(2, 4096);
    let curves: Vec<Vec<Vec3>> = curves
        .iter()
        .map(|curve| resample_curve(curve, target))
        .collect();
    let mut out = Geometry::new();
    let mut point_ids: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut point_of = |position: Vec3| -> u32 {
        let scale = 1.0 / EPSILON;
        let key = (
            (position.x * scale).round() as i64,
            (position.y * scale).round() as i64,
            (position.z * scale).round() as i64,
        );
        *point_ids
            .entry(key)
            .or_insert_with(|| out.add_point(position, Vec3::Y, Vec3::ONE, 1.0))
    };
    let mut rows: Vec<Vec<u32>> = Vec::with_capacity(curves.len());
    for curve in &curves {
        let mut row = Vec::with_capacity(curve.len());
        for position in curve {
            row.push(point_of(*position));
        }
        rows.push(row);
    }
    let pairs = if close && rows.len() > 2 {
        rows.len()
    } else {
        rows.len() - 1
    };
    for pair in 0..pairs {
        let a = &rows[pair];
        let b = &rows[(pair + 1) % rows.len()];
        for column in 0..target - 1 {
            out.add_polygon(&[a[column], b[column], b[column + 1], a[column + 1]]);
        }
    }
    if keep_curves {
        out.ensure_topology();
        if let Some(topology) = out.topology.as_mut() {
            for row in &rows {
                topology.prims.push(TopologyPrim {
                    kind: "polyline".to_string(),
                    points: row.clone(),
                    triangles: Vec::new(),
                });
            }
        }
    }
    out.detail_attributes = source.detail_attributes.clone();
    out.compute_normals();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{box_mesh, grid_mesh};
    use glam::Vec2;

    #[test]
    fn poly_draw_makes_a_logical_polygon_on_the_ground_plane() {
        let drawn = poly_draw(0, 0.5, "0, 0; 1, 0; 1, 1; 0, 1", true, true, 1, "drawn");
        let polygons = drawn.logical_polygons();
        assert_eq!(polygons.len(), 1);
        assert_eq!(polygons[0].len(), 4);
        assert_eq!(drawn.point_count(), 4);
        assert!(
            drawn
                .positions
                .iter()
                .all(|point| (point.y - 0.5).abs() < 1e-5)
        );
        assert!(drawn.normals[0].y > 0.9, "ground polygon must face up");
        assert_eq!(drawn.prim_groups["drawn"], vec![0]);

        let open = poly_draw(1, 2.0, "0, 0; 1, 0; 1, 1", false, false, 2, "");
        assert_eq!(
            open.point_count(),
            5,
            "two spans at two divisions plus the end"
        );
        assert!(open.logical_polygons().is_empty());
        assert!(open.topology.as_ref().unwrap().prims[0].is_polyline());
        assert!((open.positions[0].z - 2.0).abs() < 1e-5);
        assert_eq!(
            draw_points(0, 0.0, &draw_text(0, 0.0, &[Vec3::new(1.0, 0.0, 2.0)]))[0],
            Vec3::new(1.0, 0.0, 2.0)
        );
    }

    #[test]
    fn poly_fill_modes_keep_logical_polygons_and_parameters_bite() {
        let cube = box_mesh(Vec3::ONE, 2);
        let pierced = crate::sop_ops::hole(&cube, "0-1");
        let before_prims = pierced.logical_prim_count();
        let polygon = poly_fill(&pierced, "", 0, true, false);
        assert_eq!(polygon.logical_prim_count(), before_prims + 1);
        let last = polygon
            .topology
            .as_ref()
            .unwrap()
            .prims
            .last()
            .unwrap()
            .clone();
        assert_eq!(last.kind, "polygon");
        assert!(last.points.len() >= 3);
        let normal = polygon.logical_prim_normal(before_prims).unwrap();
        let reversed = poly_fill(&pierced, "", 0, true, true);
        let reversed_normal = reversed.logical_prim_normal(before_prims).unwrap();
        assert!(normal.dot(reversed_normal) < -0.9, "Reverse flips the fill");

        let fan = poly_fill(&pierced, "", 1, true, false);
        assert_eq!(fan.point_count(), pierced.point_count() + 1);
        let fan_prim = fan.topology.as_ref().unwrap().prims.last().unwrap().clone();
        assert_eq!(fan_prim.kind, "polygon");
        assert!(
            !fan_prim.triangles.is_empty(),
            "fan mode keeps a pentagon-free logical polygon with hub triangles"
        );
        assert_eq!(fan.logical_prim_count(), before_prims + 1);

        let replaced = poly_fill(&pierced, "", 0, false, false);
        assert_eq!(replaced.logical_prim_count(), 1);
        assert_eq!(replaced.point_count(), pierced.point_count());

        let mut grouped = pierced.clone();
        grouped.prim_groups.insert("top".to_string(), vec![0]);
        let only_top = poly_fill(&grouped, "top", 0, true, false);
        assert!(only_top.logical_prim_count() > before_prims);
    }

    #[test]
    fn poly_frame_writes_orthogonal_frames_with_all_parameters() {
        let cube = box_mesh(Vec3::ONE, 1);
        let framed = poly_frame(&cube, "N", "t", "b", 1, 0, true);
        for (normal, tangent, bitangent) in framed.attributes.vectors["N"]
            .iter()
            .zip(&framed.attributes.vectors["t"])
            .zip(&framed.attributes.vectors["b"])
            .map(|((n, t), b)| (n, t, b))
        {
            assert!((normal.length() - 1.0).abs() < 1e-4);
            assert!((tangent.length() - 1.0).abs() < 1e-4);
            assert!((bitangent.length() - 1.0).abs() < 1e-4);
            assert!(normal.dot(*tangent).abs() < 1e-4, "orthogonal tangent");
            assert!(normal.dot(*bitangent).abs() < 1e-4);
            assert!(tangent.dot(*bitangent).abs() < 1e-4);
        }
        let raw = poly_frame(&cube, "", "t", "", 0, 1, false);
        assert!(!raw.attributes.vectors.contains_key("N"));
        assert!(!raw.attributes.vectors.contains_key("b"));
        assert!(raw.attributes.vectors.contains_key("t"));
        let shortest = poly_frame(&cube, "N", "t", "b", 0, 2, true);
        assert!(shortest.attributes.vectors["N"][0].is_finite());
        let line = crate::geometry::path_points(
            &[Vec3::ZERO, Vec3::X, Vec3::new(2.0, 1.0, 0.0)],
            false,
            1,
            false,
        );
        let path_frame = poly_frame(&line, "N", "t", "b", 0, 0, true);
        assert!((path_frame.attributes.vectors["t"][0] - Vec3::X).length() < 0.3);
    }

    #[test]
    fn poly_expand_2d_offsets_the_region_with_walls_and_groups() {
        let quad = grid_mesh(Vec2::ONE, 1);
        let base = quad.bounds();
        let expanded = poly_expand_2d(&quad, "", 0.25, 0, true, true, "border");
        assert_eq!(expanded.point_count(), quad.point_count() + 4);
        let bounds = expanded.bounds();
        assert!(
            (bounds.min.x - (base.min.x - 0.25)).abs() < 1e-3,
            "offset outwards on -x: {:?}",
            bounds.min
        );
        assert!((bounds.max.x - (base.max.x + 0.25)).abs() < 1e-3);
        assert_eq!(
            expanded.prim_groups["border"].len(),
            5,
            "four walls and the offset face"
        );
        assert_eq!(expanded.logical_prim_count(), quad.logical_prim_count() + 5);
        assert!(expanded.logical_polygons().len() >= 6);

        let no_walls = poly_expand_2d(&quad, "", 0.25, 0, false, true, "");
        assert_eq!(no_walls.logical_prim_count(), quad.logical_prim_count() + 1);

        let replaced = poly_expand_2d(&quad, "", 0.25, 0, true, false, "");
        assert_eq!(replaced.logical_prim_count(), 5);

        let shrunk = poly_expand_2d(&quad, "", -0.1, 0, false, false, "");
        let shrunk_max_x = shrunk
            .indices
            .iter()
            .map(|&index| shrunk.positions[index as usize].x)
            .fold(f32::MIN, f32::max);
        assert!(
            shrunk_max_x < base.max.x - 0.05,
            "shrunk max x: {shrunk_max_x}"
        );

        let xy = poly_expand_2d(&quad, "", 0.1, 1, true, true, "");
        assert!(xy.point_count() > quad.point_count());
    }

    #[test]
    fn poly_path_walks_edges_or_point_order_with_divisions_and_direction() {
        let grid = grid_mesh(Vec2::new(2.0, 2.0), 2);
        let direct = poly_path(&grid, 0, 3, false, 1, false, false);
        assert_eq!(direct.point_count(), 4);
        let closed = poly_path(&grid, 0, 3, false, 1, true, false);
        assert_eq!(closed.point_count(), 5);
        assert_eq!(closed.positions[0], closed.positions[4]);
        let reversed = poly_path(&grid, 0, 3, false, 1, false, true);
        assert!((reversed.positions[0] - grid.positions[3]).length() < 1e-5);
        let divided = poly_path(&grid, 0, 1, false, 3, false, false);
        assert_eq!(divided.point_count(), 4);
        let walked = poly_path(&grid, 0, 3, true, 1, false, false);
        assert_eq!(walked.positions[0], grid.positions[0]);
        assert!((walked.positions[walked.point_count() - 1] - grid.positions[3]).length() < 1e-5);
        assert!(walked.point_count() >= 3 && walked.point_count() <= 4);
        let last = poly_path(&grid, 0, -1, false, 1, false, false);
        assert_eq!(last.point_count(), grid.point_count());
    }

    fn polyline_of(points: &[Vec3]) -> Geometry {
        new_polyline(points)
    }

    #[test]
    fn poly_knit_bridges_curves_into_quads_with_all_parameters() {
        let a = polyline_of(&[
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ]);
        let b_curve = polyline_of(&[
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(2.0, 0.0, 1.0),
        ]);
        let mut curves = a.clone();
        curves.append(&b_curve);
        let knit = poly_knit(&curves, "", false, false, 1, false);
        assert_eq!(knit.point_count(), 6);
        assert_eq!(knit.logical_polygons().len(), 2);
        assert!(knit.logical_polygons().iter().all(|ring| ring.len() == 4));
        assert!(knit.normals[0].y > 0.9, "surface faces up");

        let divided = poly_knit(&curves, "", false, false, 2, false);
        assert_eq!(divided.logical_polygons().len(), 4);
        assert_eq!(divided.point_count(), 10);

        let kept = poly_knit(&curves, "", false, false, 1, true);
        assert!(
            kept.topology
                .as_ref()
                .unwrap()
                .prims
                .iter()
                .filter(|prim| prim.is_polyline())
                .count()
                == 2
        );
        assert_eq!(kept.logical_polygons().len(), 2);

        let mut three = curves.clone();
        let c_curve = polyline_of(&[
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(1.0, 0.0, 2.0),
            Vec3::new(2.0, 0.0, 2.0),
        ]);
        three.append(&c_curve);
        let closed = poly_knit(&three, "", true, false, 1, false);
        assert_eq!(
            closed.logical_polygons().len(),
            6,
            "three rows close into a tube of quads"
        );
        let flipped = poly_knit(&three, "", false, true, 1, false);
        assert_eq!(flipped.logical_polygons().len(), 4);

        let mut grouped = curves.clone();
        grouped.prim_groups.insert("rail".to_string(), vec![0]);
        let single = poly_knit(&grouped, "rail", false, false, 1, false);
        assert_eq!(
            single.logical_prim_count(),
            2,
            "group with one curve passes the input through"
        );
        assert!(single.logical_polygons().is_empty());
    }
}
