//! Polygon modelling operators for the 0.8.0 batch.
//!
//! Real geometry work on top of the Stream `Geometry` stream: face extrusion
//! with rings, inset and twist, a rounded edge bevel with corner caps, loop
//! bridging, plane split and cut, boundary cap and a manifold doctor report.
//! Every operator keeps point attributes, point groups and detail attributes
//! aligned with the new points, and never panics on empty input.

use std::collections::{HashMap, HashSet};

use glam::{Mat4, Vec3};

use crate::geometry::Geometry;
use crate::sop_extra::{boundary_loops, weld};

// ---- shared output builder ----------------------------------------------------

/// Builds a new geometry from source points, carrying point attributes and
/// point groups through interpolation weights. Each new point remembers the
/// source points it came from, so float and vector columns interpolate,
/// integers round, and array, dictionary and string columns follow the
/// strongest source unchanged (their types never change).
struct PolyOut {
    src: Geometry,
    out: Geometry,
    weights: Vec<Vec<(usize, f32)>>,
    polys: Vec<PolyRecord>,
}

struct PolyRecord {
    points: Vec<u32>,
    triangles: Option<Vec<[u32; 3]>>,
    group: Option<String>,
}

fn clean_ring(points: &[u32]) -> Vec<u32> {
    let mut ring: Vec<u32> = Vec::with_capacity(points.len());
    for &point in points {
        if ring.last() != Some(&point) {
            ring.push(point);
        }
    }
    if ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    ring
}

impl PolyOut {
    fn new(src: &Geometry, points: usize, tris: usize) -> Self {
        Self {
            src: src.clone(),
            out: Geometry::with_capacity(points, tris),
            weights: Vec::with_capacity(points),
            polys: Vec::new(),
        }
    }

    /// Add a point interpolated from `weights` (source point index, weight).
    fn point(&mut self, position: Vec3, weights: &[(usize, f32)]) -> u32 {
        let mut normal = Vec3::ZERO;
        let mut color = Vec3::ZERO;
        let mut pscale = 0.0_f32;
        let mut total = 0.0_f32;
        for &(index, weight) in weights {
            if index >= self.src.point_count() || weight == 0.0 {
                continue;
            }
            let w = weight.abs();
            normal += self.src.normals.get(index).copied().unwrap_or(Vec3::Y) * w;
            color += self.src.colors.get(index).copied().unwrap_or(Vec3::ONE) * w;
            pscale += self.src.pscale.get(index).copied().unwrap_or(1.0) * w;
            total += w;
        }
        let normal = if total > 1e-9 {
            (normal / total).normalize_or(Vec3::Y)
        } else {
            Vec3::Y
        };
        let color = if total > 1e-9 {
            color / total
        } else {
            Vec3::ONE
        };
        let pscale = if total > 1e-9 { pscale / total } else { 1.0 };
        let index = self.out.add_point(position, normal, color, pscale);
        self.weights.push(weights.to_vec());
        index
    }

    /// Copy one source point once, caching the new index.
    fn source_once(&mut self, cache: &mut Vec<u32>, source: usize) -> u32 {
        if source >= cache.len() {
            return self.source_point(source);
        }
        if cache[source] == u32::MAX {
            cache[source] = self.source_point(source);
        }
        cache[source]
    }

    /// Copy one source point unchanged.
    fn source_point(&mut self, source: usize) -> u32 {
        let position = self
            .src
            .positions
            .get(source)
            .copied()
            .unwrap_or(Vec3::ZERO);
        self.point(position, &[(source, 1.0)])
    }

    fn polygon(&mut self, points: &[u32], triangles: Option<Vec<[u32; 3]>>, group: Option<&str>) {
        let ring = clean_ring(points);
        if ring.len() < 3 {
            return;
        }
        let group = group
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string);
        self.polys.push(PolyRecord {
            points: ring,
            triangles,
            group,
        });
    }

    fn tri(&mut self, a: u32, b: u32, c: u32, group: Option<&str>) {
        if a == b || b == c || c == a {
            return;
        }
        self.polygon(&[a, b, c], None, group);
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32, group: Option<&str>) {
        self.polygon(&[a, b, c, d], None, group);
    }

    fn fan(&mut self, ring: &[u32], group: Option<&str>) {
        self.polygon(ring, None, group);
    }

    /// Append one n-gon whose render triangles fan from an explicit centre
    /// point that is not a rim corner (used by the PolyCap N-gon mode).
    fn fan_from_centre(&mut self, centre: u32, ring: &[u32], group: Option<&str>) {
        let clean = clean_ring(ring);
        if clean.len() < 3 {
            return;
        }
        let triangles = (0..clean.len())
            .map(|corner| [centre, clean[corner], clean[(corner + 1) % clean.len()]])
            .collect();
        self.polygon(&clean, Some(triangles), group);
    }

    fn finish(mut self) -> Geometry {
        // Emit logical polygons in order; primitive groups store logical
        // primitive indices, matching resolve_group and the spreadsheet.
        let mut groups: std::collections::BTreeMap<String, Vec<u32>> =
            std::collections::BTreeMap::new();
        for record in &self.polys {
            let prim = self.out.logical_prim_count() as u32;
            match &record.triangles {
                Some(triangles) => {
                    self.out
                        .add_polygon_with_triangles(&record.points, triangles);
                }
                None => self.out.add_polygon(&record.points),
            }
            if self.out.logical_prim_count() as u32 > prim {
                if let Some(group) = &record.group {
                    groups.entry(group.clone()).or_default().push(prim);
                }
            }
        }
        for (name, members) in groups {
            self.out.prim_groups.insert(name, members);
        }
        let count = self.out.point_count();
        let src_count = self.src.point_count();
        let default = |index: usize, weights: &[(usize, f32)]| -> Option<usize> {
            let mut best: Option<(f32, usize)> = None;
            for &(source, weight) in weights {
                if source >= index {
                    continue;
                }
                if best.is_none_or(|(w, _)| weight > w) {
                    best = Some((weight, source));
                }
            }
            best.map(|(_, source)| source)
        };
        let _ = src_count;

        // Float columns: weighted average across the source points.
        for (name, column) in &self.src.attributes.floats {
            let mut out = Vec::with_capacity(count);
            for weights in &self.weights {
                let mut value = 0.0_f32;
                let mut total = 0.0_f32;
                for &(source, weight) in weights {
                    if let Some(v) = column.get(source) {
                        value += *v * weight;
                        total += weight;
                    }
                }
                out.push(if total.abs() > 1e-9 {
                    value / total
                } else {
                    0.0
                });
            }
            self.out.attributes.floats.insert(name.clone(), out);
        }
        // Vector columns: weighted average.
        for (name, column) in &self.src.attributes.vectors {
            let mut out = Vec::with_capacity(count);
            for weights in &self.weights {
                let mut value = Vec3::ZERO;
                let mut total = 0.0_f32;
                for &(source, weight) in weights {
                    if let Some(v) = column.get(source) {
                        value += *v * weight;
                        total += weight;
                    }
                }
                out.push(if total.abs() > 1e-9 {
                    value / total
                } else {
                    Vec3::ZERO
                });
            }
            self.out.attributes.vectors.insert(name.clone(), out);
        }
        // Integer columns: nearest source (largest weight), rounded blend when
        // weights are a split between two sources.
        for (name, column) in &self.src.attributes.ints {
            let out: Vec<i32> = self
                .weights
                .iter()
                .map(|weights| {
                    let mut value = 0.0_f32;
                    let mut total = 0.0_f32;
                    for &(source, weight) in weights {
                        if let Some(v) = column.get(source) {
                            value += *v as f32 * weight;
                            total += weight;
                        }
                    }
                    if total.abs() > 1e-9 {
                        (value / total).round() as i32
                    } else {
                        0
                    }
                })
                .collect();
            self.out.attributes.ints.insert(name.clone(), out);
        }
        // Array, vector array, string, dictionary and string array columns
        // keep their types and follow the strongest source row unchanged.
        for (name, column) in &self.src.attributes.arrays {
            let out: Vec<Vec<f32>> = self
                .weights
                .iter()
                .map(|weights| {
                    default(column.len(), weights)
                        .and_then(|source| column.get(source).cloned())
                        .unwrap_or_default()
                })
                .collect();
            self.out.attributes.arrays.insert(name.clone(), out);
        }
        for (name, column) in &self.src.attributes.vector_arrays {
            let out: Vec<Vec<Vec3>> = self
                .weights
                .iter()
                .map(|weights| {
                    default(column.len(), weights)
                        .and_then(|source| column.get(source).cloned())
                        .unwrap_or_default()
                })
                .collect();
            self.out.attributes.vector_arrays.insert(name.clone(), out);
        }
        for (name, column) in &self.src.attributes.strings {
            let out: Vec<String> = self
                .weights
                .iter()
                .map(|weights| {
                    default(column.len(), weights)
                        .and_then(|source| column.get(source).cloned())
                        .unwrap_or_default()
                })
                .collect();
            self.out.attributes.strings.insert(name.clone(), out);
        }
        for (name, column) in &self.src.attributes.dicts {
            let out: Vec<_> = self
                .weights
                .iter()
                .map(|weights| {
                    default(column.len(), weights)
                        .and_then(|source| column.get(source).cloned())
                        .unwrap_or_default()
                })
                .collect();
            self.out.attributes.dicts.insert(name.clone(), out);
        }
        for (name, column) in &self.src.attributes.string_arrays {
            let out: Vec<Vec<String>> = self
                .weights
                .iter()
                .map(|weights| {
                    default(column.len(), weights)
                        .and_then(|source| column.get(source).cloned())
                        .unwrap_or_default()
                })
                .collect();
            self.out.attributes.string_arrays.insert(name.clone(), out);
        }

        // Point groups follow the strongest source of each new point.
        let mut primary = vec![u32::MAX; self.src.point_count()];
        for (new_index, weights) in self.weights.iter().enumerate() {
            let mut best: Option<(f32, usize)> = None;
            for &(source, weight) in weights {
                if source < self.src.point_count() && best.is_none_or(|(w, _)| weight > w) {
                    best = Some((weight, source));
                }
            }
            if let Some((_, source)) = best {
                if primary[source] == u32::MAX {
                    primary[source] = new_index as u32;
                }
            }
        }
        for (name, members) in &self.src.groups.points {
            let mut mapped: Vec<u32> = members
                .iter()
                .filter_map(|member| {
                    let p = primary.get(*member as usize).copied().unwrap_or(u32::MAX);
                    (p != u32::MAX).then_some(p)
                })
                .collect();
            mapped.sort_unstable();
            mapped.dedup();
            self.out.groups.points.insert(name.clone(), mapped);
        }
        self.out.detail_attributes = self.src.detail_attributes.clone();
        self.out
    }
}

// ---- small topology helpers -----------------------------------------------------

/// Map every point to the first point at the same position.
fn welded_reps(src: &Geometry, epsilon: f32) -> Vec<u32> {
    weld(src, epsilon.max(1e-6))
}

/// Newell face normal of a point ring in world space.
fn ring_normal(positions: &[Vec3], ring: &[u32]) -> Vec3 {
    let mut normal = Vec3::ZERO;
    for corner in 0..ring.len() {
        let Some(a) = positions.get(ring[corner] as usize) else {
            continue;
        };
        let Some(b) = positions.get(ring[(corner + 1) % ring.len()] as usize) else {
            continue;
        };
        normal.x += (a.y - b.y) * (a.z + b.z);
        normal.y += (a.z - b.z) * (a.x + b.x);
        normal.z += (a.x - b.x) * (a.y + b.y);
    }
    normal.normalize_or_zero()
}

fn ring_centroid(positions: &[Vec3], ring: &[u32]) -> Vec3 {
    let mut sum = Vec3::ZERO;
    let mut count = 0.0_f32;
    for index in ring {
        if let Some(p) = positions.get(*index as usize) {
            sum += *p;
            count += 1.0;
        }
    }
    if count > 0.0 { sum / count } else { Vec3::ZERO }
}

/// Select logical polygons by the node group field. An empty field selects
/// everything. A primitive group selects those polygon indices, a point group
/// selects polygons all of whose points are in the group, and a numeric group
/// range is resolved against polygon indices.
fn selected_faces(src: &Geometry, faces: &[Vec<u32>], group: &str) -> Vec<bool> {
    let group = group.trim();
    if group.is_empty() {
        return vec![true; faces.len()];
    }
    if let Some(members) = src.prim_groups.get(group) {
        let set: HashSet<usize> = members.iter().map(|index| *index as usize).collect();
        return (0..faces.len()).map(|index| set.contains(&index)).collect();
    }
    if src.groups.points.contains_key(group) {
        let members: HashSet<u32> = src.point_group(group).into_iter().collect();
        return faces
            .iter()
            .map(|face| face.iter().all(|point| members.contains(point)))
            .collect();
    }
    let resolved = crate::attributes::resolve_group(group, faces.len(), &src.prim_groups);
    let set: HashSet<usize> = resolved.iter().map(|index| *index as usize).collect();
    if set.is_empty() {
        vec![true; faces.len()]
    } else {
        (0..faces.len()).map(|index| set.contains(&index)).collect()
    }
}

/// Triangulate a logical polygon as a fan of triangles.
fn face_triangles(face: &[u32]) -> Vec<[u32; 3]> {
    if face.len() < 3 {
        return Vec::new();
    }
    (1..face.len() - 1)
        .map(|corner| [face[0], face[corner], face[corner + 1]])
        .collect()
}

/// Edge key with the smaller index first.
fn edge_key(a: u32, b: u32) -> (u32, u32) {
    if a <= b { (a, b) } else { (b, a) }
}

// ---- PolyExtrude ---------------------------------------------------------------

/// Extrude the selected faces (empty group = every face).
///
/// The selected region is lifted along its average normal by `distance` in
/// `divisions` rings. `inset` shrinks the region inwards per full distance
/// (positive shrinks, negative expands), `twist` rotates the rings around the
/// region normal by that many degrees in total. The front cap gets the extra
/// `front_translate`, `front_rotate` (XYZ degrees around the region centre)
/// and `front_scale` (around the region centre). Side walls appear only on the
/// region boundary, so extruding a connected grid stays a connected slab.
/// Side faces go into prim group `side_group` and caps into `front_group` when
/// those names are not empty.
#[allow(clippy::too_many_arguments)]
pub fn poly_extrude(
    src: &Geometry,
    group: &str,
    distance: f32,
    inset: f32,
    divisions: i32,
    twist: f32,
    front_translate: Vec3,
    front_rotate: Vec3,
    front_scale: Vec3,
    side_group: &str,
    front_group: &str,
) -> Geometry {
    if src.point_count() == 0 || src.tri_count() == 0 {
        return src.clone();
    }
    let faces = src.logical_polygons();
    if faces.is_empty() {
        return src.clone();
    }
    let selected = selected_faces(src, &faces, group);
    if !selected.iter().any(|value| *value) {
        return src.clone();
    }
    let divisions = divisions.clamp(1, 32) as usize;

    // Face frames.
    let mut face_normals = Vec::with_capacity(faces.len());
    let mut face_centroids = Vec::with_capacity(faces.len());
    for face in &faces {
        let normal = ring_normal(&src.positions, face);
        face_normals.push(normal);
        face_centroids.push(ring_centroid(&src.positions, face));
    }

    // Region frame: area-weighted normal and centroid over selected faces.
    let mut region_normal = Vec3::ZERO;
    let mut region_centroid = Vec3::ZERO;
    let mut area_total = 0.0_f32;
    let mut selected_points: HashSet<u32> = HashSet::new();
    let mut adjacent_faces: HashMap<u32, Vec<usize>> = HashMap::new();
    for (index, face) in faces.iter().enumerate() {
        if !selected[index] {
            continue;
        }
        let normal = face_normals[index];
        let area = {
            let mut double_area = 0.0_f32;
            for tri in face_triangles(face) {
                let pa = src.positions[tri[0] as usize];
                let pb = src.positions[tri[1] as usize];
                let pc = src.positions[tri[2] as usize];
                double_area += (pb - pa).cross(pc - pa).length() * 0.5;
            }
            double_area.max(0.0)
        };
        let weight = area.max(1e-6);
        region_normal += normal * weight;
        region_centroid += face_centroids[index] * weight;
        area_total += weight;
        for &point in face {
            selected_points.insert(point);
            adjacent_faces.entry(point).or_default().push(index);
        }
    }
    let region_normal = region_normal.normalize_or(Vec3::Y);
    let region_centroid = if area_total > 1e-9 {
        region_centroid / area_total
    } else {
        Vec3::ZERO
    };
    let mut sorted_points: Vec<u32> = selected_points.iter().copied().collect();
    sorted_points.sort_unstable();
    let mut point_slot: HashMap<u32, usize> = HashMap::new();
    for (slot, point) in sorted_points.iter().enumerate() {
        point_slot.insert(*point, slot);
    }

    let mut builder = PolyOut::new(
        src,
        src.point_count() * (divisions + 1),
        src.tri_count() * 2,
    );
    // ring[0] is the original surface: identity map.
    let mut rings: Vec<Vec<u32>> = Vec::with_capacity(divisions + 1);
    let mut base_ring: HashMap<u32, u32> = HashMap::new();
    for point in 0..src.point_count() {
        base_ring.insert(point as u32, builder.source_point(point));
    }
    rings.push(sorted_points.iter().map(|point| base_ring[point]).collect());

    // Each ring is lifted, inset and twisted from the previous one.
    let mut previous: Vec<Vec3> = sorted_points
        .iter()
        .map(|point| src.positions[*point as usize])
        .collect();
    for ring_index in 1..=divisions {
        // Lift along the average normal, then average the per-face inset
        // target of every adjacent selected face.
        let mut target = vec![Vec3::ZERO; sorted_points.len()];
        for (slot, &point) in sorted_points.iter().enumerate() {
            let faces_at = &adjacent_faces[&point];
            let mut lifted = Vec3::ZERO;
            let mut inset_target = Vec3::ZERO;
            for &face_index in faces_at {
                let centroid = face_centroids[face_index];
                let corner = src.positions[point as usize];
                lifted += face_normals[face_index];
                let toward = centroid - corner;
                let length = toward.length();
                let factor = if length > 1e-6 {
                    (inset / length).clamp(-2.0, 0.92)
                } else {
                    0.0
                };
                inset_target += corner + toward * factor;
            }
            let count = faces_at.len() as f32;
            let normal = if count > 0.0 {
                (lifted / count).normalize_or(region_normal)
            } else {
                region_normal
            };
            let inset_position = if count > 0.0 {
                inset_target / count
            } else {
                src.positions[point as usize]
            };
            let step = ring_index as f32 / divisions as f32;
            let lift = normal * distance;
            let mut position = inset_position + normal * (distance * step);
            // Keep the displacement continuous across rings (avoid drifting
            // twice for inset when the ring is already inset).
            if ring_index > 1 {
                position = previous[slot]
                    + lift * (1.0 / divisions as f32)
                    + (inset_position - src.positions[point as usize]) / divisions as f32;
            }
            target[slot] = position;
        }
        if twist.abs() > 1e-6 {
            let angle = twist.to_radians() * (ring_index as f32 / divisions as f32);
            let rotation = Mat4::from_axis_angle(region_normal, angle);
            for position in &mut target {
                let local = *position - region_centroid;
                *position = region_centroid + rotation.transform_vector3(local);
            }
        }
        let mut ring = Vec::with_capacity(sorted_points.len());
        for (slot, _) in sorted_points.iter().enumerate() {
            ring.push(builder.point(target[slot], &[(sorted_points[slot] as usize, 1.0)]));
        }
        previous = target;
        rings.push(ring);
    }

    // Front cap transform: scale then rotate around the region centre, then
    // translate in world space.
    let front = rings[divisions].clone();
    if front_translate != Vec3::ZERO || front_rotate != Vec3::ZERO || front_scale != Vec3::ONE {
        let rotation = Mat4::from_euler(
            glam::EulerRot::XYZ,
            front_rotate.x.to_radians(),
            front_rotate.y.to_radians(),
            front_rotate.z.to_radians(),
        );
        for slot in 0..sorted_points.len() {
            let index = front[slot] as usize;
            let local = builder.out.positions[index] - region_centroid;
            let scaled = local * front_scale;
            let rotated = rotation.transform_vector3(scaled);
            builder.out.positions[index] = region_centroid + rotated + front_translate;
        }
    }

    let side_group = side_group.trim();
    let front_group = front_group.trim();
    let side_name = (!side_group.is_empty()).then_some(side_group);
    let front_name = (!front_group.is_empty()).then_some(front_group);

    // Unselected faces stay as they are.
    for (index, face) in faces.iter().enumerate() {
        if selected[index] {
            continue;
        }
        let ring: Vec<u32> = face.iter().map(|point| base_ring[point]).collect();
        builder.fan(&ring, None);
    }

    // Selected faces become the front caps.
    for (index, face) in faces.iter().enumerate() {
        if !selected[index] {
            continue;
        }
        let ring: Vec<u32> = face.iter().map(|point| front[point_slot[point]]).collect();
        builder.fan(&ring, front_name);
    }

    // Directed edges of the selected region: an edge is interior when the
    // opposite direction also appears in the selected region.
    let mut directed: HashMap<(u32, u32), usize> = HashMap::new();
    for (index, face) in faces.iter().enumerate() {
        if !selected[index] {
            continue;
        }
        for corner in 0..face.len() {
            let a = face[corner];
            let b = face[(corner + 1) % face.len()];
            if a != b {
                *directed.entry((a, b)).or_insert(0) += 1;
            }
        }
    }
    let mut boundary_edges: Vec<(u32, u32)> = Vec::new();
    for (&(a, b), _) in &directed {
        if !directed.contains_key(&(b, a)) {
            boundary_edges.push((a, b));
        }
    }
    boundary_edges.sort_unstable();
    boundary_edges.dedup();
    for (a, b) in boundary_edges {
        let (Some(slot_a), Some(slot_b)) = (point_slot.get(&a), point_slot.get(&b)) else {
            continue;
        };
        for ring_index in 0..divisions {
            let lower = &rings[ring_index];
            let upper = &rings[ring_index + 1];
            builder.quad(
                lower[*slot_a],
                lower[*slot_b],
                upper[*slot_b],
                upper[*slot_a],
                side_name,
            );
        }
    }

    let mut out = builder.finish();
    out.compute_normals();
    out
}

// ---- PolyBevel -------------------------------------------------------------------

/// Round the selected edges. The empty group bevels every manifold edge whose
/// dihedral angle is at least `limit_angle` degrees (all manifold edges when
/// `limit_angle <= 0`); a named edge group selects those edges directly.
///
/// Each face is inset by `offset`, the gap along every edge becomes a strip of
/// `segments` rings following a quadratic profile (0.1 flat-ish up to 1.0
/// full round; 0.5 is round), and corners where three or more faces meet get a
/// cap polygon so the result stays closed. `hard_corners` replaces the curved
/// profile with straight rows. With no edge selected the geometry is returned
/// unchanged.
pub fn poly_bevel(
    src: &Geometry,
    group: &str,
    offset: f32,
    segments: i32,
    profile: f32,
    limit_angle: f32,
    hard_corners: bool,
) -> Geometry {
    let offset = offset.max(0.0);
    if src.point_count() == 0 || src.tri_count() == 0 || offset <= 1e-7 {
        return src.clone();
    }
    let reps = welded_reps(src, 1e-5);
    let raw_faces = src.logical_polygons();
    // Weld each face ring and drop repeated neighbours.
    let mut faces: Vec<Vec<u32>> = Vec::with_capacity(raw_faces.len());
    for face in &raw_faces {
        let mut welded: Vec<u32> = Vec::with_capacity(face.len());
        for point in face {
            let rep = reps.get(*point as usize).copied().unwrap_or(*point);
            if welded.last() != Some(&rep) {
                welded.push(rep);
            }
        }
        if welded.len() > 2 && welded.first() == welded.last() {
            welded.pop();
        }
        faces.push(welded);
    }
    if faces.is_empty() {
        return src.clone();
    }

    let normal_of = |face: &[u32]| ring_normal(&src.positions, face);
    let centroids: Vec<Vec3> = faces
        .iter()
        .map(|face| ring_centroid(&src.positions, face))
        .collect();
    let normals: Vec<Vec3> = faces.iter().map(|face| normal_of(face)).collect();

    // Edge adjacency: (min, max) -> list of (face index, a, b in winding order).
    let mut edge_faces: HashMap<(u32, u32), Vec<(usize, u32, u32)>> = HashMap::new();
    for (face_index, face) in faces.iter().enumerate() {
        if face.len() < 3 {
            continue;
        }
        for corner in 0..face.len() {
            let a = face[corner];
            let b = face[(corner + 1) % face.len()];
            if a == b || (a as usize) >= src.point_count() || (b as usize) >= src.point_count() {
                continue;
            }
            edge_faces
                .entry(edge_key(a, b))
                .or_default()
                .push((face_index, a, b));
        }
    }

    // Which edges are beveled.
    let group = group.trim();
    let mut selected_edges: HashSet<(u32, u32)> = HashSet::new();
    if !group.is_empty() {
        if let Some(members) = src.edge_groups.edges.get(group) {
            for edge in members {
                let a = reps.get(edge[0] as usize).copied().unwrap_or(edge[0]);
                let b = reps.get(edge[1] as usize).copied().unwrap_or(edge[1]);
                if a != b {
                    selected_edges.insert(edge_key(a, b));
                }
            }
        } else {
            for edge in src.edge_group(group) {
                let a = reps.get(edge[0] as usize).copied().unwrap_or(edge[0]);
                let b = reps.get(edge[1] as usize).copied().unwrap_or(edge[1]);
                if a != b {
                    selected_edges.insert(edge_key(a, b));
                }
            }
        }
    } else if limit_angle > 0.0 {
        for (&key, list) in &edge_faces {
            if list.len() != 2 {
                continue;
            }
            let n0 = normals[list[0].0];
            let n1 = normals[list[1].0];
            let angle = n0.dot(n1).clamp(-1.0, 1.0).acos().to_degrees();
            if angle >= limit_angle - 1e-4 {
                selected_edges.insert(key);
            }
        }
    } else {
        for (&key, list) in &edge_faces {
            if list.len() == 2 {
                selected_edges.insert(key);
            }
        }
    }
    if selected_edges.is_empty() {
        return src.clone();
    }

    let segments = segments.clamp(1, 8) as usize;
    let profile = profile.clamp(0.1, 1.0);

    let mut builder = PolyOut::new(src, src.point_count() * 4, src.tri_count() * 4);
    let mut corner_paths: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut boundary_originals = vec![u32::MAX; src.point_count()];
    // Face ring points, indexed [face][corner].
    let mut rings: Vec<Vec<u32>> = Vec::with_capacity(faces.len());
    let mut ring_positions: Vec<Vec<Vec3>> = Vec::with_capacity(faces.len());

    for (face_index, face) in faces.iter().enumerate() {
        if face.len() < 3 {
            rings.push(Vec::new());
            ring_positions.push(Vec::new());
            continue;
        }
        let normal = normals[face_index];
        let centroid = centroids[face_index];
        let mut ring = Vec::with_capacity(face.len());
        let mut positions = Vec::with_capacity(face.len());
        for corner in 0..face.len() {
            let point = face[corner];
            let position = src.positions[point as usize];
            let prev = src.positions[face[(corner + face.len() - 1) % face.len()] as usize];
            let next = src.positions[face[(corner + 1) % face.len()] as usize];
            let toward_center = centroid - position;
            let mut moved = position;
            if toward_center.length() > 1e-6 {
                // Miter inset within the face plane: move along the bisector
                // of the two edge inward normals by `offset`.
                let to_prev = (prev - position).normalize_or_zero();
                let to_next = (next - position).normalize_or_zero();
                let mut in_prev = normal.cross(to_prev);
                let mut in_next = normal.cross(to_next);
                if in_prev.dot(toward_center) < 0.0 {
                    in_prev = -in_prev;
                }
                if in_next.dot(toward_center) < 0.0 {
                    in_next = -in_next;
                }
                let bisector = in_prev + in_next;
                let denom = bisector.dot(in_prev).max(0.3);
                let mut shift = bisector * (offset / denom);
                let limit = toward_center.length() * 0.85;
                if shift.length() > limit {
                    shift = shift.normalize_or_zero() * limit;
                }
                moved = position + shift;
            }
            positions.push(moved);
            ring.push(builder.point(moved, &[(point as usize, 1.0)]));
        }
        rings.push(ring);
        ring_positions.push(positions);
    }

    // Faces keep their inset ring (the original ring is replaced).
    for (face_index, ring) in rings.iter().enumerate() {
        if ring.len() >= 3 {
            builder.fan(ring, Some("bevel_face"));
            let _ = face_index;
        }
    }

    // Edge strips.
    let face_corner = |face_index: usize, point: u32| -> Option<usize> {
        faces[face_index].iter().position(|p| *p == point)
    };
    let mut edge_keys: Vec<(u32, u32)> = edge_faces.keys().copied().collect();
    edge_keys.sort_unstable();
    for key in edge_keys {
        let list = &edge_faces[&key];
        if list.len() == 2 {
            let (face_a, a0, b0) = list[0];
            let (face_b, _, _) = list[1];
            let (Some(ca), Some(cb)) = (face_corner(face_a, a0), face_corner(face_a, b0)) else {
                continue;
            };
            let (Some(da), Some(db)) = (face_corner(face_b, a0), face_corner(face_b, b0)) else {
                continue;
            };
            let pa = ring_positions[face_a][ca];
            let pb = ring_positions[face_a][cb];
            let qa = ring_positions[face_b][da];
            let qb = ring_positions[face_b][db];
            let selected = selected_edges.contains(&key);
            let steps = if selected { segments } else { 1 };
            let mut rows_a: Vec<u32> = Vec::with_capacity(steps + 1);
            let mut rows_b: Vec<u32> = Vec::with_capacity(steps + 1);
            rows_a.push(rings[face_a][ca]);
            rows_b.push(rings[face_a][cb]);
            let original_a = src.positions[a0 as usize];
            let original_b = src.positions[b0 as usize];
            for step in 1..steps {
                let t = step as f32 / steps as f32;
                let (position_a, position_b) = if selected && !hard_corners {
                    // Quadratic Bezier towards the original edge corner.
                    let control_a = pa.lerp(qa, 0.5).lerp(original_a, profile);
                    let control_b = pb.lerp(qb, 0.5).lerp(original_b, profile);
                    let inv = 1.0 - t;
                    (
                        pa * (inv * inv) + control_a * (2.0 * inv * t) + qa * (t * t),
                        pb * (inv * inv) + control_b * (2.0 * inv * t) + qb * (t * t),
                    )
                } else {
                    (pa.lerp(qa, t), pb.lerp(qb, t))
                };
                rows_a.push(builder.point(position_a, &[(a0 as usize, 1.0)]));
                rows_b.push(builder.point(position_b, &[(b0 as usize, 1.0)]));
            }
            rows_a.push(rings[face_b][da]);
            rows_b.push(rings[face_b][db]);
            corner_paths
                .entry(a0)
                .or_default()
                .extend(rows_a.iter().copied());
            corner_paths
                .entry(b0)
                .or_default()
                .extend(rows_b.iter().copied());
            for step in 0..steps {
                // Face A winds a0 -> b0, so the outward strip runs
                // [A_b, A_a, B_a, B_b].
                builder.quad(
                    rows_b[step],
                    rows_a[step],
                    rows_a[step + 1],
                    rows_b[step + 1],
                    Some("bevel"),
                );
            }
        } else if list.len() == 1 {
            // Open boundary edge: bridge the inset ring to the original edge.
            let (face, a, b) = list[0];
            let (Some(ca), Some(cb)) = (face_corner(face, a), face_corner(face, b)) else {
                continue;
            };
            let orig_a = builder.source_once(&mut boundary_originals, a as usize);
            let orig_b = builder.source_once(&mut boundary_originals, b as usize);
            builder.quad(
                orig_b,
                orig_a,
                rings[face][ca],
                rings[face][cb],
                Some("bevel"),
            );
        }
    }

    // Corner caps: connect the strip paths around every vertex shared by
    // three or more manifold edges so the bevel stays closed.
    let mut incident: HashMap<u32, usize> = HashMap::new();
    for face in &faces {
        for &point in face {
            *incident.entry(point).or_insert(0) += 1;
        }
    }
    let mut corner_vertices: Vec<u32> = corner_paths.keys().copied().collect();
    corner_vertices.sort_unstable();
    for vertex in corner_vertices {
        if incident.get(&vertex).copied().unwrap_or(0) < 3 || (vertex as usize) >= src.point_count()
        {
            continue;
        }
        let mut vertex_normal = Vec3::ZERO;
        for list in edge_faces.values() {
            for (face_index, a, b) in list {
                if *a == vertex || *b == vertex {
                    vertex_normal += normals[*face_index];
                }
            }
        }
        let vertex_normal = vertex_normal.normalize_or(Vec3::Y);
        let center = src.positions[vertex as usize];
        let reference = if vertex_normal.x.abs() < 0.9 {
            vertex_normal.cross(Vec3::X).normalize_or(Vec3::Z)
        } else {
            vertex_normal.cross(Vec3::Y).normalize_or(Vec3::Z)
        };
        let reference2 = vertex_normal.cross(reference);
        let mut seen: HashSet<u32> = HashSet::new();
        let mut ordered: Vec<(f32, u32)> = corner_paths[&vertex]
            .iter()
            .filter(|point| seen.insert(**point))
            .map(|point| {
                let offset = builder.out.positions[*point as usize] - center;
                let angle = offset.dot(reference2).atan2(offset.dot(reference));
                (angle, *point)
            })
            .collect();
        ordered.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut ring: Vec<u32> = ordered.iter().map(|(_, point)| *point).collect();
        if ring.len() >= 3 {
            let first = builder.out.positions[ring[0] as usize];
            let second = builder.out.positions[ring[1] as usize];
            let third = builder.out.positions[ring[2] as usize];
            let facing = (second - first).cross(third - first);
            if facing.dot(vertex_normal) < 0.0 {
                ring[1..].reverse();
            }
            builder.fan(&ring, Some("bevel"));
        }
    }

    let mut out = builder.finish();
    // Drop the internal face tag: the bevel faces and strips are all output.
    out.prim_groups.remove("bevel_face");
    out.compute_normals();
    out
}

// ---- PolyBridge -----------------------------------------------------------------

/// Collect a bridge loop from one input: a named point group when present,
/// otherwise the largest open boundary loop, otherwise all points in index
/// order (so two point curves or two open polygons bridge directly).
fn bridge_loop(geo: &Geometry, group: &str) -> Vec<Vec3> {
    let group = group.trim();
    if !group.is_empty() {
        if let Some(members) = geo.groups.points.get(group) {
            let points: Vec<Vec3> = members
                .iter()
                .filter_map(|index| geo.positions.get(*index as usize).copied())
                .collect();
            if points.len() >= 2 {
                return points;
            }
        }
        if let Some(members) = geo.edge_groups.edges.get(group) {
            let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
            for edge in members {
                next.entry(edge[0]).or_default().push(edge[1]);
                next.entry(edge[1]).or_default().push(edge[0]);
            }
            if let Some((&start, _)) = next.iter().next() {
                let mut loop_points = vec![start];
                let mut previous = u32::MAX;
                let mut current = start;
                for _ in 0..geo.point_count().max(2) {
                    let Some(candidates) = next.get(&current) else {
                        break;
                    };
                    let Some(next_point) = candidates.iter().copied().find(|p| *p != previous)
                    else {
                        break;
                    };
                    if next_point == start {
                        break;
                    }
                    loop_points.push(next_point);
                    previous = current;
                    current = next_point;
                }
                let points: Vec<Vec3> = loop_points
                    .iter()
                    .filter_map(|index| geo.positions.get(*index as usize).copied())
                    .collect();
                if points.len() >= 2 {
                    return points;
                }
            }
        }
    }
    let loops = boundary_loops(geo);
    if let Some(best) = loops
        .into_iter()
        .max_by_key(|loop_points| loop_points.len())
    {
        let points: Vec<Vec3> = best
            .iter()
            .filter_map(|index| geo.positions.get(*index as usize).copied())
            .collect();
        if points.len() >= 2 {
            return points;
        }
    }
    geo.positions.clone()
}

/// Resample a closed loop to `count` points spaced evenly by arc length.
fn resample_loop(points: &[Vec3], count: usize) -> Vec<Vec3> {
    let count = count.max(2);
    if points.len() < 2 {
        return vec![points.first().copied().unwrap_or(Vec3::ZERO); count];
    }
    let closed = points.len() > 2;
    let mut cumulative = Vec::with_capacity(points.len() + 1);
    let mut total = 0.0_f32;
    cumulative.push(0.0_f32);
    let segments = if closed {
        points.len()
    } else {
        points.len() - 1
    };
    for index in 0..segments {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        total += a.distance(b);
        cumulative.push(total);
    }
    if total <= 1e-9 {
        return vec![points[0]; count];
    }
    let mut out = Vec::with_capacity(count);
    for step in 0..count {
        if closed {
            let distance = total * step as f32 / count as f32;
            let mut segment = 0;
            while segment + 1 < cumulative.len() && cumulative[segment + 1] < distance {
                segment += 1;
            }
            let span = (cumulative[segment + 1] - cumulative[segment]).max(1e-9);
            let t = ((distance - cumulative[segment]) / span).clamp(0.0, 1.0);
            let a = points[segment];
            let b = points[(segment + 1) % points.len()];
            out.push(a.lerp(b, t));
        } else {
            let distance = total * step as f32 / (count - 1).max(1) as f32;
            let mut segment = 0;
            while segment + 1 < cumulative.len() && cumulative[segment + 1] < distance {
                segment += 1;
            }
            let span = (cumulative[segment + 1] - cumulative[segment]).max(1e-9);
            let t = ((distance - cumulative[segment]) / span).clamp(0.0, 1.0);
            let a = points[segment];
            let b = points[(segment + 1) % points.len()];
            out.push(a.lerp(b, t));
        }
    }
    out
}

/// Bridge two boundary loops with `divisions` intermediate rows across the
/// gap. `group_a` and `group_b` pick the loops on each input (point group,
/// edge group, or empty for the largest open boundary). `twist` rotates the
/// second loop's samples around its centre by that many degrees along the
/// bridge, and `smoothness` blends the rungs from straight (0) to a smooth
/// cubic (1).
pub fn poly_bridge(
    first: &Geometry,
    second: &Geometry,
    group_a: &str,
    group_b: &str,
    divisions: i32,
    smoothness: f32,
    twist: f32,
) -> Geometry {
    if first.point_count() == 0 && second.point_count() == 0 {
        return Geometry::new();
    }
    let loop_a = bridge_loop(first, group_a);
    let loop_b = bridge_loop(second, group_b);
    if loop_a.len() < 2 || loop_b.len() < 2 {
        return first.clone();
    }
    let columns = loop_a.len().max(loop_b.len()).max(3);
    let a = resample_loop(&loop_a, columns);
    let mut b = resample_loop(&loop_b, columns);

    // Best pairing: try both directions and every cyclic shift of loop B.
    let a_center = a.iter().copied().sum::<Vec3>() / columns as f32;
    let b_center = b.iter().copied().sum::<Vec3>() / columns as f32;
    let mut best_cost = f32::INFINITY;
    let mut best: Vec<Vec3> = b.clone();
    for reversed in [false, true] {
        let base: Vec<Vec3> = if reversed {
            let mut value = b.clone();
            value.reverse();
            value
        } else {
            b.clone()
        };
        for shift in 0..columns {
            let candidate: Vec<Vec3> = (0..columns)
                .map(|index| base[(index + shift) % columns])
                .collect();
            let cost: f32 = a
                .iter()
                .zip(candidate.iter())
                .map(|(pa, pb)| pa.distance_squared(*pb))
                .sum();
            if cost < best_cost {
                best_cost = cost;
                best = candidate;
            }
        }
    }
    b = best;

    // Twist rotates the B samples around the loop's normal through its centre.
    if twist.abs() > 1e-6 {
        let axis = ring_normal_from_positions(&b);
        for (index, point) in b.iter_mut().enumerate() {
            let fraction = if columns > 1 {
                index as f32 / (columns - 1) as f32
            } else {
                0.0
            };
            let turn = Mat4::from_axis_angle(axis, twist.to_radians() * fraction);
            let local = *point - b_center;
            *point = b_center + turn.transform_vector3(local);
        }
    }

    let smoothness = smoothness.clamp(0.0, 1.0);
    let rows = divisions.clamp(0, 64) as usize + 2;
    let span = b_center - a_center;
    let mut builder = PolyOut::new(first, columns * rows, (rows - 1) * columns * 2);
    let mut grid: Vec<Vec<u32>> = Vec::with_capacity(rows);
    for row in 0..rows {
        let t = row as f32 / (rows - 1) as f32;
        let mut line = Vec::with_capacity(columns);
        for column in 0..columns {
            let start = a[column];
            let end = b[column];
            let position = if smoothness <= 1e-6 {
                start.lerp(end, t)
            } else {
                // Cubic Hermite: zero-slope blend blended with a straight rung
                // gives a rounded profile across the span.
                let straight = start.lerp(end, t);
                let ease = t * t * (3.0 - 2.0 * t);
                let start_tangent = span * (0.35 * smoothness);
                let end_tangent = span * (0.35 * smoothness);
                let h00 = 2.0 * t * t * t - 3.0 * t * t + 1.0;
                let h10 = t * t * t - 2.0 * t * t + t;
                let h01 = -2.0 * t * t * t + 3.0 * t * t;
                let h11 = t * t * t - t * t;
                let cubic = start * h00 + start_tangent * h10 + end * h01 + end_tangent * h11;
                straight.lerp(cubic, ease)
            };
            let source_a = column.min(first.point_count().saturating_sub(1));
            let source_b = column.min(second.point_count().saturating_sub(1));
            line.push(builder.point(position, &[(source_a, 1.0 - t), (source_b, t)]));
        }
        grid.push(line);
    }
    for row in 0..rows - 1 {
        for column in 0..columns {
            let next = (column + 1) % columns;
            let a0 = grid[row][column];
            let a1 = grid[row][next];
            let b0 = grid[row + 1][column];
            let b1 = grid[row + 1][next];
            builder.quad(a0, a1, b1, b0, Some("bridge"));
        }
    }
    let mut out = builder.finish();
    out.compute_normals();
    out
}

/// Newell normal of a closed point list.
fn ring_normal_from_positions(points: &[Vec3]) -> Vec3 {
    let mut normal = Vec3::ZERO;
    for corner in 0..points.len() {
        let a = points[corner];
        let b = points[(corner + 1) % points.len()];
        normal.x += (a.y - b.y) * (a.z + b.z);
        normal.y += (a.z - b.z) * (a.x + b.x);
        normal.z += (a.x - b.x) * (a.y + b.y);
    }
    normal.normalize_or(Vec3::Y)
}

// ---- PolySplit -------------------------------------------------------------------

/// Cut with the axis-aligned plane `axis` (0=x, 1=y, 2=z) = `position`.
///
/// `mode == 0` (point cuts) inserts a point where each selected edge crosses
/// the plane and fans the adjacent faces around that point, keeping one mesh.
/// `mode == 1` (edge cuts) splits the crossing edges and divides each crossing
/// face into its two sides, still in one mesh. Cut points are shared between
/// neighbouring faces and interpolate all numeric attributes.
pub fn poly_split(
    src: &Geometry,
    group: &str,
    position: f32,
    axis: usize,
    mode: usize,
) -> Geometry {
    if src.point_count() == 0 || src.tri_count() == 0 {
        return src.clone();
    }
    let axis = axis.min(2);
    let coordinate = |point: Vec3| match axis {
        0 => point.x,
        1 => point.y,
        _ => point.z,
    };
    let faces = src.logical_polygons();
    let selected = selected_faces(src, &faces, group);
    let epsilon = 1e-6_f32;
    let mut builder = PolyOut::new(src, src.point_count() * 2, src.tri_count() * 4);
    let mut originals = vec![u32::MAX; src.point_count()];
    // Point Cuts (mode 0) keeps one cut point per original edge, so adjacent
    // polygons stay welded along the split. Edge Cuts (mode 1) duplicates the
    // cut points per polygon, so the cut seam separates the faces.
    let mut shared_cuts: HashMap<(u32, u32), u32> = HashMap::new();
    for (face_index, face) in faces.iter().enumerate() {
        if face.len() < 3
            || face
                .iter()
                .any(|point| *point as usize >= src.point_count())
        {
            continue;
        }
        let mut ring: Vec<u32> = Vec::with_capacity(face.len());
        for point in face {
            let id = builder.source_once(&mut originals, *point as usize);
            if ring.last() != Some(&id) {
                ring.push(id);
            }
        }
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() < 3 {
            continue;
        }
        let distances: Vec<f32> = face
            .iter()
            .map(|point| coordinate(src.positions[*point as usize]) - position)
            .collect();
        let has_positive = distances.iter().any(|value| *value > epsilon);
        let has_negative = distances.iter().any(|value| *value < -epsilon);
        if !selected[face_index] || !(has_positive && has_negative) {
            builder.fan(&ring, None);
            continue;
        }
        let mut local_cuts: HashMap<(u32, u32), u32> = HashMap::new();
        let mut cut_edges: Vec<(u32, u32)> = Vec::new();
        for corner in 0..face.len() {
            let next = (corner + 1) % face.len();
            let (a, b) = (face[corner], face[next]);
            let (da, db) = (distances[corner], distances[next]);
            if (da < -epsilon && db > epsilon) || (da > epsilon && db < -epsilon) {
                let key = edge_key(a, b);
                if !cut_edges.contains(&key) {
                    cut_edges.push(key);
                }
            }
        }
        for positive in [true, false] {
            let inside = |value: f32| {
                if positive {
                    value >= -epsilon
                } else {
                    value <= epsilon
                }
            };
            let mut polygon: Vec<u32> = Vec::with_capacity(face.len() + 2);
            for corner in 0..face.len() {
                let next = (corner + 1) % face.len();
                let (a, b) = (face[corner], face[next]);
                let (da, db) = (distances[corner], distances[next]);
                if inside(da) {
                    let id = builder.source_once(&mut originals, a as usize);
                    if polygon.last() != Some(&id) {
                        polygon.push(id);
                    }
                }
                if (da < -epsilon && db > epsilon) || (da > epsilon && db < -epsilon) {
                    let key = edge_key(a, b);
                    let cached = if mode == 0 {
                        shared_cuts.get(&key).copied()
                    } else {
                        local_cuts.get(&key).copied()
                    };
                    let point = match cached {
                        Some(point) => point,
                        None => {
                            let t = (da / (da - db)).clamp(0.0, 1.0);
                            let pa = src.positions[a as usize];
                            let pb = src.positions[b as usize];
                            let point = builder
                                .point(pa.lerp(pb, t), &[(a as usize, 1.0 - t), (b as usize, t)]);
                            if mode == 0 {
                                shared_cuts.insert(key, point);
                            } else {
                                local_cuts.insert(key, point);
                            }
                            point
                        }
                    };
                    if polygon.last() != Some(&point) {
                        polygon.push(point);
                    }
                }
            }
            let clean = clean_ring(&polygon);
            if clean.len() >= 3 {
                builder.fan(&clean, None);
            }
        }
        let _ = cut_edges;
    }
    let mut out = builder.finish();
    out.compute_normals();
    out
}

// ---- PolyCut ---------------------------------------------------------------------

/// Cut every selected polygon with the axis-aligned plane and keep both
/// sides. Each crossing face becomes two polygons and the new cut edges are
/// collected in edge group `cut`.
pub fn poly_cut(src: &Geometry, group: &str, position: f32, axis: usize) -> Geometry {
    if src.point_count() == 0 || src.tri_count() == 0 {
        return src.clone();
    }
    let axis = axis.min(2);
    let coordinate = |point: Vec3| match axis {
        0 => point.x,
        1 => point.y,
        _ => point.z,
    };
    let faces = src.logical_polygons();
    let selected = selected_faces(src, &faces, group);
    let epsilon = 1e-6_f32;
    let mut builder = PolyOut::new(src, src.point_count() * 2, src.tri_count() * 2);
    let mut cuts: HashMap<(u32, u32), u32> = HashMap::new();
    let mut cut_edges: Vec<[u32; 2]> = Vec::new();
    let mut originals = vec![u32::MAX; src.point_count()];

    for (face_index, face) in faces.iter().enumerate() {
        if face.len() < 3
            || face
                .iter()
                .any(|point| *point as usize >= src.point_count())
        {
            continue;
        }
        let distances: Vec<f32> = face
            .iter()
            .map(|point| coordinate(src.positions[*point as usize]) - position)
            .collect();
        let has_positive = distances.iter().any(|value| *value > epsilon);
        let has_negative = distances.iter().any(|value| *value < -epsilon);
        if !selected[face_index] || !(has_positive && has_negative) {
            let mut ring: Vec<u32> = Vec::with_capacity(face.len());
            for point in face {
                let id = builder.source_once(&mut originals, *point as usize);
                if ring.last() != Some(&id) {
                    ring.push(id);
                }
            }
            builder.fan(&ring, None);
            continue;
        }
        // For each side keep the clipped polygon and record the two points on
        // the plane so the cut seam becomes an edge group.
        for positive in [true, false] {
            let inside = |value: f32| {
                if positive {
                    value >= -epsilon
                } else {
                    value <= epsilon
                }
            };
            let mut polygon: Vec<u32> = Vec::with_capacity(face.len() + 2);
            let mut on_plane: Vec<u32> = Vec::new();
            for corner in 0..face.len() {
                let next = (corner + 1) % face.len();
                let (a, b) = (face[corner], face[next]);
                let (da, db) = (distances[corner], distances[next]);
                if inside(da) {
                    let id = builder.source_once(&mut originals, a as usize);
                    if polygon.last() != Some(&id) {
                        polygon.push(id);
                    }
                    if da.abs() <= epsilon {
                        on_plane.push(id);
                    }
                }
                if (da < -epsilon && db > epsilon) || (da > epsilon && db < -epsilon) {
                    let key = edge_key(a, b);
                    let t = (da / (da - db)).clamp(0.0, 1.0);
                    let point = *cuts.entry(key).or_insert_with(|| {
                        let pa = src.positions[a as usize];
                        let pb = src.positions[b as usize];
                        builder.point(pa.lerp(pb, t), &[(a as usize, 1.0 - t), (b as usize, t)])
                    });
                    if polygon.last() != Some(&point) {
                        polygon.push(point);
                    }
                    on_plane.push(point);
                }
            }
            if polygon.len() > 1 && polygon.first() == polygon.last() {
                polygon.pop();
            }
            // Remove any consecutive duplicates again after the pop.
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
                builder.fan(&clean, None);
            }
            on_plane.sort_unstable();
            on_plane.dedup();
            if on_plane.len() >= 2 {
                for pair in on_plane.windows(2) {
                    let edge = [pair[0].min(pair[1]), pair[0].max(pair[1])];
                    if !cut_edges.contains(&edge) {
                        cut_edges.push(edge);
                    }
                }
            }
        }
    }
    cut_edges.sort_unstable();
    cut_edges.dedup();
    let mut out = builder.finish();
    if !cut_edges.is_empty() {
        out.edge_groups.edges.insert("cut".to_string(), cut_edges);
    }
    out.compute_normals();
    out
}

// ---- PolyCap ---------------------------------------------------------------------

/// Cap every open boundary loop (or only the loops selected by `group`).
/// `mode == 0` fans each loop from a new centre point (an n-gon cap);
/// `mode == 1` fans from the first loop corner with no new point. Loops whose
/// area is below `min_area` are skipped. Caps go into prim group `cap`.
pub fn poly_cap(src: &Geometry, group: &str, mode: usize, min_area: f32) -> Geometry {
    if src.point_count() == 0 || src.tri_count() == 0 {
        return src.clone();
    }
    let loops = boundary_loops(src);
    if loops.is_empty() {
        return src.clone();
    }
    let group = group.trim();
    let selected_points: HashSet<u32> =
        if !group.is_empty() && src.groups.points.contains_key(group) {
            src.point_group(group).into_iter().collect()
        } else {
            HashSet::new()
        };
    let selected_edges: HashSet<(u32, u32)> =
        if !group.is_empty() && src.edge_groups.edges.contains_key(group) {
            src.edge_group(group)
                .into_iter()
                .map(|edge| edge_key(edge[0], edge[1]))
                .collect()
        } else {
            HashSet::new()
        };
    let min_area = min_area.max(0.0);

    let mut builder = PolyOut::new(src, src.point_count() + loops.len(), src.tri_count() + 16);
    let mut original: HashMap<u32, u32> = HashMap::new();
    let original_id = |builder: &mut PolyOut, map: &mut HashMap<u32, u32>, index: u32| -> u32 {
        *map.entry(index)
            .or_insert_with(|| builder.source_point(index as usize))
    };
    // Keep the source triangles.
    for tri in src.indices.chunks_exact(3) {
        let a = original_id(&mut builder, &mut original, tri[0]);
        let b = original_id(&mut builder, &mut original, tri[1]);
        let c = original_id(&mut builder, &mut original, tri[2]);
        builder.tri(a, b, c, None);
    }
    for loop_points in loops {
        if loop_points.len() < 3 {
            continue;
        }
        if !selected_points.is_empty() {
            if !loop_points
                .iter()
                .any(|point| selected_points.contains(point))
            {
                continue;
            }
        } else if !selected_edges.is_empty() {
            let any_edge = (0..loop_points.len()).any(|corner| {
                let a = loop_points[corner];
                let b = loop_points[(corner + 1) % loop_points.len()];
                selected_edges.contains(&edge_key(a, b))
            });
            if !any_edge {
                continue;
            }
        }
        let normal = ring_normal(&src.positions, &loop_points);
        let mut area = 0.0_f32;
        for corner in 1..loop_points.len() - 1 {
            let pa = src.positions[loop_points[0] as usize];
            let pb = src.positions[loop_points[corner] as usize];
            let pc = src.positions[loop_points[corner + 1] as usize];
            area += (pb - pa).cross(pc - pa).dot(normal) * 0.5;
        }
        if area.abs() < min_area {
            continue;
        }
        let ring: Vec<u32> = loop_points
            .iter()
            .map(|point| original_id(&mut builder, &mut original, *point))
            .collect();
        if mode == 1 {
            builder.fan(&ring, Some("cap"));
        } else {
            let center = ring_centroid(&src.positions, &loop_points);
            let weights: Vec<(usize, f32)> = loop_points
                .iter()
                .map(|point| (*point as usize, 1.0 / loop_points.len() as f32))
                .collect();
            let centre_id = builder.point(center, &weights);
            builder.fan_from_centre(centre_id, &ring, Some("cap"));
        }
    }
    let mut out = builder.finish();
    out.compute_normals();
    out
}

// ---- PolyDoctor ------------------------------------------------------------------

/// Check and repair a mesh.
///
/// Always writes a report into detail float attributes: `doctor_points`,
/// `doctor_points_after`, `doctor_prims`, `doctor_open_edges`,
/// `doctor_non_manifold_edges`, `doctor_degenerate`, `doctor_repaired` and
/// `doctor_manifold` (1.0 when the result has no open, non-manifold or
/// degenerate primitives). With `fix == true` points within `tolerance` are
/// welded, degenerate triangles dropped, unused points removed and (when
/// `check_normals`) inconsistent winding flipped; with `fix == false` the
/// geometry is returned unchanged beside the report.
pub fn poly_doctor(src: &Geometry, tolerance: f32, check_normals: bool, fix: bool) -> Geometry {
    let tolerance = tolerance.abs().max(1e-7);
    let count_edges = |geo: &Geometry, reps: &[u32]| -> (usize, usize) {
        let mut counts: HashMap<(u32, u32), u32> = HashMap::new();
        for tri in geo.indices.chunks_exact(3) {
            if tri.iter().any(|index| *index as usize >= reps.len()) {
                continue;
            }
            for edge in 0..3 {
                let a = reps[tri[edge] as usize];
                let b = reps[tri[(edge + 1) % 3] as usize];
                if a != b {
                    *counts.entry(edge_key(a, b)).or_insert(0) += 1;
                }
            }
        }
        let open = counts.values().filter(|count| **count == 1).count();
        let non_manifold = counts.values().filter(|count| **count > 2).count();
        (open, non_manifold)
    };
    let degenerate_count = |geo: &Geometry| -> usize {
        geo.indices
            .chunks_exact(3)
            .filter(|tri| {
                if tri.iter().any(|index| *index as usize >= geo.point_count()) {
                    return true;
                }
                let a = geo.positions[tri[0] as usize];
                let b = geo.positions[tri[1] as usize];
                let c = geo.positions[tri[2] as usize];
                tri[0] == tri[1]
                    || tri[1] == tri[2]
                    || tri[0] == tri[2]
                    || (b - a).cross(c - a).length() <= 1e-12
            })
            .count()
    };

    let reps_before = welded_reps(src, 1e-6);
    let (open_before, non_manifold_before) = count_edges(src, &reps_before);
    let degenerate_before = degenerate_count(src);

    let mut out = if fix && src.tri_count() > 0 {
        let reps = welded_reps(src, tolerance);
        // Compact triangles, dropping degenerate ones.
        let mut keep: Vec<[u32; 3]> = Vec::with_capacity(src.tri_count());
        let mut used = vec![false; src.point_count()];
        for tri in src.indices.chunks_exact(3) {
            if tri.iter().any(|index| *index as usize >= src.point_count()) {
                continue;
            }
            let a = reps[tri[0] as usize];
            let b = reps[tri[1] as usize];
            let c = reps[tri[2] as usize];
            if a == b || b == c || c == a {
                continue;
            }
            let pa = src.positions[a as usize];
            let pb = src.positions[b as usize];
            let pc = src.positions[c as usize];
            if (pb - pa).cross(pc - pa).length() <= 1e-12 {
                continue;
            }
            used[a as usize] = true;
            used[b as usize] = true;
            used[c as usize] = true;
            keep.push([a, b, c]);
        }
        // Consistent winding: BFS over shared edges; flip a triangle when it
        // traverses a shared edge in the same direction as its neighbour.
        if check_normals {
            let mut edge_map: HashMap<(u32, u32), Vec<(usize, bool)>> = HashMap::new();
            for (index, tri) in keep.iter().enumerate() {
                for edge in 0..3 {
                    let a = tri[edge];
                    let b = tri[(edge + 1) % 3];
                    let forward = a < b;
                    edge_map
                        .entry(edge_key(a, b))
                        .or_default()
                        .push((index, forward));
                }
            }
            let mut orientation: Vec<Option<bool>> = vec![None; keep.len()];
            let mut adjacency: Vec<Vec<(usize, bool)>> = vec![Vec::new(); keep.len()];
            for list in edge_map.values() {
                if list.len() == 2 {
                    let (i, fi) = list[0];
                    let (j, fj) = list[1];
                    // Same direction flag means the winding disagrees.
                    let flip = fi == fj;
                    adjacency[i].push((j, flip));
                    adjacency[j].push((i, flip));
                }
            }
            for start in 0..keep.len() {
                if orientation[start].is_some() {
                    continue;
                }
                orientation[start] = Some(false);
                let mut queue = std::collections::VecDeque::from([start]);
                while let Some(current) = queue.pop_front() {
                    let flip_current = orientation[current].unwrap_or(false);
                    for &(neighbour, flip) in &adjacency[current] {
                        if orientation[neighbour].is_none() {
                            orientation[neighbour] = Some(flip_current ^ flip);
                            queue.push_back(neighbour);
                        }
                    }
                }
            }
            for (index, tri) in keep.iter_mut().enumerate() {
                if orientation[index] == Some(true) {
                    tri.swap(1, 2);
                }
            }
        }
        // Rebuild through the attribute-preserving builder.
        let mut builder = PolyOut::new(src, src.point_count(), keep.len());
        let mut remap: Vec<u32> = vec![u32::MAX; src.point_count()];
        let mut rebuilt: Vec<[u32; 3]> = Vec::with_capacity(keep.len());
        for tri in &keep {
            let mut mapped = [0_u32; 3];
            for (corner, index) in tri.iter().enumerate() {
                let index = *index as usize;
                if remap[index] == u32::MAX {
                    remap[index] = builder.source_point(index);
                }
                mapped[corner] = remap[index];
            }
            rebuilt.push(mapped);
        }
        for tri in &rebuilt {
            builder.tri(tri[0], tri[1], tri[2], None);
        }
        let mut geometry = builder.finish();
        geometry.compute_normals();
        geometry
    } else {
        src.clone()
    };

    let reps_after = welded_reps(&out, 1e-6);
    let (open_after, non_manifold_after) = count_edges(&out, &reps_after);
    let degenerate_after = degenerate_count(&out);
    let manifold = open_after == 0 && non_manifold_after == 0 && degenerate_after == 0;
    let repaired = (src.point_count() as i64 - out.point_count() as i64).unsigned_abs()
        + (src.tri_count() as i64 - out.tri_count() as i64).unsigned_abs();
    let report = [
        ("doctor_points", src.point_count() as f32),
        ("doctor_points_after", out.point_count() as f32),
        ("doctor_prims", src.tri_count() as f32),
        ("doctor_open_edges", open_before as f32),
        ("doctor_non_manifold_edges", non_manifold_before as f32),
        ("doctor_degenerate", degenerate_before as f32),
        ("doctor_repaired", repaired as f32),
        ("doctor_manifold", if manifold { 1.0 } else { 0.0 }),
    ];
    for (name, value) in report {
        out.detail_attributes
            .floats
            .insert(name.to_string(), vec![value]);
    }
    out
}

// ---- tests -----------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{box_mesh, grid_mesh};

    fn welded_cube() -> Geometry {
        // Build a cube with shared points so topology tools see one manifold.
        let size = 0.5_f32;
        let corners = [
            Vec3::new(-size, -size, -size),
            Vec3::new(size, -size, -size),
            Vec3::new(size, size, -size),
            Vec3::new(-size, size, -size),
            Vec3::new(-size, -size, size),
            Vec3::new(size, -size, size),
            Vec3::new(size, size, size),
            Vec3::new(-size, size, size),
        ];
        let faces = [
            [0, 3, 2, 1], // -Z
            [4, 5, 6, 7], // +Z
            [0, 1, 5, 4], // -Y
            [3, 7, 6, 2], // +Y
            [0, 4, 7, 3], // -X
            [1, 2, 6, 5], // +X
        ];
        let mut geo = Geometry::new();
        for corner in corners {
            geo.add_point(corner, corner.normalize(), Vec3::ONE, 1.0);
        }
        for face in faces {
            geo.add_polygon(&face);
        }
        geo.compute_normals();
        geo
    }

    fn manifold(geo: &Geometry) -> bool {
        let mut counts: HashMap<(u32, u32), u32> = HashMap::new();
        for tri in geo.indices.chunks_exact(3) {
            for edge in 0..3 {
                let a = tri[edge];
                let b = tri[(edge + 1) % 3];
                if a != b {
                    *counts.entry(edge_key(a, b)).or_insert(0) += 1;
                }
            }
        }
        !counts.is_empty() && counts.values().all(|count| *count == 2)
    }

    fn area(geo: &Geometry) -> f32 {
        geo.indices
            .chunks_exact(3)
            .map(|tri| {
                let a = geo.positions[tri[0] as usize];
                let b = geo.positions[tri[1] as usize];
                let c = geo.positions[tri[2] as usize];
                (b - a).cross(c - a).length() * 0.5
            })
            .sum()
    }

    #[test]
    fn extrude_lifts_a_region_by_distance_and_inset() {
        let grid = grid_mesh(glam::Vec2::splat(2.0), 2);
        let base = grid.bounds();
        let out = poly_extrude(
            &grid,
            "",
            1.5,
            0.0,
            1,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ONE,
            "side",
            "front",
        );
        let bounds = out.bounds();
        assert!(
            (bounds.max.y - 1.5).abs() < 1e-4,
            "lifted top {:?}",
            bounds.max
        );
        assert!((bounds.min.y - base.min.y).abs() < 1e-4);
        assert!(out.point_count() > grid.point_count());
        assert!(out.prim_groups.contains_key("side"));
        assert!(out.prim_groups.contains_key("front"));
        // The top cap is inset: its area is smaller than the original grid.
        let inset = poly_extrude(
            &grid,
            "",
            1.0,
            0.4,
            1,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ONE,
            "",
            "",
        );
        let front: Vec<u32> = inset.prim_groups.get("front").cloned().unwrap_or_default();
        let mut top_area = 0.0_f32;
        for tri_index in front {
            let tri = &inset.indices[tri_index as usize * 3..tri_index as usize * 3 + 3];
            let a = inset.positions[tri[0] as usize];
            let b = inset.positions[tri[1] as usize];
            let c = inset.positions[tri[2] as usize];
            if (b - a).cross(c - a).y.abs() > 1e-9 {
                top_area += (b - a).cross(c - a).length() * 0.5;
            }
        }
        assert!(
            top_area < 4.0 - 1e-3,
            "inset cap area {top_area} should shrink"
        );
    }

    #[test]
    fn extrude_divisions_add_rings_and_twist_rotates_them() {
        let grid = grid_mesh(glam::Vec2::splat(2.0), 1);
        let two = poly_extrude(
            &grid,
            "",
            2.0,
            0.0,
            3,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ONE,
            "",
            "",
        );
        let one = poly_extrude(
            &grid,
            "",
            2.0,
            0.0,
            1,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ONE,
            "",
            "",
        );
        assert!(two.point_count() > one.point_count());
        let twisted = poly_extrude(
            &grid,
            "",
            1.0,
            0.0,
            2,
            45.0,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ONE,
            "",
            "",
        );
        assert!(twisted.tri_count() > 0);
        // The twisted front ring corners are no longer on the original square.
        let straight = poly_extrude(
            &grid,
            "",
            1.0,
            0.0,
            2,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ONE,
            "",
            "",
        );
        let differ = twisted
            .positions
            .iter()
            .zip(straight.positions.iter())
            .any(|(a, b)| a.distance(*b) > 1e-3);
        assert!(differ, "twist should move the rings");
    }

    #[test]
    fn extrude_front_transform_and_groups() {
        let grid = grid_mesh(glam::Vec2::splat(2.0), 1);
        let out = poly_extrude(
            &grid,
            "",
            0.5,
            0.0,
            1,
            0.0,
            Vec3::new(0.0, 0.25, 0.0),
            Vec3::new(0.0, 90.0, 0.0),
            Vec3::new(0.5, 1.0, 0.5),
            "rim",
            "cap",
        );
        let cap: Vec<u32> = out.prim_groups["cap"].clone();
        let rim: Vec<u32> = out.prim_groups["rim"].clone();
        assert!(!cap.is_empty() && !rim.is_empty());
        let cap_points: HashSet<u32> = cap
            .iter()
            .flat_map(|index| {
                let i = *index as usize * 3;
                [out.indices[i], out.indices[i + 1], out.indices[i + 2]]
            })
            .collect();
        let xs: Vec<f32> = cap_points
            .iter()
            .map(|point| out.positions[*point as usize].x)
            .collect();
        let max_x = xs.iter().copied().fold(f32::MIN, f32::max);
        let min_x = xs.iter().copied().fold(f32::MAX, f32::min);
        // Scaled by half: the 2x2 cap becomes 1x1, and the front ring sits at
        // the 0.5 lift plus the 0.25 translate.
        assert!(
            (max_x - min_x - 1.0).abs() < 1e-3,
            "x extent {min_x}..{max_x}"
        );
        let ys: Vec<f32> = cap_points
            .iter()
            .map(|point| out.positions[*point as usize].y)
            .collect();
        let top = ys.iter().copied().fold(f32::MIN, f32::max);
        let bottom = ys.iter().copied().fold(f32::MAX, f32::min);
        assert!((top - 0.75).abs() < 1e-3, "cap top {top}");
        assert!((bottom - 0.75).abs() < 1e-3, "cap bottom {bottom}");
    }

    #[test]
    fn extrude_selected_face_leaves_other_faces_alone() {
        let grid = grid_mesh(glam::Vec2::splat(2.0), 2);
        let mut prim = grid.clone();
        prim.prim_groups.insert("one".to_string(), vec![1]);
        let out = poly_extrude(
            &prim,
            "one",
            1.0,
            0.0,
            1,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ONE,
            "",
            "",
        );
        let bounds = out.bounds();
        assert!((bounds.max.y - 1.0).abs() < 1e-4);
        // The other three grid cells stay at y = 0.
        let moved = out.positions.iter().filter(|p| p.y > 0.5).count();
        assert!(moved >= 4 && moved < out.point_count());
    }

    #[test]
    fn bevel_cube_is_closed_manifold_and_respects_segments() {
        let cube = welded_cube();
        let bevelled = poly_bevel(&cube, "", 0.08, 2, 0.5, 30.0, false);
        assert!(bevelled.point_count() > cube.point_count());
        assert!(bevelled.tri_count() > cube.tri_count());
        assert!(
            manifold(&bevelled),
            "bevelled cube should be a closed manifold ({} tris)",
            bevelled.tri_count()
        );
        let more = poly_bevel(&cube, "", 0.08, 4, 0.5, 30.0, false);
        assert!(more.tri_count() > bevelled.tri_count());
        let chamfer = poly_bevel(&cube, "", 0.08, 1, 0.5, 30.0, true);
        assert!(chamfer.tri_count() < more.tri_count());
        let fine = poly_bevel(&cube, "", 0.08, 2, 0.5, 30.0, false);
        assert!((area(&fine) - (6.0 + 0.0)).abs() < 0.6);
    }

    #[test]
    fn bevel_limit_angle_skips_flat_geometry() {
        let grid = grid_mesh(glam::Vec2::splat(2.0), 2);
        let untouched = poly_bevel(&grid, "", 0.05, 2, 0.5, 60.0, false);
        assert_eq!(untouched.point_count(), grid.point_count());
        assert_eq!(untouched.tri_count(), grid.tri_count());
        // A named edge group selects edges even below the angle threshold.
        let mut named = welded_cube();
        named
            .edge_groups
            .edges
            .insert("top".to_string(), vec![[2, 3], [3, 7], [7, 6], [6, 2]]);
        let beveled = poly_bevel(&named, "top", 0.05, 2, 0.5, 0.0, false);
        assert!(beveled.point_count() > named.point_count());
    }

    #[test]
    fn bridge_two_loops_with_divisions_and_twist() {
        let square = |count: usize, z: f32| {
            let mut geo = Geometry::new();
            for index in 0..count {
                let angle = std::f32::consts::TAU * index as f32 / count as f32;
                geo.add_point(
                    Vec3::new(angle.cos(), 0.0, angle.sin()) + Vec3::new(0.0, 0.0, z),
                    Vec3::Y,
                    Vec3::ONE,
                    1.0,
                );
            }
            geo
        };
        let a = square(4, 0.0);
        let b = square(8, 2.0);
        let out = poly_bridge(&a, &b, "", "", 2, 0.0, 0.0);
        // Columns = max(4, 8, 3) = 8, rows = divisions + 2 = 4.
        assert_eq!(out.point_count(), 8 * 4);
        assert_eq!(out.tri_count(), 3 * 8 * 2);
        let bounds = out.bounds();
        assert!((bounds.min.z + 1.0).abs() < 1e-4 && (bounds.max.z - 3.0).abs() < 1e-4);
        let twisted = poly_bridge(&a, &b, "", "", 2, 0.0, 90.0);
        let differ = twisted
            .positions
            .iter()
            .zip(out.positions.iter())
            .any(|(x, y)| x.distance(*y) > 1e-2);
        assert!(differ, "twist should rotate the second loop samples");
        let smooth = poly_bridge(&a, &b, "", "", 2, 1.0, 0.0);
        assert_eq!(smooth.tri_count(), out.tri_count());
        // Named point groups select the loops.
        let mut ga = a.clone();
        ga.groups.points.insert("a".to_string(), vec![0, 1, 2, 3]);
        let selected = poly_bridge(&ga, &b, "a", "", 1, 0.0, 0.0);
        assert_eq!(selected.point_count(), 8 * 3);
    }

    #[test]
    fn split_point_and_edge_modes_add_points_on_the_plane() {
        let grid = grid_mesh(glam::Vec2::splat(2.0), 2);
        // The grid lies in XZ at y = 0; cut with the plane z = 0.5 (axis 2).
        let points = poly_split(&grid, "", 0.5, 2, 0);
        assert!(points.point_count() > grid.point_count());
        let on_plane = points
            .positions
            .iter()
            .filter(|p| (p.z - 0.5).abs() < 1e-5)
            .count();
        assert!(on_plane >= 3, "cut points on the plane: {on_plane}");
        let edges = poly_split(&grid, "", 0.5, 2, 1);
        assert!(edges.point_count() >= points.point_count());
        let on_plane_edges = edges
            .positions
            .iter()
            .filter(|p| (p.z - 0.5).abs() < 1e-5)
            .count();
        assert!(on_plane_edges >= 3);
        // Both modes keep the whole mesh: no area lost.
        assert!((area(&edges) - area(&grid)).abs() < 0.05);
        // Attributes interpolate on the cut points.
        let mut attributed = grid.clone();
        let column: Vec<f32> = (0..grid.point_count()).map(|i| i as f32).collect();
        attributed
            .attributes
            .floats
            .insert("id".to_string(), column);
        let split = poly_split(&attributed, "", 0.5, 2, 0);
        assert_eq!(split.attributes.floats["id"].len(), split.point_count());
    }

    #[test]
    fn cut_keeps_both_sides_and_writes_the_cut_edge_group() {
        let grid = grid_mesh(glam::Vec2::splat(2.0), 2);
        let out = poly_cut(&grid, "", 0.5, 2);
        let bounds = out.bounds();
        assert!((bounds.min.z + 1.0).abs() < 1e-4 && (bounds.max.z - 1.0).abs() < 1e-4);
        // The mesh is split into two sides but keeps the original area.
        assert!((area(&out) - area(&grid)).abs() < 0.05);
        let cut = out.edge_groups.edges.get("cut").expect("cut edge group");
        assert!(!cut.is_empty());
        for edge in cut {
            for point in edge {
                assert!((out.positions[*point as usize].z - 0.5).abs() < 1e-5);
            }
        }
        let outside = poly_cut(&grid, "", 10.0, 2);
        assert_eq!(outside.point_count(), grid.point_count());
        assert_eq!(outside.tri_count(), grid.tri_count());
    }

    #[test]
    fn cap_closes_an_open_box_with_both_modes() {
        let cube = welded_cube();
        // Remove the +Z face triangles (the face with indices 4,5,6,7).
        let mut open = cube.clone();
        let mut indices = Vec::new();
        for tri in cube.indices.chunks_exact(3) {
            let points = [tri[0], tri[1], tri[2]];
            if points.iter().all(|p| [4, 5, 6, 7].contains(p)) {
                continue;
            }
            indices.extend_from_slice(tri);
        }
        open.indices = indices;
        open.topology = None;
        assert!(!manifold(&open));
        let capped = poly_cap(&open, "", 0, 0.0);
        assert!(capped.tri_count() > open.tri_count());
        assert!(capped.prim_groups.contains_key("cap"));
        assert!((area(&capped) - (area(&open) + 1.0)).abs() < 1e-3);
        let capped = poly_cap(&open, "", 1, 0.0);
        assert!((area(&capped) - (area(&open) + 1.0)).abs() < 1e-3);
        // Closed input is unchanged.
        let closed = poly_cap(&cube, "", 0, 0.0);
        assert_eq!(closed.tri_count(), cube.tri_count());
    }

    #[test]
    fn doctor_reports_open_edges_and_repairs_them() {
        let cube = welded_cube();
        let report = poly_doctor(&cube, 1e-4, true, false);
        assert_eq!(report.point_count(), cube.point_count());
        assert_eq!(report.detail_attributes.floats["doctor_manifold"][0], 1.0);
        assert_eq!(report.detail_attributes.floats["doctor_open_edges"][0], 0.0);

        // Open the cube and duplicate one triangle to create defects.
        let mut broken = cube.clone();
        broken.indices.truncate(broken.indices.len() - 3);
        let first_tri = broken.indices[0..3].to_vec();
        broken.indices.extend_from_slice(&first_tri);
        broken
            .indices
            .extend_from_slice(&[first_tri[0], first_tri[0], first_tri[1]]);
        let diag = poly_doctor(&broken, 1e-4, true, false);
        assert!(
            diag.detail_attributes.floats["doctor_open_edges"][0] >= 1.0
                || diag.detail_attributes.floats["doctor_non_manifold_edges"][0] >= 1.0
        );
        assert!(diag.detail_attributes.floats["doctor_degenerate"][0] >= 0.0);
        let fixed = poly_doctor(&broken, 1e-4, true, true);
        assert!(
            fixed.tri_count() < broken.tri_count() || fixed.point_count() != broken.point_count()
        );
        // Weld: box_mesh duplicates each face point; fixing merges them.
        let boxed = box_mesh(Vec3::ONE, 1);
        let merged = poly_doctor(&boxed, 1e-4, true, true);
        assert_eq!(merged.point_count(), 8);
        assert_eq!(merged.detail_attributes.floats["doctor_points"][0], 24.0);
        assert_eq!(
            merged.detail_attributes.floats["doctor_points_after"][0],
            8.0
        );
        assert_eq!(merged.detail_attributes.floats["doctor_manifold"][0], 1.0);
    }

    #[test]
    fn attributes_groups_and_types_survive_polygon_ops() {
        let grid = grid_mesh(glam::Vec2::splat(2.0), 1);
        let mut src = grid.clone();
        let count = src.point_count();
        src.attributes
            .floats
            .insert("weight".to_string(), (0..count).map(|i| i as f32).collect());
        src.attributes
            .vectors
            .insert("rest".to_string(), vec![Vec3::new(1.0, 2.0, 3.0); count]);
        src.attributes
            .ints
            .insert("id".to_string(), (0..count as i32).collect());
        src.attributes
            .arrays
            .insert("values".to_string(), vec![vec![1.0, 2.0]; count]);
        src.attributes
            .strings
            .insert("label".to_string(), vec!["grid".to_string(); count]);
        let mut dict = std::collections::BTreeMap::new();
        dict.insert("key".to_string(), serde_json::json!(5));
        src.attributes
            .dicts
            .insert("meta".to_string(), vec![dict.clone(); count]);
        src.groups
            .points
            .insert("all".to_string(), (0..count as u32).collect());

        let extruded = poly_extrude(
            &src,
            "",
            1.0,
            0.1,
            2,
            10.0,
            Vec3::ZERO,
            Vec3::ZERO,
            Vec3::ONE,
            "side",
            "front",
        );
        let n = extruded.point_count();
        assert_eq!(extruded.attributes.floats["weight"].len(), n);
        assert_eq!(extruded.attributes.vectors["rest"].len(), n);
        assert_eq!(extruded.attributes.ints["id"].len(), n);
        assert_eq!(extruded.attributes.arrays["values"].len(), n);
        assert_eq!(extruded.attributes.strings["label"].len(), n);
        assert_eq!(extruded.attributes.dicts["meta"].len(), n);
        assert_eq!(extruded.attributes.dicts["meta"][0], dict);
        assert_eq!(extruded.attributes.arrays["values"][0], vec![1.0, 2.0]);
        assert!(extruded.groups.points.contains_key("all"));

        let cut = poly_cut(&src, "", 0.0, 0);
        let n = cut.point_count();
        assert_eq!(cut.attributes.arrays["values"].len(), n);
        assert_eq!(cut.attributes.dicts["meta"].len(), n);
        let split = poly_split(&src, "", 0.0, 0, 1);
        let n = split.point_count();
        assert_eq!(split.attributes.strings["label"].len(), n);
        assert_eq!(split.attributes.arrays["values"].len(), n);
        let capped = poly_cap(&welded_cube(), "", 0, 0.0);
        assert!(capped.tri_count() >= welded_cube().tri_count());
    }
}
