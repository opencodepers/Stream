//! Extra SOP operators: the curve, polygon, attribute, group and UV tools that
//! sit on top of `geometry`. Each function is pure: it reads its input and
//! returns a new `Geometry`, so the node library can call it from a `NodeDef`.

use std::collections::{HashMap, HashSet};

use glam::{Mat4, Vec2, Vec3};

use crate::attributes::{self, Attributes, Groups};
use crate::geometry::{self, Geometry, MAX_POINTS};

// ---- shared helpers -----------------------------------------------------------

fn average(values: &[f32], from: &[usize]) -> f32 {
    let mut sum = 0.0;
    let mut count = 0;
    for index in from {
        if let Some(value) = values.get(*index) {
            sum += *value;
            count += 1;
        }
    }
    if count == 0 { 0.0 } else { sum / count as f32 }
}

/// Append a point and extend every attribute column with the average of the
/// source points it came from. `dst` must already carry columns as long as
/// `src.point_count()`; a derived point adds exactly one value per column.
fn add_derived(
    src: &Geometry,
    dst: &mut Geometry,
    position: Vec3,
    normal: Vec3,
    color: Vec3,
    pscale: f32,
    from: &[usize],
) -> u32 {
    let index = dst.add_point(position, normal, color, pscale);
    let base = src.point_count();
    for (name, column) in &src.attributes.floats {
        let value = average(column, from);
        dst.attributes
            .floats
            .entry(name.clone())
            .or_insert_with(|| vec![0.0; base])
            .push(value);
    }
    for (name, column) in &src.attributes.vectors {
        let mut sum = Vec3::ZERO;
        let mut count = 0;
        for source in from {
            if let Some(value) = column.get(*source) {
                sum += *value;
                count += 1;
            }
        }
        let value = if count == 0 {
            Vec3::ZERO
        } else {
            sum / count as f32
        };
        dst.attributes
            .vectors
            .entry(name.clone())
            .or_insert_with(|| vec![Vec3::ZERO; base])
            .push(value);
    }
    index
}

/// Attribute columns for a rebuilt detail, copied from the source point each
/// new point came from.
fn copied_attributes(src: &Geometry, sources: &[usize]) -> Attributes {
    let mut out = Attributes::default();
    for (name, column) in &src.attributes.floats {
        out.floats.insert(
            name.clone(),
            sources
                .iter()
                .map(|index| column.get(*index).copied().unwrap_or(0.0))
                .collect(),
        );
    }
    for (name, column) in &src.attributes.ints {
        out.ints.insert(
            name.clone(),
            sources
                .iter()
                .map(|index| column.get(*index).copied().unwrap_or(0))
                .collect(),
        );
    }
    for (name, column) in &src.attributes.vectors {
        out.vectors.insert(
            name.clone(),
            sources
                .iter()
                .map(|index| column.get(*index).copied().unwrap_or(Vec3::ZERO))
                .collect(),
        );
    }
    out
}

/// Groups after a rebuild, with every old point mapped to its new index. A
/// point that is gone drops out of its groups.
fn remapped_groups(src: &Geometry, remap: &[u32]) -> Groups {
    let mut out = Groups::default();
    for (name, members) in &src.groups.points {
        let mut mapped: Vec<u32> = members
            .iter()
            .filter_map(|index| {
                remap
                    .get(*index as usize)
                    .copied()
                    .filter(|index| *index != u32::MAX)
            })
            .collect();
        mapped.sort_unstable();
        mapped.dedup();
        out.points.insert(name.clone(), mapped);
    }
    out
}

/// Groups for a detail where one source point can become many new points, as
/// in Facet: a member stays a member on every copy of that point.
fn copied_groups(src: &Geometry, sources: &[usize]) -> Groups {
    let mut out = Groups::default();
    let mut map: Vec<Vec<u32>> = vec![Vec::new(); src.point_count()];
    for (new, old) in sources.iter().enumerate() {
        if let Some(slot) = map.get_mut(*old) {
            slot.push(new as u32);
        }
    }
    for (name, members) in &src.groups.points {
        let mut mapped: Vec<u32> = members
            .iter()
            .flat_map(|member| map.get(*member as usize).cloned().unwrap_or_default())
            .collect();
        mapped.sort_unstable();
        mapped.dedup();
        out.points.insert(name.clone(), mapped);
    }
    out
}

/// Rebuild a detail from a triangle list, dropping unused points and keeping
/// attributes and groups on the points that survive.
fn compact_triangles(src: &Geometry, triangles: &[[u32; 3]]) -> Geometry {
    let count = src.point_count();
    let mut remap = vec![u32::MAX; count];
    let mut sources = Vec::new();
    let mut kept: Vec<[u32; 3]> = Vec::with_capacity(triangles.len());
    for tri in triangles {
        if tri.iter().any(|index| *index as usize >= count) {
            continue;
        }
        let mut mapped = [0_u32; 3];
        for (slot, index) in tri.iter().enumerate() {
            let source = *index as usize;
            if remap[source] == u32::MAX {
                remap[source] = sources.len() as u32;
                sources.push(source);
            }
            mapped[slot] = remap[source];
        }
        if mapped[0] != mapped[1] && mapped[1] != mapped[2] && mapped[2] != mapped[0] {
            kept.push(mapped);
        }
    }
    let mut out = Geometry::with_capacity(sources.len(), kept.len());
    for source in &sources {
        out.add_point(
            src.positions[*source],
            src.normals.get(*source).copied().unwrap_or(Vec3::Y),
            src.colors.get(*source).copied().unwrap_or(Vec3::ONE),
            src.pscale.get(*source).copied().unwrap_or(1.0),
        );
    }
    for tri in &kept {
        out.add_tri(tri[0], tri[1], tri[2]);
    }
    out.attributes = copied_attributes(src, &sources);
    out.groups = remapped_groups(src, &remap);
    out
}

fn face_normal(geo: &Geometry, a: usize, b: usize, c: usize) -> Vec3 {
    (geo.positions[b] - geo.positions[a])
        .cross(geo.positions[c] - geo.positions[a])
        .normalize_or_zero()
}

/// Map every point to the first point at the same position. Generators such
/// as the Box store one point per face for flat shading, so topology operators
/// weld by position before they look for edges.
fn position_welds(geo: &Geometry, epsilon: f32) -> Vec<u32> {
    let scale = 1.0 / epsilon.max(1e-6);
    let mut seen: HashMap<(i64, i64, i64), u32> = HashMap::with_capacity(geo.point_count());
    let mut reps = Vec::with_capacity(geo.point_count());
    for (index, position) in geo.positions.iter().enumerate() {
        let key = (
            (position.x * scale).round() as i64,
            (position.y * scale).round() as i64,
            (position.z * scale).round() as i64,
        );
        let rep = *seen.entry(key).or_insert(index as u32);
        reps.push(rep);
    }
    reps
}

fn unique_edges(geo: &Geometry) -> Vec<(u32, u32)> {
    let reps = position_welds(geo, 1e-5);
    let mut seen = HashSet::with_capacity(geo.tri_count() * 2);
    let mut edges = Vec::with_capacity(geo.tri_count() * 3 / 2);
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= geo.point_count()) {
            continue;
        }
        for edge in 0..3 {
            let a = reps[tri[edge] as usize];
            let b = reps[tri[(edge + 1) % 3] as usize];
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            if seen.insert(key) {
                edges.push(key);
            }
        }
    }
    edges
}

/// Union-find over point indices, used by Connectivity and Edge Collapse.
struct DisjointSet {
    parent: Vec<u32>,
}

impl DisjointSet {
    fn new(count: usize) -> Self {
        Self {
            parent: (0..count as u32).collect(),
        }
    }

    fn find(&mut self, mut index: u32) -> u32 {
        while self.parent[index as usize] != index {
            let parent = self.parent[index as usize];
            self.parent[index as usize] = self.parent[parent as usize];
            index = parent;
        }
        index
    }

    fn union(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        if a == b {
            return;
        }
        // The lower index wins, so the result does not depend on edge order.
        let (low, high) = if a < b { (a, b) } else { (b, a) };
        self.parent[high as usize] = low;
    }
}

// ---- curves -------------------------------------------------------------------

/// A point-only polyline through an `x y z` list, the Curve SOP. Unlike Path,
/// this always uses straight spans and keeps the control points as given.
pub fn curve(text: &str, closed: bool) -> Geometry {
    let points = geometry::control_points(text);
    geometry::path_points(&points, false, 1, closed)
}

/// Revolve a point profile around the Y axis, the Revolve SOP. Every profile
/// point becomes a ring; adjacent rings are joined with quads split into two
/// triangles. A full 360-degree turn closes the last ring onto the first.
pub fn revolve(profile: &Geometry, segments: u32, angle: f32) -> Geometry {
    let profile_len = profile.point_count();
    let segments = segments.clamp(3, 256) as usize;
    let angle = angle.clamp(-360.0, 360.0);
    if profile_len < 2 || angle.abs() < 1e-4 {
        return Geometry::new();
    }
    if profile_len.saturating_mul(segments) > MAX_POINTS {
        return Geometry::new();
    }
    let full = (angle.abs() - 360.0).abs() < 1e-3;
    let ring_count = if full { segments } else { segments + 1 };
    let mut out =
        Geometry::with_capacity(profile_len * ring_count, (profile_len - 1) * segments * 2);
    let mut rings: Vec<Vec<u32>> = Vec::with_capacity(ring_count);
    for step in 0..ring_count {
        let t = step as f32 / segments as f32;
        let rotation = Mat4::from_rotation_y(angle.to_radians() * t);
        let mut ring = Vec::with_capacity(profile_len);
        for point in 0..profile_len {
            let position = rotation.transform_point3(profile.positions[point]);
            ring.push(out.add_point(
                position,
                Vec3::Y,
                profile.colors.get(point).copied().unwrap_or(Vec3::ONE),
                1.0,
            ));
        }
        rings.push(ring);
    }
    let pairs = if full { ring_count } else { ring_count - 1 };
    for step in 0..pairs {
        let first = &rings[step];
        let second = &rings[(step + 1) % ring_count];
        for point in 0..profile_len - 1 {
            let a = first[point];
            let b = first[point + 1];
            let c = second[point + 1];
            let d = second[point];
            out.add_polygon(&[a, b, c, d]);
        }
    }
    out.compute_normals();
    out
}

/// Build a surface between two resampled curves. Both curves are resampled to
/// `points` so the spans line up even when the inputs have different counts.
fn append_surface(out: &mut Geometry, a: &Geometry, b: &Geometry, points: u32) {
    if a.point_count() < 2 || b.point_count() < 2 {
        return;
    }
    let a = geometry::resample(a, points);
    let b = geometry::resample(b, points);
    let count = a.point_count().min(b.point_count());
    if count < 2 || out.point_count().saturating_add(count * 2) > MAX_POINTS {
        return;
    }
    let base = out.point_count() as u32;
    for index in 0..count {
        out.add_point(a.positions[index], Vec3::Y, Vec3::ONE, 1.0);
        out.add_point(b.positions[index], Vec3::Y, Vec3::ONE, 1.0);
    }
    for index in 0..count - 1 {
        let a0 = base + (index * 2) as u32;
        let b0 = a0 + 1;
        let a1 = a0 + 2;
        let b1 = a0 + 3;
        out.add_polygon(&[a0, a1, b1, b0]);
    }
}

/// Loft a surface between the first two inputs, the Loft SOP.
pub fn loft(a: Option<&Geometry>, b: Option<&Geometry>, points: u32) -> Geometry {
    let (Some(a), Some(b)) = (a, b) else {
        return a.or(b).cloned().unwrap_or_default();
    };
    let mut out = Geometry::new();
    append_surface(&mut out, a, b, points.clamp(2, 256));
    out.compute_normals();
    out
}

/// Skin a surface through any number of curve inputs, the Skin SOP. Inputs
/// are joined in order, so two curves give a loft and three give two bands.
pub fn skin(inputs: &[Option<&Geometry>], count: usize, points: u32) -> Geometry {
    let curves: Vec<&Geometry> = (0..count.clamp(2, 8))
        .filter_map(|index| inputs.get(index).copied().flatten())
        .collect();
    if curves.len() < 2 {
        return curves
            .first()
            .map(|curve| (*curve).clone())
            .unwrap_or_default();
    }
    let mut out = Geometry::new();
    for pair in curves.windows(2) {
        append_surface(&mut out, pair[0], pair[1], points.clamp(2, 256));
    }
    out.compute_normals();
    out
}

/// Join two point paths end to end, the Join SOP, keeping attribute columns
/// aligned with the points they came from.
pub fn join(a: &Geometry, b: &Geometry) -> Geometry {
    let mut out = a.clone();
    let offset = out.point_count() as u32;
    if out.point_count().saturating_add(b.point_count()) > MAX_POINTS {
        return out;
    }
    out.positions.extend_from_slice(&b.positions);
    out.normals.extend_from_slice(&b.normals);
    out.colors.extend_from_slice(&b.colors);
    out.pscale.extend_from_slice(&b.pscale);
    for (name, column) in &b.attributes.floats {
        out.attributes
            .floats
            .entry(name.clone())
            .or_insert_with(|| vec![0.0; offset as usize])
            .extend_from_slice(column);
    }
    for (name, column) in &b.attributes.vectors {
        out.attributes
            .vectors
            .entry(name.clone())
            .or_insert_with(|| vec![Vec3::ZERO; offset as usize])
            .extend_from_slice(column);
    }
    for (name, members) in &b.groups.points {
        out.groups
            .points
            .entry(name.clone())
            .or_default()
            .extend(members.iter().map(|index| index + offset));
    }
    for (name, column) in &b.detail_attributes.floats {
        out.detail_attributes
            .floats
            .entry(name.clone())
            .or_insert_with(|| column.clone());
    }
    for (name, column) in &b.detail_attributes.vectors {
        out.detail_attributes
            .vectors
            .entry(name.clone())
            .or_insert_with(|| column.clone());
    }
    out
}

/// Close or open a point path, the Ends SOP. Closing repeats the first point
/// at the end; opening removes a repeated last point.
pub fn ends(path: &Geometry, close: bool) -> Geometry {
    let count = path.point_count();
    if count == 0 {
        return Geometry::new();
    }
    let mut out = path.clone();
    let first = path.positions[0];
    let last = path.positions[count - 1];
    if close {
        if first.distance_squared(last) > 1e-12 {
            out.add_point(
                first,
                path.normals.first().copied().unwrap_or(Vec3::Y),
                path.colors.first().copied().unwrap_or(Vec3::ONE),
                path.pscale.first().copied().unwrap_or(1.0),
            );
            for (name, column) in &path.attributes.floats {
                let value = column.first().copied().unwrap_or(0.0);
                out.attributes
                    .floats
                    .entry(name.clone())
                    .or_default()
                    .push(value);
            }
            for (name, column) in &path.attributes.vectors {
                let value = column.first().copied().unwrap_or(Vec3::ZERO);
                out.attributes
                    .vectors
                    .entry(name.clone())
                    .or_default()
                    .push(value);
            }
        }
    } else if first.distance_squared(last) <= 1e-12 && count > 1 {
        out.positions.pop();
        out.normals.pop();
        out.colors.pop();
        out.pscale.pop();
        for column in out.attributes.floats.values_mut() {
            column.pop();
        }
        for column in out.attributes.vectors.values_mut() {
            column.pop();
        }
        let last_index = (count - 1) as u32;
        for members in out.groups.points.values_mut() {
            members.retain(|index| *index != last_index);
        }
    }
    out
}

// ---- bounds and transforms ----------------------------------------------------

/// A box around the input bounds, the Bbox SOP. The box is a separate mesh
/// with the input's size plus padding on every side.
pub fn bbox(geo: &Geometry, padding: f32) -> Geometry {
    if geo.is_empty() {
        return Geometry::new();
    }
    let bounds = geo.bounds();
    let size = (bounds.size() + Vec3::splat(padding.max(0.0) * 2.0)).max(Vec3::splat(0.0001));
    geometry::box_mesh(size, 1).transformed(Mat4::from_translation(bounds.center()), Vec3::ONE)
}

/// A bounding box or sphere around the input, the Bound SOP.
pub fn bound(geo: &Geometry, shape: usize, padding: f32) -> Geometry {
    if geo.is_empty() {
        return Geometry::new();
    }
    let bounds = geo.bounds();
    let padding = padding.max(0.0);
    if shape == 1 {
        let radius = bounds.radius() + padding;
        return geometry::sphere_mesh(radius.max(0.001), 24)
            .transformed(Mat4::from_translation(bounds.center()), Vec3::ONE);
    }
    bbox(geo, padding)
}

/// Move the input so its bounds minimum, centre or maximum lands on the
/// origin along one axis, the Align SOP in its axis mode.
pub fn align(geo: &Geometry, axis: usize, mode: usize) -> Geometry {
    let mut out = geo.clone();
    if out.is_empty() {
        return out;
    }
    let bounds = geo.bounds();
    let offset = match mode {
        1 => -bounds.center(),
        2 => -bounds.max,
        _ => -bounds.min,
    };
    let delta = match axis {
        0 => Vec3::new(offset.x, 0.0, 0.0),
        1 => Vec3::new(0.0, offset.y, 0.0),
        _ => Vec3::new(0.0, 0.0, offset.z),
    };
    for position in &mut out.positions {
        *position += delta;
    }
    out
}

// ---- polygon tools ------------------------------------------------------------

/// Split every triangle corner into its own point with the face normal, the
/// Facet SOP. Attributes and groups follow the points they came from.
pub fn facet(geo: &Geometry) -> Geometry {
    let count = geo.point_count();
    if geo.tri_count() == 0 || geo.tri_count() * 3 > MAX_POINTS {
        return geo.clone();
    }
    let mut out = Geometry::with_capacity(geo.tri_count() * 3, geo.tri_count());
    let mut sources = Vec::with_capacity(geo.tri_count() * 3);
    for tri in geo.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= count || b >= count || c >= count {
            continue;
        }
        let normal = face_normal(geo, a, b, c);
        let base = out.point_count() as u32;
        for index in [a, b, c] {
            out.add_point(
                geo.positions[index],
                normal,
                geo.colors.get(index).copied().unwrap_or(Vec3::ONE),
                geo.pscale.get(index).copied().unwrap_or(1.0),
            );
            sources.push(index);
        }
        out.add_tri(base, base + 1, base + 2);
    }
    out.attributes = copied_attributes(geo, &sources);
    out.groups = copied_groups(geo, &sources);
    out
}

/// Sharpen the edges whose neighbouring faces meet at more than `angle`
/// degrees, the Edge Cusp SOP. Corners on a sharp edge become unique points;
/// every other corner stays shared and keeps its smooth normal.
pub fn edge_cusp(geo: &Geometry, angle: f32) -> Geometry {
    let count = geo.point_count();
    let tris = geo.tri_count();
    if tris == 0 || count == 0 {
        return geo.clone();
    }
    let mut source = geo.clone();
    source.compute_normals();
    let cos_limit = angle.clamp(0.0, 180.0).to_radians().cos();
    let mut faces: Vec<Vec3> = Vec::with_capacity(tris);
    for tri in geo.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= count || b >= count || c >= count {
            faces.push(Vec3::ZERO);
            continue;
        }
        faces.push(face_normal(geo, a, b, c));
    }
    let mut edge_faces: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (face, tri) in geo.indices.chunks_exact(3).enumerate() {
        for edge in 0..3 {
            let a = tri[edge];
            let b = tri[(edge + 1) % 3];
            edge_faces
                .entry(if a < b { (a, b) } else { (b, a) })
                .or_default()
                .push(face);
        }
    }
    let mut sharp = vec![[false; 3]; tris];
    for (face, tri) in geo.indices.chunks_exact(3).enumerate() {
        for edge in 0..3 {
            let a = tri[edge];
            let b = tri[(edge + 1) % 3];
            let key = if a < b { (a, b) } else { (b, a) };
            let is_sharp = edge_faces.get(&key).is_some_and(|neighbours| {
                neighbours.iter().any(|other| {
                    *other != face
                        && faces[*other] != Vec3::ZERO
                        && faces[face] != Vec3::ZERO
                        && faces[face].dot(faces[*other]) < cos_limit
                })
            });
            if is_sharp {
                sharp[face][edge] = true;
                sharp[face][(edge + 1) % 3] = true;
            }
        }
    }
    let mut out = source.clone();
    out.indices.clear();
    let mut derived: Vec<(usize, u32)> = Vec::new();
    for (face, tri) in geo.indices.chunks_exact(3).enumerate() {
        if tri.iter().any(|index| *index as usize >= count) {
            continue;
        }
        let mut corners = [0_u32; 3];
        for corner in 0..3 {
            let index = tri[corner] as usize;
            if sharp[face][corner] {
                corners[corner] = add_derived(
                    geo,
                    &mut out,
                    geo.positions[index],
                    faces[face],
                    geo.colors.get(index).copied().unwrap_or(Vec3::ONE),
                    geo.pscale.get(index).copied().unwrap_or(1.0),
                    &[index],
                );
                derived.push((index, corners[corner]));
            } else {
                corners[corner] = tri[corner];
            }
        }
        if corners[0] != corners[1] && corners[1] != corners[2] && corners[2] != corners[0] {
            out.add_tri(corners[0], corners[1], corners[2]);
        }
    }
    for members in out.groups.points.values_mut() {
        for (source, new) in &derived {
            if members.binary_search(&(*source as u32)).is_ok() {
                members.push(*new);
            }
        }
        members.sort_unstable();
    }
    out
}

fn edge_midpoint(
    source: &Geometry,
    out: &mut Geometry,
    cache: &mut HashMap<(u32, u32), u32>,
    i: u32,
    j: u32,
) -> u32 {
    let key = if i < j { (i, j) } else { (j, i) };
    if let Some(index) = cache.get(&key) {
        return *index;
    }
    let (left, right) = (i as usize, j as usize);
    let position = (source.positions[left] + source.positions[right]) * 0.5;
    let normal = (source.normals.get(left).copied().unwrap_or(Vec3::Y)
        + source.normals.get(right).copied().unwrap_or(Vec3::Y))
    .normalize_or(Vec3::Y);
    let color = (source.colors.get(left).copied().unwrap_or(Vec3::ONE)
        + source.colors.get(right).copied().unwrap_or(Vec3::ONE))
        * 0.5;
    let pscale = (source.pscale.get(left).copied().unwrap_or(1.0)
        + source.pscale.get(right).copied().unwrap_or(1.0))
        * 0.5;
    let index = add_derived(source, out, position, normal, color, pscale, &[left, right]);
    cache.insert(key, index);
    index
}

/// Split every polygon into one quad per side at its edge midpoints and face
/// centre, the Refine SOP. Quads stay quads, n-gons become n quads and a
/// triangle becomes three quads; no polygon is fanned into triangles. No
/// smoothing is applied, so the silhouette is unchanged.
pub fn refine(geo: &Geometry, iterations: i32) -> Geometry {
    let mut current = geo.clone();
    for _ in 0..iterations.clamp(1, 3) {
        let faces = current.logical_polygons();
        if faces.is_empty() || current.point_count().saturating_mul(4) > MAX_POINTS {
            break;
        }
        let source = current.clone();
        let mut out = source.clone();
        out.indices.clear();
        out.topology = None;
        out.prim_attributes = Attributes::default();
        out.prim_groups.clear();
        out.vertex_attributes = Attributes::default();
        out.vertex_groups = Default::default();
        out.edge_groups = Default::default();
        let mut cache: HashMap<(u32, u32), u32> = HashMap::new();
        let mut owners: Vec<usize> = Vec::new();
        for (face_index, face) in faces.iter().enumerate() {
            if face.len() < 3
                || face
                    .iter()
                    .any(|index| *index as usize >= source.point_count())
            {
                continue;
            }
            let mut mids = Vec::with_capacity(face.len());
            for corner in 0..face.len() {
                let a = face[corner];
                let b = face[(corner + 1) % face.len()];
                mids.push(edge_midpoint(&source, &mut out, &mut cache, a, b));
            }
            let mut center = Vec3::ZERO;
            let mut color = Vec3::ZERO;
            let mut pscale = 0.0;
            for index in face {
                let index = *index as usize;
                center += source.positions[index];
                color += source.colors.get(index).copied().unwrap_or(Vec3::ONE);
                pscale += source.pscale.get(index).copied().unwrap_or(1.0);
            }
            let divisor = face.len() as f32;
            center /= divisor;
            color /= divisor;
            pscale /= divisor;
            let a = source.positions[face[0] as usize];
            let b = source.positions[face[1] as usize];
            let c = source.positions[face[2] as usize];
            let normal = source
                .logical_prim_normal(face_index)
                .filter(|normal| *normal != Vec3::ZERO)
                .unwrap_or_else(|| (b - a).cross(c - a).normalize_or(Vec3::Y));
            let sources: Vec<usize> = face.iter().map(|index| *index as usize).collect();
            let hub = add_derived(&source, &mut out, center, normal, color, pscale, &sources);
            for corner in 0..face.len() {
                let previous = if corner == 0 {
                    face.len() - 1
                } else {
                    corner - 1
                };
                let quad = [face[corner], mids[corner], hub, mids[previous]];
                if quad[0] != quad[1]
                    && quad[1] != quad[2]
                    && quad[2] != quad[3]
                    && quad[3] != quad[0]
                {
                    out.add_polygon(&quad);
                    owners.push(face_index);
                }
            }
        }
        // Primitive attributes and groups follow the input face into each of
        // its refined quads.
        if owners.len() == out.logical_prim_count() {
            let rows = out.prim_storage_count();
            for (name, column) in &source.prim_attributes.floats {
                let mut values = vec![0.0; rows];
                for (prim, owner) in owners.iter().enumerate() {
                    let value = source
                        .prim_storage_row(*owner)
                        .and_then(|row| column.get(row).copied())
                        .unwrap_or(0.0);
                    for row in out.prim_storage_rows(prim).unwrap_or_default() {
                        if row < values.len() {
                            values[row] = value;
                        }
                    }
                }
                out.prim_attributes.floats.insert(name.clone(), values);
            }
            for (name, column) in &source.prim_attributes.vectors {
                let mut values = vec![Vec3::ZERO; rows];
                for (prim, owner) in owners.iter().enumerate() {
                    let value = source
                        .prim_storage_row(*owner)
                        .and_then(|row| column.get(row).copied())
                        .unwrap_or(Vec3::ZERO);
                    for row in out.prim_storage_rows(prim).unwrap_or_default() {
                        if row < values.len() {
                            values[row] = value;
                        }
                    }
                }
                out.prim_attributes.vectors.insert(name.clone(), values);
            }
            for (name, members) in &source.prim_groups {
                let mut mapped: Vec<u32> = Vec::new();
                for (prim, owner) in owners.iter().enumerate() {
                    if members.contains(&(*owner as u32)) {
                        mapped.push(prim as u32);
                    }
                }
                if !mapped.is_empty() {
                    out.prim_groups.insert(name.clone(), mapped);
                }
            }
        }
        if out.normals.len() != out.positions.len() {
            out.compute_normals();
        }
        current = out;
    }
    current
}

/// Remove triangles that are degenerate or smaller than `tolerance`, the
/// Debride SOP. Unused points are dropped and the survivors are renumbered.
pub fn debride(geo: &Geometry, tolerance: f32) -> Geometry {
    let tolerance = tolerance.max(0.0);
    let limit = (tolerance * tolerance).max(1e-12);
    let mut kept: Vec<[u32; 3]> = Vec::with_capacity(geo.tri_count());
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= geo.point_count()) {
            continue;
        }
        if tri[0] == tri[1] || tri[1] == tri[2] || tri[2] == tri[0] {
            continue;
        }
        let a = geo.positions[tri[0] as usize];
        let b = geo.positions[tri[1] as usize];
        let c = geo.positions[tri[2] as usize];
        if (b - a).cross(c - a).length_squared() * 0.25 < limit {
            continue;
        }
        kept.push([tri[0], tri[1], tri[2]]);
    }
    compact_triangles(geo, &kept)
}

/// Fill every open boundary loop with logical polygon faces, the PolyFill
/// SOP. This wrapper keeps the triangle-fan mode for existing callers.
pub fn poly_fill(geo: &Geometry) -> Geometry {
    crate::sop_polyedit::poly_fill(geo, "", 1, true, false)
}

/// Fill every open boundary loop with a fan around its centre (legacy fan).
pub fn poly_fill_fan(geo: &Geometry) -> Geometry {
    let count = geo.point_count();
    if count == 0 || geo.tri_count() == 0 {
        return geo.clone();
    }
    let reps = position_welds(geo, 1e-5);
    let mut counts: HashMap<(u32, u32), usize> = HashMap::new();
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= count) {
            continue;
        }
        for edge in 0..3 {
            let a = reps[tri[edge] as usize];
            let b = reps[tri[(edge + 1) % 3] as usize];
            if a == b {
                continue;
            }
            *counts
                .entry(if a < b { (a, b) } else { (b, a) })
                .or_insert(0) += 1;
        }
    }
    let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= count) {
            continue;
        }
        for edge in 0..3 {
            let a = reps[tri[edge] as usize];
            let b = reps[tri[(edge + 1) % 3] as usize];
            let key = if a < b { (a, b) } else { (b, a) };
            if counts.get(&key).copied().unwrap_or(0) == 1 {
                next.entry(a).or_default().push(b);
            }
        }
    }
    if next.is_empty() {
        return geo.clone();
    }
    let mut out = geo.clone();
    let mut used: HashSet<(u32, u32)> = HashSet::new();
    let mut starts: Vec<u32> = next.keys().copied().collect();
    starts.sort_unstable();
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
            let mut center = Vec3::ZERO;
            let mut color = Vec3::ZERO;
            let mut pscale = 0.0;
            for point in &loop_points {
                let index = *point as usize;
                center += geo.positions[index];
                color += geo.colors[index];
                pscale += geo.pscale[index];
            }
            let divisor = loop_points.len() as f32;
            center /= divisor;
            color /= divisor;
            pscale /= divisor;
            let sources: Vec<usize> = loop_points.iter().map(|index| *index as usize).collect();
            let hub = add_derived(geo, &mut out, center, Vec3::Y, color, pscale, &sources);
            for pair in 0..loop_points.len() {
                let a = loop_points[pair];
                let b = loop_points[(pair + 1) % loop_points.len()];
                out.add_tri(hub, b, a);
            }
        }
    }
    out.compute_normals();
    out
}

/// Convert every unique polygon edge into a thin tube, the PolyWire SOP.
/// Only the wire is output; the original faces are dropped.
pub fn poly_wire(geo: &Geometry, radius: f32, sides: u32) -> Geometry {
    // Weld by position first: flat-shaded faces keep one point per face, but
    // a shared cube edge must become one wire, not one wire per face copy.
    let reps = crate::sop_extra::weld(geo, 1e-5);
    let mut seen = HashSet::new();
    let mut edges = Vec::new();
    for (a, b) in geo.logical_edges() {
        let Some(ra) = reps.get(a as usize).copied() else {
            continue;
        };
        let Some(rb) = reps.get(b as usize).copied() else {
            continue;
        };
        if ra == rb {
            continue;
        }
        let key = if ra < rb { (ra, rb) } else { (rb, ra) };
        if seen.insert(key) {
            edges.push(key);
        }
    }
    let sides = sides.clamp(3, 12) as u32;
    if edges.is_empty() || edges.len().saturating_mul(sides as usize * 2) > MAX_POINTS {
        return Geometry::new();
    }
    let mut out = Geometry::new();
    for (a, b) in edges {
        let (a, b) = (a as usize, b as usize);
        if a >= geo.point_count() || b >= geo.point_count() {
            continue;
        }
        out.append(&geometry::segment_mesh(
            geo.positions[a],
            geo.positions[b],
            radius.max(0.0005),
            sides,
        ));
    }
    out
}

/// Delete the polygons named by a face list, the Hole SOP. The spec takes the
/// same ranges as a group: `0-10 14`.
pub fn hole(geo: &Geometry, spec: &str) -> Geometry {
    if spec.trim().is_empty() || geo.tri_count() == 0 {
        return geo.clone();
    }
    let removed: HashSet<u32> = geo
        .prim_group(spec)
        .into_iter()
        .collect::<HashSet<u32>>()
        .into_iter()
        .collect();
    let mut kept = Vec::with_capacity(geo.tri_count());
    for (face, tri) in geo.indices.chunks_exact(3).enumerate() {
        if removed.contains(&(face as u32)) {
            continue;
        }
        kept.push([tri[0], tri[1], tri[2]]);
    }
    if kept.len() == geo.tri_count() {
        return geo.clone();
    }
    compact_triangles(geo, &kept)
}

/// Displace points with a sine wave along one axis, the Wave SOP. The wave
/// runs along X, or along Z when X is the displacement axis.
pub fn wave(geo: &Geometry, axis: usize, amplitude: f32, frequency: f32, phase: f32) -> Geometry {
    let mut out = geo.clone();
    if out.is_empty() || amplitude.abs() < 1e-8 {
        return out;
    }
    let along = if axis == 0 { 2 } else { 0 };
    for position in &mut out.positions {
        let coordinate = match along {
            1 => position.y,
            2 => position.z,
            _ => position.x,
        };
        let offset = (coordinate * frequency + phase.to_radians()).sin() * amplitude;
        match axis {
            0 => position.x += offset,
            1 => position.y += offset,
            _ => position.z += offset,
        }
    }
    if out.tri_count() > 0 {
        out.compute_normals();
    }
    out
}

/// Pull points toward a centre with a distance falloff, the Magnet SOP.
pub fn magnet(
    geo: &Geometry,
    center: Vec3,
    radius: f32,
    translate: Vec3,
    falloff: f32,
) -> Geometry {
    let mut out = geo.clone();
    let radius = radius.max(0.0001);
    let falloff = falloff.clamp(0.1, 8.0);
    if out.is_empty() || translate == Vec3::ZERO {
        return out;
    }
    for position in &mut out.positions {
        let distance = position.distance(center);
        if distance >= radius {
            continue;
        }
        let weight = (1.0 - distance / radius).powf(falloff);
        *position += translate * weight;
    }
    if out.tri_count() > 0 {
        out.compute_normals();
    }
    out
}

/// Collapse edges shorter than `distance` into their lower-numbered point,
/// then drop the triangles that collapse. This is the Edge Collapse SOP.
pub fn edge_collapse(geo: &Geometry, distance: f32) -> Geometry {
    let count = geo.point_count();
    let distance = distance.max(0.0);
    if count == 0 || distance <= 0.0 {
        return geo.clone();
    }
    let mut set = DisjointSet::new(count);
    for tri in geo.indices.chunks_exact(3) {
        for edge in 0..3 {
            let a = tri[edge];
            let b = tri[(edge + 1) % 3];
            if a as usize >= count || b as usize >= count || a == b {
                continue;
            }
            if geo.positions[a as usize].distance(geo.positions[b as usize]) <= distance {
                set.union(a, b);
            }
        }
    }
    let mut roots: Vec<u32> = Vec::with_capacity(count);
    let mut remap_root: HashMap<u32, u32> = HashMap::new();
    let mut sources: Vec<usize> = Vec::new();
    for point in 0..count as u32 {
        let root = set.find(point);
        roots.push(root);
        if !remap_root.contains_key(&root) {
            remap_root.insert(root, sources.len() as u32);
            sources.push(root as usize);
        }
    }
    let mut remap = vec![u32::MAX; count];
    for (point, root) in roots.iter().enumerate() {
        remap[point] = remap_root[root];
    }
    let mut out = Geometry::with_capacity(sources.len(), geo.tri_count());
    for source in &sources {
        out.add_point(
            geo.positions[*source],
            geo.normals.get(*source).copied().unwrap_or(Vec3::Y),
            geo.colors.get(*source).copied().unwrap_or(Vec3::ONE),
            geo.pscale.get(*source).copied().unwrap_or(1.0),
        );
    }
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= count) {
            continue;
        }
        let mapped = [
            remap[tri[0] as usize],
            remap[tri[1] as usize],
            remap[tri[2] as usize],
        ];
        if mapped[0] != mapped[1] && mapped[1] != mapped[2] && mapped[2] != mapped[0] {
            out.add_tri(mapped[0], mapped[1], mapped[2]);
        }
    }
    out.attributes = copied_attributes(geo, &sources);
    out.groups = remapped_groups(geo, &remap);
    out.compute_normals();
    out
}

// ---- attributes, groups and UVs ----------------------------------------------

/// Offset, scale and rotate a UV vector attribute around a pivot, the UV
/// Transform SOP. A missing attribute leaves the input unchanged.
pub fn uv_transform(
    geo: &Geometry,
    name: &str,
    offset: Vec2,
    scale: Vec2,
    rotate: f32,
    pivot: Vec2,
) -> Geometry {
    let mut out = geo.clone();
    let name = name.trim();
    let Some(column) = out.attributes.vectors.get(name).cloned() else {
        return out;
    };
    let radians = rotate.to_radians();
    let (sin, cos) = radians.sin_cos();
    let transformed: Vec<Vec3> = column
        .iter()
        .map(|uv| {
            let x = (uv.x - pivot.x) * scale.x;
            let y = (uv.y - pivot.y) * scale.y;
            Vec3::new(
                pivot.x + x * cos - y * sin + offset.x,
                pivot.y + x * sin + y * cos + offset.y,
                0.0,
            )
        })
        .collect();
    out.attributes.vectors.insert(name.to_string(), transformed);
    out
}

/// Planar UV projection with scale and rotation, the UV Flatten SOP. The
/// projection is normalised to the geometry bounds, then transformed around
/// the UV centre.
pub fn uv_flatten(geo: &Geometry, name: &str, axis: usize, scale: Vec2, rotate: f32) -> Geometry {
    let mut out = geo.clone();
    if geo.is_empty() || name.trim().is_empty() {
        return out;
    }
    let bounds = geo.bounds();
    let size = bounds.size().max(Vec3::splat(0.0001));
    let radians = rotate.to_radians();
    let (sin, cos) = radians.sin_cos();
    let pivot = Vec2::splat(0.5);
    let column: Vec<Vec3> = geo
        .positions
        .iter()
        .map(|position| {
            let local = *position - bounds.min;
            let (u, v) = match axis {
                1 => (local.z / size.z, local.y / size.y),
                2 => (local.x / size.x, local.y / size.y),
                _ => (local.x / size.x, local.z / size.z),
            };
            let x = (u - pivot.x) * scale.x;
            let y = (v - pivot.y) * scale.y;
            Vec3::new(
                pivot.x + x * cos - y * sin,
                pivot.y + x * sin + y * cos,
                0.0,
            )
        })
        .collect();
    out.attributes
        .vectors
        .insert(name.trim().to_string(), column);
    out
}

/// Create a constant float or vector attribute, the Attribute Create SOP.
pub fn attribute_create(
    geo: &Geometry,
    name: &str,
    vector: bool,
    value: f32,
    vector_value: Vec3,
    class: usize,
) -> Geometry {
    let mut out = geo.clone();
    let name = name.trim();
    if name.is_empty() || out.is_empty() {
        return out;
    }
    let count = match class {
        1 => out.prim_storage_count(),
        2 => out.detail_count(),
        3 => out.indices.len(),
        _ => out.point_count(),
    };
    let target = match class {
        1 => &mut out.prim_attributes,
        2 => &mut out.detail_attributes,
        3 => &mut out.vertex_attributes,
        _ => &mut out.attributes,
    };
    if class == 3 && count == 0 {
        return out;
    }
    if vector {
        target.floats.remove(name);
        target
            .vectors
            .insert(name.to_string(), vec![vector_value; count]);
    } else {
        target.vectors.remove(name);
        target.floats.insert(name.to_string(), vec![value; count]);
    }
    out
}

/// Write a random float in `minimum..maximum` on every point, the Attribute
/// Randomize SOP. The seed makes the result stable from frame to frame.
pub fn attribute_randomize(
    geo: &Geometry,
    name: &str,
    minimum: f32,
    maximum: f32,
    seed: i32,
) -> Geometry {
    let mut out = geo.clone();
    let name = name.trim();
    if name.is_empty() || out.is_empty() {
        return out;
    }
    let (low, high) = if minimum <= maximum {
        (minimum, maximum)
    } else {
        (maximum, minimum)
    };
    let points = out.point_count();
    let mut column = Vec::with_capacity(points);
    for point in 0..points {
        let hash = ((point as f32 * 12.9898 + seed as f32 * 78.233).sin() * 43_758.547)
            .fract()
            .abs();
        column.push(low + (high - low) * hash);
    }
    out.attributes.floats.insert(name.to_string(), column);
    out
}

/// Assign a connected-component number to every point, the Connectivity SOP.
/// The class is stored as a float attribute so the spreadsheet can show it.
pub fn connectivity(geo: &Geometry, name: &str) -> Geometry {
    let mut out = geo.clone();
    let count = geo.point_count();
    let name = name.trim();
    if count == 0 || name.is_empty() {
        return out;
    }
    let reps = position_welds(geo, 1e-5);
    let mut set = DisjointSet::new(count);
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= count) {
            continue;
        }
        let (a, b, c) = (
            reps[tri[0] as usize],
            reps[tri[1] as usize],
            reps[tri[2] as usize],
        );
        set.union(a, b);
        set.union(b, c);
    }
    let mut classes: HashMap<u32, f32> = HashMap::new();
    let mut column = Vec::with_capacity(count);
    for point in 0..count as u32 {
        let root = set.find(reps[point as usize]);
        let next = classes.len() as f32;
        let class = *classes.entry(root).or_insert(next);
        column.push(class);
    }
    out.attributes.floats.insert(name.to_string(), column);
    out
}

/// Group the points inside a bounding box, the Group SOP in its bounding
/// volume mode. `invert` keeps the points outside instead.
pub fn group_by_bounds(
    geo: &Geometry,
    name: &str,
    minimum: Vec3,
    maximum: Vec3,
    invert: bool,
) -> Geometry {
    let mut out = geo.clone();
    let name = name.trim();
    if name.is_empty() {
        return out;
    }
    let low = minimum.min(maximum);
    let high = minimum.max(maximum);
    let members: Vec<u32> = geo
        .positions
        .iter()
        .enumerate()
        .filter(|(_, position)| {
            let inside = position.cmpge(low).all() && position.cmple(high).all();
            inside != invert
        })
        .map(|(index, _)| index as u32)
        .collect();
    out.groups.points.insert(name.to_string(), members);
    out
}

/// Transfer a point group from the second input to the first by nearest
/// point, the Group Transfer SOP. Points further than `distance` stay out of
/// the group; a zero distance uses the nearest point whatever its distance.
pub fn group_transfer(target: &Geometry, source: &Geometry, name: &str, distance: f32) -> Geometry {
    let mut out = target.clone();
    let name = name.trim();
    let Some(members) = source.groups.points.get(name) else {
        return out;
    };
    let points = target.point_count();
    let sources = source.point_count();
    if points == 0 || sources == 0 || points.saturating_mul(sources) > 4_000_000 {
        return out;
    }
    let limit = distance.max(0.0);
    let limit_squared = limit * limit;
    let mut result = Vec::new();
    for point in 0..points {
        let position = target.positions[point];
        let mut nearest = None;
        let mut best = f32::INFINITY;
        for candidate in members {
            let candidate = *candidate as usize;
            if candidate >= sources {
                continue;
            }
            let squared = (position - source.positions[candidate]).length_squared();
            if squared < best {
                best = squared;
                nearest = Some(candidate);
            }
        }
        if nearest.is_some() && (limit <= f32::EPSILON || best <= limit_squared) {
            result.push(point as u32);
        }
    }
    out.groups.points.insert(name.to_string(), result);
    out
}

/// The direction of a point-only path at one point. Interior points use the
/// chord between their neighbours; open ends point outwards; a closed path
/// treats the first and last point as one seam.
fn path_tangent(geo: &Geometry, point: usize, count: usize) -> Vec3 {
    let position = geo.positions[point];
    let closed =
        count > 2 && (geo.positions[0] - geo.positions[count - 1]).length_squared() < 1e-10;
    let delta = if count < 2 {
        Vec3::X
    } else if closed {
        geo.positions[(point + 1) % count] - geo.positions[(point + count - 1) % count]
    } else if point == 0 {
        geo.positions[1] - position
    } else if point + 1 == count {
        position - geo.positions[point - 1]
    } else {
        geo.positions[point + 1] - geo.positions[point - 1]
    };
    delta.normalize_or(Vec3::X)
}

/// Build tangent frames from the point neighbours, the PolyFrame SOP. The
/// normal, tangent and bitangent are written as vector attributes.
pub fn poly_frame(
    geo: &Geometry,
    normal_name: &str,
    tangent_name: &str,
    bitangent_name: &str,
) -> Geometry {
    crate::sop_polyedit::poly_frame(geo, normal_name, tangent_name, bitangent_name, 0, 0, true)
}

/// PolyFrame legacy implementation kept for direct callers of the old path.
pub fn poly_frame_raw(
    geo: &Geometry,
    normal_name: &str,
    tangent_name: &str,
    bitangent_name: &str,
) -> Geometry {
    let mut out = geo.clone();
    let count = geo.point_count();
    if count == 0 {
        return out;
    }
    let mut neighbours: Vec<Vec<u32>> = vec![Vec::new(); count];
    for tri in geo.indices.chunks_exact(3) {
        for edge in 0..3 {
            let a = tri[edge] as usize;
            let b = tri[(edge + 1) % 3] as usize;
            if a < count && b < count {
                neighbours[a].push(b as u32);
                neighbours[b].push(a as u32);
            }
        }
    }
    let point_path = geo.tri_count() == 0;
    let mut normals = Vec::with_capacity(count);
    let mut tangents = Vec::with_capacity(count);
    let mut bitangents = Vec::with_capacity(count);
    for point in 0..count {
        let normal = geo.normals.get(point).copied().unwrap_or(Vec3::Y);
        // A point path uses a central difference so every tangent follows the
        // path in one direction. A mesh uses its longest edge: a sum of edge
        // directions cancels at a face centre and on a straight curve.
        let tangent = if point_path {
            path_tangent(geo, point, count)
        } else {
            let mut longest = 0.0;
            let mut best = Vec3::X;
            for neighbour in &neighbours[point] {
                let delta = geo.positions[*neighbour as usize] - geo.positions[point];
                let length = delta.length_squared();
                if length > longest {
                    longest = length;
                    best = delta;
                }
            }
            best.normalize_or(Vec3::X)
        };
        let bitangent = normal.cross(tangent).normalize_or(Vec3::Z);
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

/// Closest point on a triangle, returning squared distance and barycentric
/// weights for the three corners.
fn closest_on_triangle(point: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (f32, [f32; 3]) {
    let ab = b - a;
    let ac = c - a;
    let ap = point - a;
    let d00 = ab.dot(ab);
    let d01 = ab.dot(ac);
    let d11 = ac.dot(ac);
    let d20 = ap.dot(ab);
    let d21 = ap.dot(ac);
    let denominator = d00 * d11 - d01 * d01;
    let (mut v, mut w) = if denominator.abs() <= 1e-12 {
        (0.0, 0.0)
    } else {
        (
            (d11 * d20 - d01 * d21) / denominator,
            (d00 * d21 - d01 * d20) / denominator,
        )
    };
    v = v.clamp(0.0, 1.0);
    w = w.clamp(0.0, 1.0);
    if v + w > 1.0 {
        let sum = v + w;
        v /= sum;
        w /= sum;
    }
    let u = 1.0 - v - w;
    let closest = a * u + b * v + c * w;
    (closest.distance_squared(point), [u, v, w])
}

/// Interpolate a float attribute from the nearest triangle of the second
/// input, the Attribute Interpolate SOP. This is smoother than a nearest-point
/// transfer because the value is read at the projected point inside the face.
pub fn attribute_interpolate(
    target: &Geometry,
    source: &Geometry,
    name: &str,
    distance: f32,
) -> Geometry {
    let mut out = target.clone();
    let name = name.trim();
    if name.is_empty()
        || target.point_count() == 0
        || source.tri_count() == 0
        || source.attributes.floats.get(name).is_none()
    {
        return out;
    }
    if target.point_count().saturating_mul(source.tri_count()) > 2_000_000 {
        return out;
    }
    let limit = distance.max(0.0);
    let limit_squared = limit * limit;
    let mut column = Vec::with_capacity(target.point_count());
    for point in 0..target.point_count() {
        let position = target.positions[point];
        let mut best = f32::INFINITY;
        let mut value = target.attributes.float(name, point).unwrap_or(0.0);
        for tri in source.indices.chunks_exact(3) {
            let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if a >= source.point_count() || b >= source.point_count() || c >= source.point_count() {
                continue;
            }
            let (squared, weights) = closest_on_triangle(
                position,
                source.positions[a],
                source.positions[b],
                source.positions[c],
            );
            if squared >= best {
                continue;
            }
            if limit > f32::EPSILON && squared > limit_squared {
                continue;
            }
            best = squared;
            let (fa, fb, fc) = (
                source.attributes.float(name, a).unwrap_or(0.0),
                source.attributes.float(name, b).unwrap_or(0.0),
                source.attributes.float(name, c).unwrap_or(0.0),
            );
            value = fa * weights[0] + fb * weights[1] + fc * weights[2];
        }
        column.push(value);
    }
    out.attributes.floats.insert(name.to_string(), column);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{box_mesh, grid_mesh, sphere_mesh};

    #[test]
    fn curve_and_revolve_build_a_closed_ring() {
        let path = curve("1, 0, 0; 0.5, 1, 0", false);
        assert_eq!(path.point_count(), 2);
        assert_eq!(path.tri_count(), 0);

        let ring = revolve(&path, 8, 360.0);
        assert_eq!(ring.point_count(), 16);
        assert_eq!(ring.tri_count(), 16);
        assert!(ring.bounds().size().x > 1.9);
        assert!((ring.bounds().max.y - 1.0).abs() < 1e-5);

        let half = revolve(&path, 8, 180.0);
        assert_eq!(half.point_count(), 18);
        assert!(half.tri_count() > 0);
    }

    #[test]
    fn loft_skin_join_and_ends_connect_paths() {
        let a = curve("0, 0, 0; 0, 0, 2", false);
        let b = curve("1, 0, 0; 1, 0, 2", false);
        let c = curve("2, 0, 0; 2, 0, 2", false);

        let surface = loft(Some(&a), Some(&b), 8);
        assert_eq!(surface.point_count(), 16);
        assert_eq!(surface.tri_count(), 14);
        assert_eq!(loft(Some(&a), None, 8).point_count(), a.point_count());
        assert_eq!(skin(&[Some(&a)], 1, 8).point_count(), a.point_count());

        let band = skin(&[Some(&a), Some(&b), Some(&c)], 3, 8);
        assert_eq!(band.point_count(), 32);
        assert_eq!(band.tri_count(), 28);

        let joined = join(&a, &b);
        assert_eq!(joined.point_count(), 4);
        assert_eq!(joined.positions[2], Vec3::new(1.0, 0.0, 0.0));

        let closed = ends(&joined, true);
        assert_eq!(closed.point_count(), 5);
        assert_eq!(closed.positions[4], joined.positions[0]);
        let opened = ends(&closed, false);
        assert_eq!(opened.point_count(), 4);
    }

    #[test]
    fn bounds_bound_and_align_follow_the_input() {
        let cube = box_mesh(Vec3::splat(2.0), 2);
        let bounds = bbox(&cube, 0.5);
        assert!((bounds.bounds().size().x - 3.0).abs() < 1e-5);

        let sphere = bound(&cube, 1, 0.25);
        assert!(sphere.tri_count() > 0);
        assert!(sphere.bounds().size().x > 0.0);

        let moved = cube.transformed(Mat4::from_translation(Vec3::X * 5.0), Vec3::ONE);
        let aligned = align(&moved, 0, 0);
        assert!(aligned.bounds().min.x.abs() < 1e-5);
        let centred = align(&moved, 0, 1);
        assert!(centred.bounds().center().x.abs() < 1e-5);
    }

    #[test]
    fn facet_edge_cusp_and_refine_add_points() {
        let sphere = sphere_mesh(1.0, 8);
        let mut grouped = sphere.clone();
        grouped
            .groups
            .points
            .insert("band".to_string(), vec![0, 1, 2]);
        let flat = facet(&grouped);
        assert_eq!(flat.point_count(), sphere.tri_count() * 3);
        assert_eq!(flat.tri_count(), sphere.tri_count());
        assert!(flat.groups.points["band"].len() >= 3);
        assert!(
            flat.groups.points["band"]
                .iter()
                .all(|index| (*index as usize) < flat.point_count())
        );

        let cusped = edge_cusp(&sphere, 10.0);
        assert!(cusped.point_count() > sphere.point_count());
        assert_eq!(cusped.tri_count(), sphere.tri_count());

        let cube = box_mesh(Vec3::ONE, 1);
        let refined = refine(&cube, 1);
        assert_eq!(refined.tri_count(), cube.tri_count() * 4);
        assert!(refined.point_count() > cube.point_count());
    }

    #[test]
    fn debribe_hole_and_fill_change_only_the_faces() {
        let grid = grid_mesh(Vec2::splat(4.0), 4);
        let mut dirty = grid.clone();
        dirty.add_tri(0, 0, 1);
        let clean = debride(&dirty, 0.0001);
        assert_eq!(clean.tri_count(), grid.tri_count());

        let holed = hole(&grid, "0-1");
        assert_eq!(holed.tri_count(), grid.tri_count() - 2);
        assert_eq!(hole(&grid, "").tri_count(), grid.tri_count());

        let cube = box_mesh(Vec3::ONE, 2);
        let pierced = hole(&cube, "0-1");
        let filled = poly_fill(&pierced);
        assert!(!filled.is_empty());
        assert_eq!(filled.tri_count(), pierced.tri_count() + 4);
    }

    #[test]
    fn poly_wire_wraps_every_unique_edge() {
        let cube = box_mesh(Vec3::ONE, 1);
        let wire = poly_wire(&cube, 0.01, 4);
        assert!(wire.tri_count() > 0);
        let edges = cube.logical_edges().len();
        // Six flat faces store 24 corner pairs, but position welding turns
        // them into the 12 real cube edges; face diagonals are not edges.
        assert_eq!(edges, 24);
        assert_eq!(wire.point_count(), 12 * 8);
        assert_eq!(wire.logical_prim_count(), 12 * 6);
        assert!(wire.logical_polygons().iter().all(|face| face.len() == 4));
    }

    #[test]
    fn wave_magnet_and_edge_collapse_deform_the_points() {
        let grid = grid_mesh(Vec2::splat(4.0), 4);
        let waved = wave(&grid, 1, 1.0, 2.0, 0.0);
        assert!(
            waved
                .positions
                .iter()
                .any(|position| position.y.abs() > 0.1)
        );

        let pulled = magnet(&grid, Vec3::ZERO, 100.0, Vec3::Y, 1.0);
        assert!(pulled.positions.iter().any(|position| position.y > 0.5));

        let refined = refine(&box_mesh(Vec3::ONE, 1), 1);
        let collapsed = edge_collapse(&refined, 0.6);
        assert!(collapsed.tri_count() < refined.tri_count());
        assert!(collapsed.point_count() < refined.point_count());
    }

    #[test]
    fn uv_transform_and_flatten_write_the_named_attribute() {
        let grid = geometry::uv_project(&grid_mesh(Vec2::splat(4.0), 4), 1);
        let original = grid.attributes.vector("uv", 0).unwrap();
        let moved = uv_transform(
            &grid,
            "uv",
            Vec2::new(0.1, 0.0),
            Vec2::splat(2.0),
            0.0,
            Vec2::splat(0.5),
        );
        let changed = moved.attributes.vector("uv", 0).unwrap();
        assert!((changed.x - (0.5 + (original.x - 0.5) * 2.0 + 0.1)).abs() < 1e-5);

        let flat = uv_flatten(&grid, "flat", 1, Vec2::ONE, 0.0);
        let column = flat.attributes.vectors.get("flat").expect("uv column");
        assert_eq!(column.len(), grid.point_count());
        assert!(column.iter().all(|uv| uv.z == 0.0));
    }

    #[test]
    fn attribute_create_randomize_and_connectivity_fill_columns() {
        let cube = box_mesh(Vec3::ONE, 2);
        let created = attribute_create(&cube, "height", false, 2.5, Vec3::ONE, 0);
        assert!(
            created
                .attributes
                .floats
                .get("height")
                .is_some_and(|column| column.iter().all(|value| *value == 2.5))
        );
        let vector = attribute_create(&cube, "rest", true, 0.0, Vec3::X, 0);
        assert_eq!(
            vector.attributes.vectors.get("rest").map(Vec::len),
            Some(cube.point_count())
        );

        let random = attribute_randomize(&cube, "rnd", 1.0, 2.0, 3);
        assert!(
            random
                .attributes
                .floats
                .get("rnd")
                .is_some_and(|column| column.iter().all(|value| (1.0..=2.0).contains(value)))
        );

        let two = Geometry::merged(&[
            &cube,
            &cube.transformed(Mat4::from_translation(Vec3::X * 3.0), Vec3::ONE),
        ]);
        let classes = connectivity(&two, "class");
        let column = classes
            .attributes
            .floats
            .get("class")
            .expect("class column");
        let unique: HashSet<u32> = column.iter().map(|value| *value as u32).collect();
        assert_eq!(unique.len(), 2);
    }

    #[test]
    fn group_bounds_and_transfer_keep_the_named_members() {
        let grid = grid_mesh(Vec2::splat(4.0), 4);
        let grouped = group_by_bounds(&grid, "middle", Vec3::splat(-0.1), Vec3::splat(0.1), false);
        let members = grouped.groups.points.get("middle").expect("group");
        assert!(!members.is_empty());
        assert!(members.iter().all(|index| {
            let position = grid.positions[*index as usize];
            position.abs().max_element() <= 0.1
        }));

        let source = grid.clone();
        let mut all = source.clone();
        all.groups.points.insert(
            "all".to_string(),
            (0..source.point_count() as u32).collect(),
        );
        let near = group_transfer(&grid, &all, "all", 0.0);
        assert_eq!(near.groups.points["all"].len(), grid.point_count());

        let far = grid.transformed(Mat4::from_translation(Vec3::X * 100.0), Vec3::ONE);
        let none = group_transfer(&far, &all, "all", 1.0);
        assert!(none.groups.points["all"].is_empty());
    }

    #[test]
    fn poly_frame_and_attribute_interpolate_read_the_surface() {
        let cube = box_mesh(Vec3::ONE, 2);
        let framed = poly_frame(&cube, "N", "tangentu", "tangentv");
        for name in ["N", "tangentu", "tangentv"] {
            assert_eq!(
                framed.attributes.vectors.get(name).map(Vec::len),
                Some(cube.point_count())
            );
        }
        let tangent = framed.attributes.vector("tangentu", 0).unwrap();
        assert!((tangent.length() - 1.0).abs() < 1e-4);

        // A straight point path keeps one direction at every point.
        let mut line = Geometry::new();
        line.positions = vec![Vec3::ZERO, Vec3::X, Vec3::X * 2.0];
        line.normals = vec![Vec3::Y; 3];
        let framed = poly_frame(&line, "N", "tangentu", "tangentv");
        let a = framed.attributes.vector("tangentu", 0).unwrap();
        let b = framed.attributes.vector("tangentu", 1).unwrap();
        let c = framed.attributes.vector("tangentu", 2).unwrap();
        assert!(a.dot(b) > 0.9);
        assert!(b.dot(c) > 0.9);
        assert!(a.x > 0.9 && c.x > 0.9);

        let source = attribute_create(
            &grid_mesh(Vec2::splat(4.0), 4),
            "height",
            false,
            2.0,
            Vec3::ONE,
            0,
        );
        let target = grid_mesh(Vec2::splat(4.0), 4)
            .transformed(Mat4::from_translation(Vec3::Y * 0.2), Vec3::ONE);
        let interpolated = attribute_interpolate(&target, &source, "height", 1.0);
        let column = interpolated
            .attributes
            .floats
            .get("height")
            .expect("height column");
        assert!(column.iter().all(|value| (*value - 2.0).abs() < 1e-4));
    }
}
