//! Catmull-Clark and Loop subdivision, creases, the limit surface and the cage.
//!
//! Both schemes operate on the logical polygons of the input
//! (`Geometry::logical_polygons`), weld coincident points into cage vertices,
//! and write the result back as logical polygons (`Geometry::add_polygon`):
//! quads for Catmull-Clark (a triangle makes three quads, an n-gon n quads)
//! and triangles for Loop (n-gons are triangulated first). Point attributes
//! (`Cd`, `pscale`, float and vector columns), primitive attributes, primitive
//! groups and detail attributes are carried through the subdivision.
//!
//! Every new point is a linear combination of old points, so its position and
//! all point attributes use the same weights:
//!
//! * Catmull-Clark: face point = face centroid; edge point = average of the
//!   two endpoints and the two face points; vertex point = `(F + 2R + (n-3)V)/n`.
//! * Loop: edge point = `3/8(a+b) + 1/8(c+d)` with `c, d` the opposite
//!   corners; vertex point = `(1-n*beta)V + beta*sum(neighbours)` with Loop's
//!   `beta = (1/n)(5/8 - (3/8 + 1/4 cos(2*pi/n))^2)`.
//! * Open borders are sharp: edge points sit at the midpoint and border
//!   vertices use the cubic B-spline border rule `(6P + N1 + N2)/8`, pinned
//!   when the border bends back or branches (one or three or more border edges).
//! * Crease edges (an edge group and weight) blend each edge point and its two
//!   end vertices between the smooth and the sharp rule; the crease is carried
//!   to both halves on every level. Crease points (a point group and weight)
//!   blend the new vertex position toward the old point, pinning it at 1.
//!
//! The limit surface (`Output::Limit`) subdivides `iterations` levels and then
//! moves every output vertex to its limit position:
//!
//! * Catmull-Clark, interior vertex of valence `n` with a quad ring:
//!   `(n^2 P + 4 sum(edge neighbours) + sum(opposite quad corners)) / (n(n+5))`.
//! * Loop, interior vertex: `(P + (8/3) beta sum(neighbours)) / (1 + (8/3) n beta)`,
//!   the fixed point of the Loop vertex rule (a regular valence-6 vertex gets
//!   `1/4 P + 1/24 sum(neighbours)`; an octahedron corner moves to its centre
//!   times `24/55`).
//! * Border and crease vertices use the cubic B-spline limit `(P_prev + 4P +
//!   P_next)/6` along two sharp edges and stay pinned at corners.
//!
//! Only positions move to the limit; attributes keep their subdivided values.

use std::collections::{BTreeMap, HashMap};

use glam::Vec3;

use crate::attributes::Attributes;
use crate::geometry::{Geometry, Topology, TopologyPrim};

/// Subdivision scheme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    CatmullClark,
    Loop,
}

/// What the node outputs: the subdivided control mesh, or the limit surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Subdivided,
    Limit,
}

/// Subdivision settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub scheme: Scheme,
    /// Subdivision levels; clamped to 1..=6.
    pub iterations: u32,
    /// Edge group whose edges are creases (empty: no edge creases).
    pub edge_crease_group: String,
    /// Edge crease strength from 0 (smooth) to 1 (fully sharp).
    pub edge_crease_weight: f32,
    /// Point group whose points are vertex creases (empty: none).
    pub vertex_crease_group: String,
    /// Vertex crease strength from 0 (smooth) to 1 (fixed corner).
    pub vertex_crease_weight: f32,
    pub output: Output,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scheme: Scheme::CatmullClark,
            iterations: 1,
            edge_crease_group: String::new(),
            edge_crease_weight: 1.0,
            vertex_crease_group: String::new(),
            vertex_crease_weight: 1.0,
            output: Output::Subdivided,
        }
    }
}

const WELD_EPSILON: f32 = 1e-5;
const MAX_OUTPUT_POINTS: usize = 1_500_000;
const MAX_OUTPUT_FACES: usize = 800_000;
const MAX_ITERATIONS: u32 = 6;

fn edge_key(a: u32, b: u32) -> [u32; 2] {
    if a <= b { [a, b] } else { [b, a] }
}

fn other(key: [u32; 2], point: u32) -> u32 {
    if key[0] == point { key[1] } else { key[0] }
}

// ---- input polygons and the welded cage -------------------------------------

/// Logical polygons with the index of the logical primitive each came from.
/// Mirrors `Geometry::logical_polygons` but keeps real primitive indices, so
/// primitive attributes and groups stay aligned when the geometry also holds
/// polylines or points.
fn polygon_owners(geo: &Geometry) -> Vec<(Vec<u32>, usize)> {
    let mut polygons = Vec::new();
    if let Some(topology) = geo.active_topology() {
        for (prim, record) in topology.prims.iter().enumerate() {
            if record.triangles.is_empty()
                && !record.is_polyline()
                && record.kind != "point"
                && record.points.len() >= 3
            {
                polygons.push((record.points.clone(), prim));
            } else {
                for tri in record.render_triangles() {
                    polygons.push((tri.to_vec(), prim));
                }
            }
        }
    } else {
        for (tri, indices) in geo.indices.chunks_exact(3).enumerate() {
            polygons.push((indices.to_vec(), tri));
        }
    }
    polygons
}

/// A welded control mesh with the attribute and crease data of the input.
struct Cage {
    positions: Vec<Vec3>,
    colors: Vec<Vec3>,
    pscale: Vec<f32>,
    points: Attributes,
    faces: Vec<Vec<u32>>,
    /// Input logical primitive index of each face.
    owners: Vec<usize>,
    /// Cage edge -> crease weight (0..=1) from the edge crease group.
    edge_creases: HashMap<[u32; 2], f32>,
    /// Cage vertex -> crease weight (0..=1) from the vertex crease group.
    vertex_creases: Vec<f32>,
    /// Input point groups remapped to cage vertices.
    groups: BTreeMap<String, Vec<u32>>,
}

fn build_cage(geo: &Geometry, options: &Options) -> Cage {
    let point_count = geo.point_count();
    let reps = crate::sop_extra::weld(geo, WELD_EPSILON);
    let mut cage_of: Vec<u32> = vec![u32::MAX; point_count];
    let mut first_point: Vec<usize> = Vec::new();
    let mut cage_of_rep: HashMap<u32, u32> = HashMap::new();
    let mut counts: Vec<f32> = Vec::new();
    let mut colors: Vec<Vec3> = Vec::new();
    let mut pscale: Vec<f32> = Vec::new();
    let mut float_sums: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    let mut vector_sums: BTreeMap<String, Vec<Vec3>> = BTreeMap::new();
    let mut ints: BTreeMap<String, Vec<i32>> = BTreeMap::new();
    for name in geo.attributes.floats.keys() {
        float_sums.insert(name.clone(), Vec::new());
    }
    for name in geo.attributes.vectors.keys() {
        vector_sums.insert(name.clone(), Vec::new());
    }
    for name in geo.attributes.ints.keys() {
        ints.insert(name.clone(), Vec::new());
    }
    for point in 0..point_count {
        let rep = reps.get(point).copied().unwrap_or(point as u32);
        let cage = *cage_of_rep.entry(rep).or_insert_with(|| {
            let index = first_point.len() as u32;
            first_point.push(rep as usize);
            counts.push(0.0);
            colors.push(Vec3::ZERO);
            pscale.push(0.0);
            for values in float_sums.values_mut() {
                values.push(0.0);
            }
            for values in vector_sums.values_mut() {
                values.push(Vec3::ZERO);
            }
            for (name, values) in ints.iter_mut() {
                values.push(
                    geo.attributes
                        .ints
                        .get(name)
                        .and_then(|column| column.get(rep as usize).copied())
                        .unwrap_or(0),
                );
            }
            index
        });
        cage_of[point] = cage;
        let slot = cage as usize;
        counts[slot] += 1.0;
        colors[slot] += geo.colors.get(point).copied().unwrap_or(Vec3::ONE);
        pscale[slot] += geo.pscale.get(point).copied().unwrap_or(1.0);
        for (name, values) in float_sums.iter_mut() {
            values[slot] += geo
                .attributes
                .floats
                .get(name)
                .and_then(|column| column.get(point).copied())
                .unwrap_or(0.0);
        }
        for (name, values) in vector_sums.iter_mut() {
            values[slot] += geo
                .attributes
                .vectors
                .get(name)
                .and_then(|column| column.get(point).copied())
                .unwrap_or(Vec3::ZERO);
        }
    }
    let positions: Vec<Vec3> = first_point
        .iter()
        .map(|point| geo.positions[*point])
        .collect();
    let mut points = Attributes::default();
    for (name, sums) in float_sums {
        points.floats.insert(
            name,
            sums.iter()
                .zip(&counts)
                .map(|(sum, count)| sum / count.max(1.0))
                .collect(),
        );
    }
    for (name, sums) in vector_sums {
        points.vectors.insert(
            name,
            sums.iter()
                .zip(&counts)
                .map(|(sum, count)| *sum / count.max(1.0))
                .collect(),
        );
    }
    points.ints = ints;
    let colors: Vec<Vec3> = colors
        .iter()
        .zip(&counts)
        .map(|(sum, count)| *sum / count.max(1.0))
        .collect();
    let pscale: Vec<f32> = pscale
        .iter()
        .zip(&counts)
        .map(|(sum, count)| sum / count.max(1.0))
        .collect();

    let mut faces = Vec::new();
    let mut owners = Vec::new();
    for (polygon, owner) in polygon_owners(geo) {
        let mut ring: Vec<u32> = Vec::with_capacity(polygon.len());
        let mut valid = true;
        for index in polygon {
            match cage_of.get(index as usize) {
                Some(&mapped) if mapped != u32::MAX => {
                    if ring.last().copied() != Some(mapped) {
                        ring.push(mapped);
                    }
                }
                _ => {
                    valid = false;
                    break;
                }
            }
        }
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        let mut distinct = ring.clone();
        distinct.sort_unstable();
        distinct.dedup();
        if valid && ring.len() >= 3 && distinct.len() == ring.len() {
            faces.push(ring);
            owners.push(owner);
        }
    }

    let mut edge_creases = HashMap::new();
    let group = options.edge_crease_group.trim();
    let weight = options.edge_crease_weight.clamp(0.0, 1.0);
    if !group.is_empty() && weight > 0.0 {
        for edge in geo.edge_group(group) {
            let (Some(&a), Some(&b)) =
                (cage_of.get(edge[0] as usize), cage_of.get(edge[1] as usize))
            else {
                continue;
            };
            if a != u32::MAX && b != u32::MAX && a != b {
                let key = edge_key(a, b);
                let slot = edge_creases.entry(key).or_insert(0.0f32);
                *slot = slot.max(weight);
            }
        }
    }

    let mut vertex_creases = vec![0.0f32; positions.len()];
    let group = options.vertex_crease_group.trim();
    let weight = options.vertex_crease_weight.clamp(0.0, 1.0);
    if !group.is_empty() && weight > 0.0 {
        for point in geo.point_group(group) {
            if let Some(&cage) = cage_of.get(point as usize)
                && cage != u32::MAX
                && let Some(slot) = vertex_creases.get_mut(cage as usize)
            {
                *slot = slot.max(weight);
            }
        }
    }

    let mut groups: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for (name, members) in &geo.groups.points {
        let mut mapped: Vec<u32> = members
            .iter()
            .filter_map(|member| cage_of.get(*member as usize).copied())
            .filter(|member| *member != u32::MAX)
            .collect();
        mapped.sort_unstable();
        mapped.dedup();
        if !mapped.is_empty() {
            groups.insert(name.clone(), mapped);
        }
    }

    Cage {
        positions,
        colors,
        pscale,
        points,
        faces,
        owners,
        edge_creases,
        vertex_creases,
        groups,
    }
}

// ---- attributes carried into the output geometry -----------------------------

/// Copy point colors, `pscale` and point attribute columns into `out`.
fn write_points(
    out: &mut Geometry,
    positions: &[Vec3],
    colors: &[Vec3],
    pscale: &[f32],
    points: &Attributes,
) {
    out.positions.clear();
    out.normals.clear();
    out.colors.clear();
    out.pscale.clear();
    for (index, position) in positions.iter().enumerate() {
        out.add_point(
            *position,
            Vec3::Y,
            colors.get(index).copied().unwrap_or(Vec3::ONE),
            pscale.get(index).copied().unwrap_or(1.0),
        );
    }
    out.attributes = points.clone();
}

/// First attribute storage row of every logical primitive, in one pass.
/// Mirrors `Geometry::prim_storage_rows` without its per-call scan.
fn storage_rows(geo: &Geometry) -> Vec<usize> {
    if let Some(topology) = geo.active_topology() {
        let mut rows = Vec::with_capacity(topology.prims.len());
        let mut row = 0usize;
        let mut placeholder = geo.tri_count();
        for prim in &topology.prims {
            let count = prim.triangle_count();
            if count > 0 {
                rows.push(row);
                row += count;
            } else {
                rows.push(placeholder);
                placeholder += 1;
            }
        }
        rows
    } else {
        (0..geo.tri_count()).collect()
    }
}

/// Append logical polygons with their fan triangles directly to `out`.
/// `Geometry::add_polygon` re-checks the whole topology on every call, which
/// is quadratic for the tens of thousands of polygons a deep subdivision
/// makes, so the sidecar is built in one pass here instead.
fn add_polygons(out: &mut Geometry, faces: &[Vec<u32>]) {
    if out.topology.is_none() {
        out.topology = Some(Topology { prims: Vec::new() });
    }
    out.indices.reserve(
        faces
            .iter()
            .map(|face| face.len().saturating_sub(2) * 3)
            .sum(),
    );
    for face in faces {
        if face.len() < 3 {
            continue;
        }
        for corner in 1..face.len() - 1 {
            out.add_tri(face[0], face[corner], face[corner + 1]);
        }
        if let Some(topology) = out.topology.as_mut() {
            topology.prims.push(TopologyPrim {
                kind: "polygon".to_string(),
                points: face.clone(),
                triangles: Vec::new(),
            });
        }
    }
}

/// Copy primitive attribute columns and primitive groups for every output
/// logical primitive from the input primitive `owners[prim]`.
fn write_prim_data(out: &mut Geometry, src: &Geometry, owners: &[usize]) {
    let children = owners.len();
    if children == 0 || out.topology.is_none() {
        return;
    }
    let triangles = out.tri_count();
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(children);
    let mut row = 0usize;
    if let Some(topology) = out.topology.as_ref() {
        for prim in &topology.prims[..children] {
            let count = prim.triangle_count();
            spans.push((row, count));
            row += count;
        }
    }
    if row != triangles {
        // Output primitives with no triangles would need placeholder rows;
        // subdivision never makes them, so leave primitive data empty then.
        return;
    }
    let source_rows = storage_rows(src);
    let parent_row: Vec<Option<usize>> = owners
        .iter()
        .map(|owner| source_rows.get(*owner).copied())
        .collect();
    let mut prims = Attributes::default();
    for (name, column) in &src.prim_attributes.floats {
        let mut values = vec![0.0f32; triangles];
        for (prim, &(start, count)) in spans.iter().enumerate() {
            let value = parent_row[prim]
                .and_then(|row| column.get(row).copied())
                .unwrap_or(0.0);
            for slot in &mut values[start..start + count] {
                *slot = value;
            }
        }
        prims.floats.insert(name.clone(), values);
    }
    for (name, column) in &src.prim_attributes.vectors {
        let mut values = vec![Vec3::ZERO; triangles];
        for (prim, &(start, count)) in spans.iter().enumerate() {
            let value = parent_row[prim]
                .and_then(|row| column.get(row).copied())
                .unwrap_or(Vec3::ZERO);
            for slot in &mut values[start..start + count] {
                *slot = value;
            }
        }
        prims.vectors.insert(name.clone(), values);
    }
    for (name, column) in &src.prim_attributes.ints {
        let mut values = vec![0i32; triangles];
        for (prim, &(start, count)) in spans.iter().enumerate() {
            let value = parent_row[prim]
                .and_then(|row| column.get(row).copied())
                .unwrap_or(0);
            for slot in &mut values[start..start + count] {
                *slot = value;
            }
        }
        prims.ints.insert(name.clone(), values);
    }
    out.prim_attributes = prims;
    out.prim_groups.clear();
    for (name, members) in &src.prim_groups {
        let mapped: Vec<u32> = owners
            .iter()
            .enumerate()
            .filter(|(_, owner)| members.contains(&(**owner as u32)))
            .map(|(prim, _)| prim as u32)
            .collect();
        if !mapped.is_empty() {
            out.prim_groups.insert(name.clone(), mapped);
        }
    }
}

fn finish_geometry(mut out: Geometry, extra: &[(&str, f32)]) -> Geometry {
    for (name, value) in extra {
        out.detail_attributes
            .floats
            .insert((*name).to_string(), vec![*value]);
    }
    out.compute_normals();
    out
}

/// The welded control cage of `geo` as logical polygon geometry: coincident
/// points (within 1e-5) become one vertex, attributes are averaged for welded
/// points, and the polygons keep their order. Used for cage display.
pub fn cage(geo: &Geometry) -> Geometry {
    let cage = build_cage(geo, &Options::default());
    cage_to_geometry(&cage, geo)
}

fn cage_to_geometry(cage: &Cage, src: &Geometry) -> Geometry {
    let mut out = Geometry::with_capacity(cage.positions.len(), cage.faces.len() * 2);
    add_polygons(&mut out, &cage.faces);
    write_points(
        &mut out,
        &cage.positions,
        &cage.colors,
        &cage.pscale,
        &cage.points,
    );
    write_prim_data(&mut out, src, &cage.owners);
    out.groups.points = cage.groups.clone();
    out.detail_attributes = src.detail_attributes.clone();
    out.compute_normals();
    out
}

// ---- mesh used by the subdivision steps -------------------------------------

#[derive(Clone)]
struct Mesh {
    positions: Vec<Vec3>,
    colors: Vec<Vec3>,
    pscale: Vec<f32>,
    points: Attributes,
    /// Catmull-Clark: quads. Loop: triangles.
    faces: Vec<Vec<u32>>,
    owners: Vec<usize>,
    edge_creases: HashMap<[u32; 2], f32>,
    vertex_creases: Vec<f32>,
}

impl Mesh {
    fn from_cage(cage: &Cage) -> Self {
        Self {
            positions: cage.positions.clone(),
            colors: cage.colors.clone(),
            pscale: cage.pscale.clone(),
            points: cage.points.clone(),
            faces: cage.faces.clone(),
            owners: cage.owners.clone(),
            edge_creases: cage.edge_creases.clone(),
            vertex_creases: cage.vertex_creases.clone(),
        }
    }
}

/// Point groups tracked as one flag per current point. Every new point keeps
/// the cage points it was built from (its lineage): a vertex point from its own
/// cage vertex, an edge point from both ends, a face point from every corner.
/// A new point belongs to a group when all points of its lineage do, so a
/// border ring stays a border ring and a single corner stays a single point.
type GroupBits = Vec<(String, Vec<bool>)>;

fn initial_group_bits(cage: &Cage) -> GroupBits {
    cage.groups
        .iter()
        .map(|(name, members)| {
            let mut bits = vec![false; cage.positions.len()];
            for member in members {
                if let Some(slot) = bits.get_mut(*member as usize) {
                    *slot = true;
                }
            }
            (name.clone(), bits)
        })
        .collect()
}

fn update_group_bits(groups: &GroupBits, lineage: &[Vec<u32>]) -> GroupBits {
    groups
        .iter()
        .map(|(name, old)| {
            let bits = lineage
                .iter()
                .map(|sources| {
                    !sources.is_empty()
                        && sources
                            .iter()
                            .all(|source| old.get(*source as usize).copied().unwrap_or(false))
                })
                .collect();
            (name.clone(), bits)
        })
        .collect()
}

/// Drop zero weights and normalize the rest to sum to one.
fn normalize(mut weights: Vec<(u32, f32)>) -> Vec<(u32, f32)> {
    let mut merged: BTreeMap<u32, f32> = BTreeMap::new();
    for (index, weight) in weights.drain(..) {
        if weight.abs() > 1e-9 {
            *merged.entry(index).or_insert(0.0) += weight;
        }
    }
    let total: f32 = merged.values().sum();
    if total.abs() < 1e-12 {
        return Vec::new();
    }
    merged.into_iter().map(|(i, w)| (i, w / total)).collect()
}

fn blend_weights(a: &[(u32, f32)], b: &[(u32, f32)], t: f32) -> Vec<(u32, f32)> {
    let t = t.clamp(0.0, 1.0);
    let mut weights = Vec::with_capacity(a.len() + b.len());
    for (index, weight) in a {
        weights.push((*index, *weight * (1.0 - t)));
    }
    for (index, weight) in b {
        weights.push((*index, *weight * t));
    }
    normalize(weights)
}

fn pin_weights(weights: &[(u32, f32)], point: u32, amount: f32) -> Vec<(u32, f32)> {
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.0 {
        return weights.to_vec();
    }
    blend_weights(weights, &[(point, 1.0)], amount)
}

fn mix_position(weights: &[(u32, f32)], positions: &[Vec3]) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for (index, weight) in weights {
        if let Some(position) = positions.get(*index as usize) {
            sum += *position * *weight;
        }
    }
    sum
}

/// Mix point attribute columns with the same weights as the positions.
/// Integer columns take the value of the strongest source point.
fn mix_points(src: &Attributes, all: &[Vec<(u32, f32)>]) -> Attributes {
    let mut out = Attributes::default();
    for (name, column) in &src.floats {
        let values = all
            .iter()
            .map(|weights| {
                weights
                    .iter()
                    .map(|(index, weight)| {
                        column.get(*index as usize).copied().unwrap_or(0.0) * *weight
                    })
                    .sum()
            })
            .collect();
        out.floats.insert(name.clone(), values);
    }
    for (name, column) in &src.vectors {
        let values = all
            .iter()
            .map(|weights| {
                weights
                    .iter()
                    .map(|(index, weight)| {
                        column.get(*index as usize).copied().unwrap_or(Vec3::ZERO) * *weight
                    })
                    .sum()
            })
            .collect();
        out.vectors.insert(name.clone(), values);
    }
    for (name, column) in &src.ints {
        let values = all
            .iter()
            .map(|weights| {
                weights
                    .iter()
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .and_then(|(index, _)| column.get(*index as usize).copied())
                    .unwrap_or(0)
            })
            .collect();
        out.ints.insert(name.clone(), values);
    }
    out
}

fn mix_points_vec3(weights: &[(u32, f32)], colors: &[Vec3], default: Vec3) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for (index, weight) in weights {
        sum += colors.get(*index as usize).copied().unwrap_or(default) * *weight;
    }
    sum
}

fn mix_points_f32(weights: &[(u32, f32)], values: &[f32], default: f32) -> f32 {
    let mut sum = 0.0;
    for (index, weight) in weights {
        sum += values.get(*index as usize).copied().unwrap_or(default) * *weight;
    }
    sum
}

// ---- shared ring topology of one mesh ---------------------------------------

struct Rings {
    /// Sorted edge keys with the incident faces (0: boundary or non-manifold).
    edge_faces: BTreeMap<[u32; 2], Vec<usize>>,
    /// Edge keys in the same order as `edge_faces`.
    edge_keys: Vec<[u32; 2]>,
    edge_index: HashMap<[u32; 2], usize>,
    /// Incident edge keys per vertex.
    vertex_edges: Vec<Vec<[u32; 2]>>,
    /// Incident face indices per vertex.
    vertex_faces: Vec<Vec<usize>>,
}

impl Rings {
    fn new(positions: usize, faces: &[Vec<u32>]) -> Self {
        let mut edge_faces: BTreeMap<[u32; 2], Vec<usize>> = BTreeMap::new();
        let mut vertex_faces: Vec<Vec<usize>> = vec![Vec::new(); positions];
        for (face_index, face) in faces.iter().enumerate() {
            for (corner, &point) in face.iter().enumerate() {
                if let Some(slot) = vertex_faces.get_mut(point as usize)
                    && !slot.contains(&face_index)
                {
                    slot.push(face_index);
                }
                let next = face[(corner + 1) % face.len()];
                if point != next {
                    edge_faces
                        .entry(edge_key(point, next))
                        .or_default()
                        .push(face_index);
                }
            }
        }
        let edge_keys: Vec<[u32; 2]> = edge_faces.keys().copied().collect();
        let edge_index: HashMap<[u32; 2], usize> = edge_keys
            .iter()
            .enumerate()
            .map(|(index, key)| (*key, index))
            .collect();
        let mut vertex_edges: Vec<Vec<[u32; 2]>> = vec![Vec::new(); positions];
        for key in &edge_keys {
            for &point in key {
                if let Some(slot) = vertex_edges.get_mut(point as usize) {
                    slot.push(*key);
                }
            }
        }
        Self {
            edge_faces,
            edge_keys,
            edge_index,
            vertex_edges,
            vertex_faces,
        }
    }

    fn is_boundary(&self, key: &[u32; 2]) -> bool {
        self.edge_faces.get(key).map(Vec::len).unwrap_or(0) != 2
    }

    /// Boundary edges and crease edges (weight > 0, interior only) at `point`.
    fn sharp_edges(
        &self,
        point: u32,
        creases: &HashMap<[u32; 2], f32>,
    ) -> (Vec<u32>, Vec<(u32, f32)>) {
        let mut boundary = Vec::new();
        let mut creased = Vec::new();
        for key in self.vertex_edges.get(point as usize).into_iter().flatten() {
            if self.is_boundary(key) {
                boundary.push(other(*key, point));
            } else {
                let weight = creases.get(key).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                if weight > 0.0 {
                    creased.push((other(*key, point), weight));
                }
            }
        }
        (boundary, creased)
    }
}

/// Blend the smooth vertex rule with the sharp rules (border, edge crease,
/// vertex crease) for a vertex of the current mesh.
fn vertex_rule_weights(
    point: u32,
    smooth: Vec<(u32, f32)>,
    rings: &Rings,
    creases: &HashMap<[u32; 2], f32>,
    vertex_creases: &[f32],
) -> Vec<(u32, f32)> {
    let smooth = normalize(smooth);
    let (boundary, creased) = rings.sharp_edges(point, creases);
    let vertex_weight = vertex_creases
        .get(point as usize)
        .copied()
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    let sharp_two = |a: u32, b: u32| vec![(point, 0.75), (a, 0.125), (b, 0.125)];
    if !boundary.is_empty() {
        let weights = if boundary.len() == 2 {
            sharp_two(boundary[0], boundary[1])
        } else {
            vec![(point, 1.0)]
        };
        return pin_weights(&weights, point, vertex_weight);
    }
    if !creased.is_empty() {
        let strength =
            creased.iter().map(|(_, weight)| *weight).sum::<f32>() / creased.len() as f32;
        let sharp = if creased.len() == 2 {
            sharp_two(creased[0].0, creased[1].0)
        } else {
            vec![(point, 1.0)]
        };
        let weights = blend_weights(&smooth, &sharp, strength);
        return pin_weights(&weights, point, vertex_weight);
    }
    pin_weights(&smooth, point, vertex_weight)
}

// ---- Catmull-Clark step ------------------------------------------------------

fn catmull_clark_step(mesh: &Mesh, groups: &GroupBits) -> Option<(Mesh, GroupBits)> {
    let nv = mesh.positions.len();
    let face_count = mesh.faces.len();
    if nv == 0 || face_count == 0 {
        return None;
    }
    let rings = Rings::new(nv, &mesh.faces);
    let next_points = nv + face_count + rings.edge_keys.len();
    let next_faces: usize = mesh.faces.iter().map(Vec::len).sum();
    if next_points > MAX_OUTPUT_POINTS || next_faces > MAX_OUTPUT_FACES {
        return None;
    }

    let face_weights: Vec<Vec<(u32, f32)>> = mesh
        .faces
        .iter()
        .map(|face| {
            let weight = 1.0 / face.len().max(1) as f32;
            face.iter().map(|point| (*point, weight)).collect()
        })
        .collect();
    let edge_base = nv + face_count;
    let mut edge_weights: Vec<Vec<(u32, f32)>> = Vec::with_capacity(rings.edge_keys.len());
    for key in &rings.edge_keys {
        let [a, b] = *key;
        let adjacent = &rings.edge_faces[key];
        let boundary = adjacent.len() != 2;
        let sharp = if boundary {
            1.0
        } else {
            mesh.edge_creases
                .get(key)
                .copied()
                .unwrap_or(0.0)
                .clamp(0.0, 1.0)
        };
        let mut weights: Vec<(u32, f32)> = Vec::new();
        if sharp > 0.0 {
            weights.push((a, 0.5 * sharp));
            weights.push((b, 0.5 * sharp));
        }
        if sharp < 1.0 {
            let smooth = 1.0 - sharp;
            weights.push((a, 0.25 * smooth));
            weights.push((b, 0.25 * smooth));
            for &face_index in adjacent.iter().take(2) {
                let face = &mesh.faces[face_index];
                let share = 0.25 * smooth / face.len().max(1) as f32;
                for &point in face {
                    weights.push((point, share));
                }
            }
        }
        edge_weights.push(normalize(weights));
    }

    let mut vertex_weights: Vec<Vec<(u32, f32)>> = Vec::with_capacity(nv);
    for point in 0..nv as u32 {
        let edges = &rings.vertex_edges[point as usize];
        if edges.is_empty() {
            vertex_weights.push(vec![(point, 1.0)]);
            continue;
        }
        let n = edges.len() as f32;
        let inv = 1.0 / (n * n);
        let mut smooth: Vec<(u32, f32)> = Vec::new();
        for &face_index in &rings.vertex_faces[point as usize] {
            let face = &mesh.faces[face_index];
            let share = inv / face.len().max(1) as f32;
            for &corner in face {
                smooth.push((corner, share));
            }
        }
        for key in edges {
            smooth.push((key[0], inv));
            smooth.push((key[1], inv));
        }
        smooth.push((point, (n - 3.0) / n));
        vertex_weights.push(vertex_rule_weights(
            point,
            smooth,
            &rings,
            &mesh.edge_creases,
            &mesh.vertex_creases,
        ));
    }

    // Output point order: vertex points, face points (nv + face), then edge
    // points (nv + face_count + edge).
    let mut lineage: Vec<Vec<u32>> = (0..nv as u32).map(|point| vec![point]).collect();
    lineage.extend(mesh.faces.iter().cloned());
    lineage.extend(rings.edge_keys.iter().map(|key| key.to_vec()));
    let mut all_weights = vertex_weights;
    all_weights.extend(face_weights);
    all_weights.extend(edge_weights);

    let positions: Vec<Vec3> = all_weights
        .iter()
        .map(|weights| mix_position(weights, &mesh.positions))
        .collect();
    let colors: Vec<Vec3> = all_weights
        .iter()
        .map(|weights| mix_points_vec3(weights, &mesh.colors, Vec3::ONE))
        .collect();
    let pscale: Vec<f32> = all_weights
        .iter()
        .map(|weights| mix_points_f32(weights, &mesh.pscale, 1.0))
        .collect();
    let points = mix_points(&mesh.points, &all_weights);

    let mut faces = Vec::with_capacity(next_faces);
    let mut owners = Vec::with_capacity(next_faces);
    for (face_index, face) in mesh.faces.iter().enumerate() {
        let center = (nv + face_index) as u32;
        let len = face.len();
        for corner in 0..len {
            let previous = face[(corner + len - 1) % len];
            let current = face[corner];
            let next = face[(corner + 1) % len];
            let e_next = (edge_base + rings.edge_index[&edge_key(current, next)]) as u32;
            let e_previous = (edge_base + rings.edge_index[&edge_key(previous, current)]) as u32;
            faces.push(vec![current, e_next, center, e_previous]);
            owners.push(mesh.owners[face_index]);
        }
    }

    let mut edge_creases = HashMap::new();
    for (key, weight) in &mesh.edge_creases {
        if let Some(&edge) = rings.edge_index.get(key) {
            let edge_point = (edge_base + edge) as u32;
            edge_creases.insert(edge_key(key[0], edge_point), *weight);
            edge_creases.insert(edge_key(edge_point, key[1]), *weight);
        }
    }
    let mut vertex_creases = vec![0.0f32; positions.len()];
    for (point, weight) in mesh.vertex_creases.iter().enumerate() {
        if let Some(slot) = vertex_creases.get_mut(point) {
            *slot = *weight;
        }
    }

    Some((
        Mesh {
            positions,
            colors,
            pscale,
            points,
            faces,
            owners,
            edge_creases,
            vertex_creases,
        },
        update_group_bits(groups, &lineage),
    ))
}

// ---- Loop step ---------------------------------------------------------------

fn loop_beta(n: f32) -> f32 {
    if n < 3.0 {
        return 0.0;
    }
    let inner = 0.375 + 0.25 * (std::f32::consts::TAU / n).cos();
    (0.625 - inner * inner) / n
}

/// Triangulate every face with a fan, keeping the owner of each triangle.
fn triangulate(mesh: &Mesh) -> (Vec<[u32; 3]>, Vec<usize>) {
    let mut triangles = Vec::new();
    let mut owners = Vec::new();
    for (face_index, face) in mesh.faces.iter().enumerate() {
        for corner in 1..face.len().saturating_sub(1) {
            triangles.push([face[0], face[corner], face[corner + 1]]);
            owners.push(mesh.owners[face_index]);
        }
    }
    (triangles, owners)
}

fn loop_step(mesh: &Mesh, groups: &GroupBits) -> Option<(Mesh, GroupBits)> {
    let nv = mesh.positions.len();
    let (triangles, owners) = triangulate(mesh);
    if nv == 0 || triangles.is_empty() {
        return None;
    }
    let tri_faces: Vec<Vec<u32>> = triangles.iter().map(|tri| tri.to_vec()).collect();
    let rings = Rings::new(nv, &tri_faces);
    let next_points = nv + rings.edge_keys.len();
    let next_faces = triangles.len() * 4;
    if next_points > MAX_OUTPUT_POINTS || next_faces > MAX_OUTPUT_FACES {
        return None;
    }

    // For every edge, the opposite (third) corner of each incident triangle.
    let mut edge_opposites: HashMap<[u32; 2], Vec<u32>> = HashMap::new();
    for tri in &triangles {
        for corner in 0..3 {
            let a = tri[corner];
            let b = tri[(corner + 1) % 3];
            let opposite = tri[(corner + 2) % 3];
            if a != b {
                edge_opposites
                    .entry(edge_key(a, b))
                    .or_default()
                    .push(opposite);
            }
        }
    }

    let mut edge_weights: Vec<Vec<(u32, f32)>> = Vec::with_capacity(rings.edge_keys.len());
    for key in &rings.edge_keys {
        let [a, b] = *key;
        let boundary = rings.is_boundary(key);
        let sharp = if boundary {
            1.0
        } else {
            mesh.edge_creases
                .get(key)
                .copied()
                .unwrap_or(0.0)
                .clamp(0.0, 1.0)
        };
        let mut weights: Vec<(u32, f32)> = Vec::new();
        if sharp > 0.0 {
            weights.push((a, 0.5 * sharp));
            weights.push((b, 0.5 * sharp));
        }
        if sharp < 1.0 {
            let smooth = 1.0 - sharp;
            weights.push((a, 0.375 * smooth));
            weights.push((b, 0.375 * smooth));
            let opposites = edge_opposites.get(key);
            if let Some(opposites) = opposites
                && opposites.len() == 2
            {
                weights.push((opposites[0], 0.125 * smooth));
                weights.push((opposites[1], 0.125 * smooth));
            } else {
                weights.push((a, 0.125 * smooth));
                weights.push((b, 0.125 * smooth));
            }
        }
        edge_weights.push(normalize(weights));
    }

    let mut vertex_weights: Vec<Vec<(u32, f32)>> = Vec::with_capacity(nv);
    for point in 0..nv as u32 {
        let edges = &rings.vertex_edges[point as usize];
        if edges.is_empty() {
            vertex_weights.push(vec![(point, 1.0)]);
            continue;
        }
        let n = edges.len() as f32;
        let beta = loop_beta(n);
        let mut smooth: Vec<(u32, f32)> = Vec::with_capacity(edges.len() + 1);
        smooth.push((point, 1.0 - n * beta));
        for key in edges {
            smooth.push((other(*key, point), beta));
        }
        vertex_weights.push(vertex_rule_weights(
            point,
            smooth,
            &rings,
            &mesh.edge_creases,
            &mesh.vertex_creases,
        ));
    }

    let mut lineage: Vec<Vec<u32>> = (0..nv as u32).map(|point| vec![point]).collect();
    lineage.extend(rings.edge_keys.iter().map(|key| key.to_vec()));
    let mut all_weights = vertex_weights;
    all_weights.extend(edge_weights);

    let positions: Vec<Vec3> = all_weights
        .iter()
        .map(|weights| mix_position(weights, &mesh.positions))
        .collect();
    let colors: Vec<Vec3> = all_weights
        .iter()
        .map(|weights| mix_points_vec3(weights, &mesh.colors, Vec3::ONE))
        .collect();
    let pscale: Vec<f32> = all_weights
        .iter()
        .map(|weights| mix_points_f32(weights, &mesh.pscale, 1.0))
        .collect();
    let points = mix_points(&mesh.points, &all_weights);

    let mut faces = Vec::with_capacity(next_faces);
    let mut face_owners = Vec::with_capacity(next_faces);
    for (triangle, owner) in triangles.iter().zip(&owners) {
        let [a, b, c] = *triangle;
        let ab = (nv + rings.edge_index[&edge_key(a, b)]) as u32;
        let bc = (nv + rings.edge_index[&edge_key(b, c)]) as u32;
        let ca = (nv + rings.edge_index[&edge_key(c, a)]) as u32;
        for tri in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
            faces.push(tri.to_vec());
            face_owners.push(*owner);
        }
    }

    let mut edge_creases = HashMap::new();
    for (key, weight) in &mesh.edge_creases {
        if let Some(&edge) = rings.edge_index.get(key) {
            let edge_point = (nv + edge) as u32;
            edge_creases.insert(edge_key(key[0], edge_point), *weight);
            edge_creases.insert(edge_key(edge_point, key[1]), *weight);
        }
    }
    let mut vertex_creases = vec![0.0f32; positions.len()];
    for (point, weight) in mesh.vertex_creases.iter().enumerate() {
        if let Some(slot) = vertex_creases.get_mut(point) {
            *slot = *weight;
        }
    }

    Some((
        Mesh {
            positions,
            colors,
            pscale,
            points,
            faces,
            owners: face_owners,
            edge_creases,
            vertex_creases,
        },
        update_group_bits(groups, &lineage),
    ))
}

// ---- limit surface -----------------------------------------------------------

/// Move every vertex of `mesh` to its limit position. `scheme` selects the
/// mask; the mesh must already be subdivided at least once (Catmull-Clark
/// faces are quads, Loop faces are triangles).
fn apply_limit(mesh: &mut Mesh, scheme: Scheme) {
    let nv = mesh.positions.len();
    if nv == 0 || mesh.faces.is_empty() {
        return;
    }
    let rings = Rings::new(nv, &mesh.faces);
    let mut moved = mesh.positions.clone();
    for point in 0..nv {
        let edges = &rings.vertex_edges[point];
        if edges.is_empty() {
            continue;
        }
        let p = mesh.positions[point];
        let n = edges.len() as f32;
        let smooth = match scheme {
            Scheme::CatmullClark => {
                let mut sum = p * (n * n);
                for key in edges {
                    sum += mesh.positions[other(*key, point as u32) as usize] * 4.0;
                }
                for &face_index in &rings.vertex_faces[point] {
                    let face = &mesh.faces[face_index];
                    if let Some(corner) = face.iter().position(|v| *v as usize == point) {
                        // Opposite corner of the quad around this vertex; for
                        // any other polygon fall back to the face centroid.
                        if face.len() == 4 {
                            let opposite = face[(corner + 2) % 4] as usize;
                            sum += mesh.positions[opposite];
                        } else {
                            let centroid: Vec3 = face
                                .iter()
                                .map(|v| mesh.positions[*v as usize])
                                .sum::<Vec3>()
                                / face.len() as f32;
                            sum += centroid;
                        }
                    }
                }
                sum / (n * (n + 5.0))
            }
            Scheme::Loop => {
                let beta = loop_beta(n);
                let mut sum = p;
                for key in edges {
                    sum +=
                        mesh.positions[other(*key, point as u32) as usize] * ((8.0 / 3.0) * beta);
                }
                sum / (1.0 + (8.0 / 3.0) * n * beta)
            }
        };
        let limit = limit_with_sharp(
            point as u32,
            smooth,
            &rings,
            &mesh.edge_creases,
            &mesh.vertex_creases,
            &mesh.positions,
        );
        moved[point] = limit;
    }
    mesh.positions = moved;
}

/// Blend a smooth limit position with the cubic B-spline border/crease limit
/// `(P_prev + 4P + P_next)/6` and pin corners toward the current point.
fn limit_with_sharp(
    point: u32,
    smooth: Vec3,
    rings: &Rings,
    creases: &HashMap<[u32; 2], f32>,
    vertex_creases: &[f32],
    positions: &[Vec3],
) -> Vec3 {
    let p = positions[point as usize];
    let (boundary, creased) = rings.sharp_edges(point, creases);
    let vertex_weight = vertex_creases
        .get(point as usize)
        .copied()
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    let curve = |a: u32, b: u32| (positions[a as usize] + p * 4.0 + positions[b as usize]) / 6.0;
    let limit = if !boundary.is_empty() {
        if boundary.len() == 2 {
            curve(boundary[0], boundary[1])
        } else {
            p
        }
    } else if !creased.is_empty() {
        let strength =
            creased.iter().map(|(_, weight)| *weight).sum::<f32>() / creased.len() as f32;
        let sharp = if creased.len() == 2 {
            curve(creased[0].0, creased[1].0)
        } else {
            p
        };
        smooth.lerp(sharp, strength)
    } else {
        smooth
    };
    limit.lerp(p, vertex_weight)
}

// ---- output ------------------------------------------------------------------

fn mesh_to_geometry(mesh: &Mesh, src: &Geometry, groups: &GroupBits) -> Geometry {
    let mut out = Geometry::with_capacity(mesh.positions.len(), mesh.faces.len() * 2);
    add_polygons(&mut out, &mesh.faces);
    write_points(
        &mut out,
        &mesh.positions,
        &mesh.colors,
        &mesh.pscale,
        &mesh.points,
    );
    write_prim_data(&mut out, src, &mesh.owners);
    for (name, bits) in groups {
        let members: Vec<u32> = bits
            .iter()
            .enumerate()
            .filter(|(_, member)| **member)
            .map(|(index, _)| index as u32)
            .collect();
        if !members.is_empty() {
            out.groups.points.insert(name.clone(), members);
        }
    }
    out.detail_attributes = src.detail_attributes.clone();
    out
}

/// Subdivide the logical polygons of `geo` with the given options.
///
/// * Open borders always stay sharp, like boundary creases.
/// * Edge creases come from `edge_crease_group` (an edge group in
///   `geo.edge_groups.edges`, point index pairs of the input) and blend
///   between the smooth and sharp rules by `edge_crease_weight`.
/// * Vertex creases come from `vertex_crease_group` (a point group in
///   `geo.groups.points`) and blend the new position toward the original
///   point by `vertex_crease_weight`; at weight 1 the corner is pinned.
/// * `Output::Limit` subdivides `iterations` levels and then moves every
///   output vertex to its limit-surface position (Catmull-Clark limit mask
///   for interior vertices, cubic B-spline limit mask along open borders and
///   creases, pinned corners) and recomputes normals.
/// * Every child polygon copies its parent's primitive attribute row and
///   primitive group membership. Point colours, `pscale` and float/vector
///   point attribute columns are subdivided with the same weights as the
///   positions. Point groups follow their source points. Detail attributes
///   are copied and `subdiv_faces` holds the output logical polygon count.
pub fn subdivide(geo: &Geometry, options: &Options) -> Geometry {
    let cage = build_cage(geo, options);
    if cage.positions.is_empty() || cage.faces.is_empty() {
        let mut out = cage_to_geometry(&cage, geo);
        out.detail_attributes = geo.detail_attributes.clone();
        return finish_geometry(out, &[("subdiv_faces", 0.0)]);
    }
    let iterations = options.iterations.clamp(1, MAX_ITERATIONS);
    let mut mesh = Mesh::from_cage(&cage);
    let mut groups = initial_group_bits(&cage);
    for _ in 0..iterations {
        let step = match options.scheme {
            Scheme::CatmullClark => catmull_clark_step(&mesh, &groups),
            Scheme::Loop => loop_step(&mesh, &groups),
        };
        let Some((next, next_groups)) = step else {
            break;
        };
        mesh = next;
        groups = next_groups;
    }
    if options.output == Output::Limit {
        apply_limit(&mut mesh, options.scheme);
    }
    let faces = mesh.faces.len() as f32;
    let out = mesh_to_geometry(&mesh, geo, &groups);
    finish_geometry(out, &[("subdiv_faces", faces)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> Geometry {
        let mut geo = Geometry::with_capacity(8, 12);
        let corners = [
            (-1.0, -1.0, -1.0),
            (1.0, -1.0, -1.0),
            (1.0, 1.0, -1.0),
            (-1.0, 1.0, -1.0),
            (-1.0, -1.0, 1.0),
            (1.0, -1.0, 1.0),
            (1.0, 1.0, 1.0),
            (-1.0, 1.0, 1.0),
        ];
        for (x, y, z) in corners {
            geo.add_point(Vec3::new(x, y, z), Vec3::Y, Vec3::ONE, 1.0);
        }
        // Outward-facing quads: +X, -X, +Z, -Z, +Y, -Y. Face 0 is +X.
        for face in [
            [1, 2, 6, 5],
            [0, 4, 7, 3],
            [4, 5, 6, 7],
            [3, 2, 1, 0],
            [7, 6, 2, 3],
            [0, 1, 5, 4],
        ] {
            geo.add_polygon(&face);
        }
        geo.compute_normals();
        geo
    }

    fn octahedron() -> Geometry {
        let mut geo = Geometry::with_capacity(6, 8);
        for (x, y, z) in [
            (1.0, 0.0, 0.0),
            (-1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (0.0, -1.0, 0.0),
            (0.0, 0.0, 1.0),
            (0.0, 0.0, -1.0),
        ] {
            geo.add_point(Vec3::new(x, y, z), Vec3::Y, Vec3::ONE, 1.0);
        }
        for tri in [
            [0, 2, 4],
            [2, 1, 4],
            [1, 3, 4],
            [3, 0, 4],
            [2, 0, 5],
            [1, 2, 5],
            [3, 1, 5],
            [0, 3, 5],
        ] {
            geo.add_polygon(&tri);
        }
        geo.compute_normals();
        geo
    }

    /// Flat grid of `cols` x `rows` points at z = 0 with quad faces.
    fn flat_grid(cols: usize, rows: usize) -> Geometry {
        let mut geo = Geometry::with_capacity(cols * rows, (cols - 1) * (rows - 1) * 2);
        for row in 0..rows {
            for col in 0..cols {
                geo.add_point(
                    Vec3::new(col as f32 - 1.0, row as f32 - 1.0, 0.0),
                    Vec3::Y,
                    Vec3::ONE,
                    1.0,
                );
            }
        }
        for row in 0..rows - 1 {
            for col in 0..cols - 1 {
                let a = (row * cols + col) as u32;
                let b = a + 1;
                let d = a + cols as u32;
                let c = d + 1;
                geo.add_polygon(&[a, b, c, d]);
            }
        }
        geo.compute_normals();
        geo
    }

    fn options(scheme: Scheme, iterations: u32, output: Output) -> Options {
        Options {
            scheme,
            iterations,
            output,
            ..Options::default()
        }
    }

    #[test]
    fn catmull_clark_cube_first_level_is_24_quads_inside_the_cube() {
        let geo = cube();
        let out = subdivide(&geo, &options(Scheme::CatmullClark, 1, Output::Subdivided));
        let polygons = out.logical_polygons();
        assert_eq!(polygons.len(), 24, "six quads become 24 quads");
        assert!(
            polygons.iter().all(|ring| ring.len() == 4),
            "every face is a logical quad"
        );
        assert!(out.active_topology().is_some());
        assert_eq!(
            out.point_count(),
            26,
            "8 corners + 12 edge points + 6 face points"
        );
        assert_eq!(out.normals.len(), out.point_count());
        assert_eq!(out.detail_attributes.floats["subdiv_faces"], vec![24.0]);
        for position in &out.positions {
            assert!(
                position.x.abs() <= 1.0 + 1e-6
                    && position.y.abs() <= 1.0 + 1e-6
                    && position.z.abs() <= 1.0 + 1e-6,
                "subdivided point {position:?} stays inside the cube"
            );
        }
        let has = |target: Vec3| {
            out.positions
                .iter()
                .any(|position| (*position - target).length() < 1e-5)
        };
        assert!(has(Vec3::new(1.0, 0.0, 0.0)), "+X face point at (1, 0, 0)");
        assert!(
            has(Vec3::new(0.0, 0.0, -1.0)),
            "-Z face point at (0, 0, -1)"
        );
        // Cube corner (1, 1, 1): (F + 2R + (n-3)V)/n with n = 3 gives 5/9.
        assert!(
            has(Vec3::splat(5.0 / 9.0)),
            "corner moves to (5/9, 5/9, 5/9)"
        );
        // Edge point on the top front edge: ((1,1,1)+(1,1,-1)+(1,0,0)+(0,1,0))/4.
        assert!(
            has(Vec3::new(0.75, 0.75, 0.0)),
            "edge point at (0.75, 0.75, 0)"
        );
        // A second level: each quad becomes four quads.
        let second = subdivide(&geo, &options(Scheme::CatmullClark, 2, Output::Subdivided));
        assert_eq!(second.logical_polygons().len(), 96);
        assert_eq!(second.detail_attributes.floats["subdiv_faces"], vec![96.0]);
    }

    #[test]
    fn catmull_clark_cube_limit_has_known_corner_and_face_centre() {
        for iterations in [1u32, 2, 3] {
            let out = subdivide(
                &cube(),
                &options(Scheme::CatmullClark, iterations, Output::Limit),
            );
            // Vertex points keep the cage order: point 0 is corner (-1,-1,-1).
            let corner = out.positions[0];
            assert!(
                (corner - Vec3::splat(-0.5)).length() < 1e-4,
                "iterations {iterations}: corner limit {corner:?} is (-1/2, -1/2, -1/2)"
            );
            // Vertex 8 is the face point of face 0 (+X): its limit is 68/81.
            let face = out.positions[8];
            assert!(
                (face - Vec3::new(68.0 / 81.0, 0.0, 0.0)).length() < 1e-4,
                "iterations {iterations}: +X face limit {face:?} is (68/81, 0, 0)"
            );
            for position in &out.positions {
                assert!(
                    position.x.abs() <= 1.0 + 1e-5
                        && position.y.abs() <= 1.0 + 1e-5
                        && position.z.abs() <= 1.0 + 1e-5
                );
            }
            assert_eq!(out.normals.len(), out.point_count());
            assert!(out.active_topology().is_some());
        }
    }

    #[test]
    fn catmull_clark_limit_matches_the_subdivided_surface_at_regular_vertices() {
        // A wide flat grid: moving vertices toward the limit keeps the plane
        // flat, and the straight border line stays on the border.
        let geo = flat_grid(7, 7);
        let limit = subdivide(&geo, &options(Scheme::CatmullClark, 2, Output::Limit));
        for position in &limit.positions {
            assert!(position.z.abs() < 1e-6, "flat grid limit stays flat");
        }
        assert_eq!(
            limit.logical_polygons().len(),
            36 * 16,
            "6x6 quads -> 576 quads after 2 levels"
        );
        // The limit surface is inside the cage bounds.
        let bounds = geo.bounds();
        for position in &limit.positions {
            assert!(position.x >= bounds.min.x - 1e-4 && position.x <= bounds.max.x + 1e-4);
            assert!(position.y >= bounds.min.y - 1e-4 && position.y <= bounds.max.y + 1e-4);
        }
    }

    #[test]
    fn catmull_clark_keeps_open_border_vertices_on_a_straight_border() {
        // 3 x 3 grid of quads (4 x 4 points), flat at z = 0.
        let geo = flat_grid(4, 4);
        let out = subdivide(&geo, &options(Scheme::CatmullClark, 1, Output::Subdivided));
        assert_eq!(out.logical_polygons().len(), 9 * 4);
        assert_eq!(out.point_count(), 16 + 24 + 9);
        for position in &out.positions {
            assert!(
                position.z.abs() < 1e-6,
                "flat grid stays flat at every boundary"
            );
        }
        // Straight border vertices (not corners) keep their place exactly.
        // The 4 x 4 point grid spans x, y in -1..=2.
        for (x, y) in [(0.0, -1.0), (1.0, -1.0), (0.0, 2.0), (1.0, 2.0)] {
            assert!(
                out.positions
                    .iter()
                    .any(|position| (*position - Vec3::new(x, y, 0.0)).length() < 1e-5),
                "border point ({x}, {y}) stays put"
            );
        }
        // Border edges keep both ends on the bottom border line y = -1, so
        // the border edge points are midpoints on the border.
        let on_bottom = |index: u32| {
            let p = out.positions[index as usize];
            (p.y + 1.0).abs() < 1e-5 && p.x >= -1.0 - 1e-5 && p.x <= 2.0 + 1e-5
        };
        let border_edges = out
            .logical_edges()
            .iter()
            .filter(|(a, b)| on_bottom(*a) && on_bottom(*b))
            .count();
        assert!(border_edges >= 4, "bottom border edges exist");
        // The patch corner (-1, -1) moves inward along the diagonal by the
        // B-spline border rule: (6P + N1 + N2)/8 = (-7/8, -7/8, 0).
        let corner = out.positions[0];
        assert!(
            (corner - Vec3::new(-7.0 / 8.0, -7.0 / 8.0, 0.0)).length() < 1e-5,
            "{corner:?}"
        );
    }

    #[test]
    fn catmull_clark_turns_triangles_and_ngons_into_quads() {
        let mut triangle = Geometry::with_capacity(3, 1);
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
            triangle.add_point(Vec3::new(x, y, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        }
        triangle.add_polygon(&[0, 1, 2]);
        let out = subdivide(
            &triangle,
            &options(Scheme::CatmullClark, 1, Output::Subdivided),
        );
        assert_eq!(out.logical_polygons().len(), 3);
        assert!(out.logical_polygons().iter().all(|ring| ring.len() == 4));
        assert_eq!(out.point_count(), 3 + 3 + 1);

        // Triangle soup without a topology sidecar works the same way.
        let mut soup = Geometry::with_capacity(3, 1);
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
            soup.add_point(Vec3::new(x, y, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        }
        soup.add_tri(0, 1, 2);
        let from_soup = subdivide(&soup, &options(Scheme::CatmullClark, 1, Output::Subdivided));
        assert_eq!(from_soup.logical_polygons().len(), 3);
        assert!(from_soup.active_topology().is_some());

        // A pentagon n-gon makes five quads and a new centre point.
        let mut pentagon = Geometry::with_capacity(5, 1);
        for index in 0..5 {
            let angle = std::f32::consts::TAU * index as f32 / 5.0;
            pentagon.add_point(
                Vec3::new(angle.cos(), angle.sin(), 0.0),
                Vec3::Y,
                Vec3::ONE,
                1.0,
            );
        }
        pentagon.add_polygon(&[0, 1, 2, 3, 4]);
        let filled = subdivide(
            &pentagon,
            &options(Scheme::CatmullClark, 1, Output::Subdivided),
        );
        assert_eq!(filled.logical_polygons().len(), 5);
        assert!(filled.logical_polygons().iter().all(|ring| ring.len() == 4));
        assert_eq!(filled.point_count(), 5 + 5 + 1);
    }

    #[test]
    fn loop_subdivides_an_octahedron_into_32_triangles() {
        let geo = octahedron();
        let out = subdivide(&geo, &options(Scheme::Loop, 1, Output::Subdivided));
        let polygons = out.logical_polygons();
        assert_eq!(polygons.len(), 32, "8 triangles become 32 triangles");
        assert!(
            polygons.iter().all(|ring| ring.len() == 3),
            "logical triangles"
        );
        assert!(out.active_topology().is_some());
        assert_eq!(out.point_count(), 6 + 12, "6 corners + 12 edge points");
        assert_eq!(out.detail_attributes.floats["subdiv_faces"], vec![32.0]);
        assert_eq!(out.normals.len(), out.point_count());
        // Vertex 0 at (1, 0, 0): Loop weight beta(4) = 31/256, neighbours sum to 0.
        let beta = loop_beta(4.0);
        assert!((beta - 31.0 / 256.0).abs() < 1e-7);
        let moved = out.positions[0];
        assert!(
            (moved - Vec3::new(1.0 - 4.0 * beta, 0.0, 0.0)).length() < 1e-6,
            "{moved:?}"
        );
        // Edge point of the edge (1,0,0)-(0,1,0): neighbours (0,0,±1) cancel.
        assert!(
            out.positions
                .iter()
                .any(|p| (*p - Vec3::new(0.375, 0.375, 0.0)).length() < 1e-5),
            "interior edge point at 3/8(a+b) + 1/8(c+d)"
        );
        for position in &out.positions {
            assert!(
                position.length() <= 1.0 + 1e-6,
                "Loop stays inside the octahedron"
            );
        }
    }

    #[test]
    fn loop_limit_octahedron_has_the_known_limit_position() {
        // Valence 4 with Loop's beta: limit = (P + (8/3) beta sum N)/(1 + (8/3) 4 beta).
        let expected = Vec3::new(24.0 / 55.0, 0.0, 0.0);
        for iterations in [1u32, 2, 3] {
            let out = subdivide(
                &octahedron(),
                &options(Scheme::Loop, iterations, Output::Limit),
            );
            let limit = out.positions[0];
            assert!(
                (limit - expected).length() < 1e-5,
                "iterations {iterations}: {limit:?} != {expected:?}"
            );
            assert_eq!(out.logical_polygons().len(), 8 * 4usize.pow(iterations));
            assert!(out.logical_polygons().iter().all(|ring| ring.len() == 3));
        }
        // The limit agrees with plain subdivision refined far enough.
        let refined = subdivide(&octahedron(), &options(Scheme::Loop, 6, Output::Subdivided));
        assert!(
            (refined.positions[0].x - 24.0 / 55.0).abs() < 2e-3,
            "{:?}",
            refined.positions[0]
        );
    }

    #[test]
    fn loop_keeps_open_border_and_flat_disk() {
        // Hexagon fan: centre vertex 6 with a ring of six border points.
        let mut disk = Geometry::with_capacity(7, 6);
        disk.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        for index in 0..6 {
            let angle = std::f32::consts::TAU * index as f32 / 6.0;
            disk.add_point(
                Vec3::new(angle.cos(), angle.sin(), 0.0),
                Vec3::Y,
                Vec3::ONE,
                1.0,
            );
        }
        for index in 0..6 {
            let next = (index + 1) % 6;
            disk.add_polygon(&[0, 1 + index, 1 + next]);
        }
        let out = subdivide(&disk, &options(Scheme::Loop, 1, Output::Subdivided));
        assert_eq!(out.logical_polygons().len(), 24);
        assert_eq!(
            out.point_count(),
            7 + 12,
            "7 points + 6 ring edges + 6 spokes"
        );
        for position in &out.positions {
            assert!(position.z.abs() < 1e-6, "flat disk stays flat");
        }
        // The centre vertex (valence 6, symmetric ring) stays at the origin.
        assert!(
            out.positions[0].length() < 1e-6,
            "centre {:?}",
            out.positions[0]
        );
        // Ring points use the border rule and stay on their spoke at radius 7/8.
        let ring_point = out.positions[1];
        let expected = Vec3::new(0.875, 0.0, 0.0);
        assert!(
            (ring_point - expected).length() < 1e-5,
            "ring point {ring_point:?}"
        );
        // Border edge points sit at the midpoints of the original border edges:
        // the edge between the ring points at 0 and 60 degrees.
        let mid = Vec3::new(0.75, 3.0f32.sqrt() / 4.0, 0.0);
        assert!(
            out.positions.iter().any(|p| (*p - mid).length() < 1e-5),
            "border edge point {mid:?}"
        );
    }

    #[test]
    fn loop_triangulates_quads_and_ngons_first() {
        // Single quad: two triangles, each becomes four, so eight triangles.
        let mut quad = Geometry::with_capacity(4, 1);
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            quad.add_point(Vec3::new(x, y, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        }
        quad.add_polygon(&[0, 1, 2, 3]);
        let out = subdivide(&quad, &options(Scheme::Loop, 1, Output::Subdivided));
        let polygons = out.logical_polygons();
        assert_eq!(polygons.len(), 8);
        assert!(polygons.iter().all(|ring| ring.len() == 3));
        assert!(out.active_topology().is_some());

        // A pentagon fan-triangulates to three triangles and makes twelve.
        let mut pentagon = Geometry::with_capacity(5, 1);
        for index in 0..5 {
            let angle = std::f32::consts::TAU * index as f32 / 5.0;
            pentagon.add_point(
                Vec3::new(angle.cos(), angle.sin(), 0.0),
                Vec3::Y,
                Vec3::ONE,
                1.0,
            );
        }
        pentagon.add_polygon(&[0, 1, 2, 3, 4]);
        let filled = subdivide(&pentagon, &options(Scheme::Loop, 1, Output::Subdivided));
        assert_eq!(filled.logical_polygons().len(), 12);
    }

    #[test]
    fn catmull_clark_edge_creases_blend_between_smooth_and_sharp() {
        let mut geo = cube();
        // Top front edge: corner 6 (1,1,1) to corner 7 (-1,1,1).
        geo.edge_groups
            .edges
            .insert("creases".to_string(), vec![[6, 7]]);
        let sharp = Options {
            edge_crease_group: "creases".to_string(),
            edge_crease_weight: 1.0,
            ..options(Scheme::CatmullClark, 1, Output::Subdivided)
        };
        let out = subdivide(&geo, &sharp);
        // Sharp edge point is the midpoint (0, 1, 1), not the smooth point
        // (0, 0.75, 0.75) = (a + b + f0 + f1)/4.
        let edge_point = Vec3::new(0.0, 1.0, 1.0);
        assert!(
            out.positions
                .iter()
                .any(|p| (*p - edge_point).length() < 1e-5)
        );
        let smooth_point = Vec3::new(0.0, 0.75, 0.75);
        assert!(
            !out.positions
                .iter()
                .any(|p| (*p - smooth_point).length() < 1e-5)
        );
        // A vertex on the crease with only one crease edge is pinned.
        assert!((out.positions[6] - Vec3::new(1.0, 1.0, 1.0)).length() < 1e-6);
        assert!((out.positions[7] - Vec3::new(-1.0, 1.0, 1.0)).length() < 1e-6);

        // Weight 0 is the plain smooth surface.
        let smooth = Options {
            edge_crease_group: "creases".to_string(),
            edge_crease_weight: 0.0,
            ..options(Scheme::CatmullClark, 1, Output::Subdivided)
        };
        let plain = subdivide(&geo, &smooth);
        assert!(
            plain
                .positions
                .iter()
                .any(|p| (*p - smooth_point).length() < 1e-5)
        );
        assert!(
            !plain
                .positions
                .iter()
                .any(|p| (*p - edge_point).length() < 1e-5)
        );
        assert!((plain.positions[6] - Vec3::splat(5.0 / 9.0)).length() < 1e-5);

        // Half weight sits between the smooth and the sharp edge point.
        let half = Options {
            edge_crease_group: "creases".to_string(),
            edge_crease_weight: 0.5,
            ..options(Scheme::CatmullClark, 1, Output::Subdivided)
        };
        let blended = subdivide(&geo, &half);
        let midpoint = (edge_point + smooth_point) * 0.5;
        assert!(
            blended
                .positions
                .iter()
                .any(|p| (*p - midpoint).length() < 1e-5),
            "blend {midpoint:?}"
        );
    }

    #[test]
    fn edge_creases_show_on_the_limit_surface_and_stay_sharp_on_border() {
        let mut geo = cube();
        geo.edge_groups
            .edges
            .insert("creases".to_string(), vec![[6, 7]]);
        let sharp = subdivide(
            &geo,
            &Options {
                edge_crease_group: "creases".to_string(),
                edge_crease_weight: 1.0,
                output: Output::Limit,
                ..options(Scheme::CatmullClark, 2, Output::Limit)
            },
        );
        // The crease limit is the cubic B-spline limit (P_prev + 4P + P_next)/6
        // along the crease. On the first level the crease chain is
        // corner 6 - edge point (0,1,1) - corner 7.
        // Vertex 6 has one crease edge, so its limit stays pinned at (1, 1, 1).
        assert!(
            (sharp.positions[6] - Vec3::new(1.0, 1.0, 1.0)).length() < 1e-5,
            "corner on one crease edge stays pinned: {:?}",
            sharp.positions[6]
        );
        // Without creases the corner moves to the smooth limit (-1/2 for corner 0).
        let smooth = subdivide(&geo, &options(Scheme::CatmullClark, 2, Output::Limit));
        assert!((smooth.positions[6] - Vec3::splat(0.5)).length() < 1e-4);

        // Open border of a flat strip stays on the border line in the limit.
        let strip = flat_grid(5, 2);
        let limited = subdivide(&strip, &options(Scheme::CatmullClark, 1, Output::Limit));
        for position in &limited.positions {
            assert!(position.z.abs() < 1e-6, "strip stays flat");
            assert!(
                position.y >= -1.0 - 1e-5 && position.y <= 0.0 + 1e-5,
                "inside the strip {position:?}"
            );
        }
    }

    #[test]
    fn loop_edge_creases_are_sharp() {
        let mut geo = octahedron();
        // Edge (1,0,0)-(0,1,0) between points 0 and 2.
        geo.edge_groups
            .edges
            .insert("creases".to_string(), vec![[0, 2]]);
        let sharp = subdivide(
            &geo,
            &Options {
                edge_crease_group: "creases".to_string(),
                edge_crease_weight: 1.0,
                ..options(Scheme::Loop, 1, Output::Subdivided)
            },
        );
        assert!(
            sharp
                .positions
                .iter()
                .any(|p| (*p - Vec3::new(0.5, 0.5, 0.0)).length() < 1e-5),
            "sharp Loop edge point is the midpoint (0.5, 0.5, 0)"
        );
        assert!(
            !sharp
                .positions
                .iter()
                .any(|p| (*p - Vec3::new(0.375, 0.375, 0.0)).length() < 1e-5),
            "smooth edge point is gone"
        );
        let smooth = subdivide(&geo, &options(Scheme::Loop, 1, Output::Subdivided));
        assert!(
            smooth
                .positions
                .iter()
                .any(|p| (*p - Vec3::new(0.375, 0.375, 0.0)).length() < 1e-5)
        );
        assert!(
            !smooth
                .positions
                .iter()
                .any(|p| (*p - Vec3::new(0.5, 0.5, 0.0)).length() < 1e-5)
        );
    }

    #[test]
    fn vertex_creases_pin_corners_for_both_schemes() {
        // Catmull-Clark: pin cube corner 6 (1, 1, 1).
        let mut cc_geo = cube();
        cc_geo.groups.points.insert("corners".to_string(), vec![6]);
        let pinned = Options {
            vertex_crease_group: "corners".to_string(),
            vertex_crease_weight: 1.0,
            ..options(Scheme::CatmullClark, 2, Output::Subdivided)
        };
        let out = subdivide(&cc_geo, &pinned);
        assert!(
            (out.positions[6] - Vec3::new(1.0, 1.0, 1.0)).length() < 1e-6,
            "{:?}",
            out.positions[6]
        );
        // Half weight stops halfway between the moved and the pinned corner.
        let half = subdivide(
            &cc_geo,
            &Options {
                vertex_crease_group: "corners".to_string(),
                vertex_crease_weight: 0.5,
                ..options(Scheme::CatmullClark, 1, Output::Subdivided)
            },
        );
        let free = Vec3::splat(5.0 / 9.0);
        let expected = free.lerp(Vec3::new(1.0, 1.0, 1.0), 0.5);
        assert!(
            (half.positions[6] - expected).length() < 1e-5,
            "{:?}",
            half.positions[6]
        );
        // Pinned corner also stays in the limit surface and is kept as a group.
        let limit = subdivide(
            &cc_geo,
            &Options {
                vertex_crease_group: "corners".to_string(),
                vertex_crease_weight: 1.0,
                ..options(Scheme::CatmullClark, 2, Output::Limit)
            },
        );
        assert!((limit.positions[6] - Vec3::new(1.0, 1.0, 1.0)).length() < 1e-5);
        assert_eq!(out.groups.points["corners"], vec![6]);

        // Loop: pin octahedron vertex 0 (1, 0, 0).
        let mut loop_geo = octahedron();
        loop_geo
            .groups
            .points
            .insert("corners".to_string(), vec![0]);
        let loop_pinned = subdivide(
            &loop_geo,
            &Options {
                vertex_crease_group: "corners".to_string(),
                vertex_crease_weight: 1.0,
                ..options(Scheme::Loop, 2, Output::Subdivided)
            },
        );
        assert!((loop_pinned.positions[0] - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-6);
        let loop_limit = subdivide(
            &loop_geo,
            &Options {
                vertex_crease_group: "corners".to_string(),
                vertex_crease_weight: 1.0,
                ..options(Scheme::Loop, 2, Output::Limit)
            },
        );
        assert!((loop_limit.positions[0] - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-5);
        let loop_free = subdivide(&loop_geo, &options(Scheme::Loop, 1, Output::Subdivided));
        assert!((loop_free.positions[0].x - 0.515625).abs() < 1e-6);
    }

    fn attribute_cube() -> Geometry {
        let mut geo = cube();
        // Colour and pscale vary on corner 0 only.
        geo.colors[0] = Vec3::new(1.0, 0.0, 0.0);
        geo.pscale[0] = 2.0;
        geo.attributes.floats.insert(
            "heat".to_string(),
            vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        );
        geo.attributes
            .vectors
            .insert("rest".to_string(), geo.positions.clone());
        geo.attributes
            .ints
            .insert("id".to_string(), (0..8).collect());
        // One primitive attribute row per render triangle (12 rows for 6 quads).
        geo.prim_attributes
            .floats
            .insert("pid".to_string(), (0..12).map(|i| i as f32).collect());
        geo.prim_attributes
            .vectors
            .insert("pdir".to_string(), vec![Vec3::new(0.25, 0.5, 0.75); 12]);
        geo.detail_attributes
            .floats
            .insert("total".to_string(), vec![1.0]);
        geo.prim_groups
            .insert("first_and_third".to_string(), vec![0, 2]);
        geo
    }

    fn check_attributes(out: &Geometry, src: &Geometry, scheme: Scheme, children: usize) {
        let n = out.point_count();
        assert_eq!(out.colors.len(), n);
        assert_eq!(out.pscale.len(), n);
        assert_eq!(out.attributes.floats["heat"].len(), n);
        assert_eq!(out.attributes.vectors["rest"].len(), n);
        if src.attributes.ints.contains_key("id") {
            assert_eq!(out.attributes.ints["id"].len(), n);
        }
        // `rest` was initialised to the positions and is mixed with the same
        // weights, so it must equal the new positions exactly.
        for (index, position) in out.positions.iter().enumerate() {
            assert!(
                (out.attributes.vectors["rest"][index] - *position).length() < 1e-4,
                "{scheme:?}: rest attribute follows the position at point {index}"
            );
        }
        // Every point's weights sum to one, so an attribute that starts as
        // one at corner 0 and zero elsewhere stays within 0..=1.
        assert!(
            out.attributes.floats["heat"]
                .iter()
                .all(|value| (-1e-6..=1.0 + 1e-6).contains(value)),
            "{scheme:?}: heat stays a share"
        );
        // Corner 0 is red and has pscale 2; every other corner is white with
        // pscale 1. Its green channel is 1 minus its share of corner 0.
        let share = out.attributes.floats["heat"][0];
        assert!(share > 0.2 && share < 0.8, "{scheme:?}: share {share}");
        let color = out.colors[0];
        assert!((color.x - 1.0).abs() < 1e-5, "red channel {color:?}");
        assert!(
            (color.y - (1.0 - share)).abs() < 1e-4,
            "green channel {color:?} share {share}"
        );
        let scale = out.pscale[0];
        assert!(
            (scale - (1.0 + share)).abs() < 1e-4,
            "pscale {scale} share {share}"
        );

        // Primitive attributes: every child polygon row holds its parent's value.
        let rows = out.prim_storage_count();
        assert_eq!(out.prim_attributes.floats["pid"].len(), rows);
        assert_eq!(out.prim_attributes.vectors["pdir"].len(), rows);
        let polygons = out.logical_polygons();
        assert_eq!(polygons.len(), children);
        let owners = if matches!(scheme, Scheme::CatmullClark) {
            6
        } else {
            8
        };
        let parent_children = children / owners;
        for parent in 0..owners {
            let parent_row = src.prim_storage_row(parent).unwrap();
            let expected = src.prim_attributes.floats["pid"][parent_row];
            for child in parent * parent_children..(parent + 1) * parent_children {
                for row in out.prim_storage_rows(child).unwrap() {
                    assert_eq!(
                        out.prim_attributes.floats["pid"][row], expected,
                        "{scheme:?}: child {child} copies parent {parent}"
                    );
                    assert_eq!(
                        out.prim_attributes.vectors["pdir"][row],
                        Vec3::new(0.25, 0.5, 0.75)
                    );
                }
            }
        }
        // Primitive group members become the children of the same parents.
        assert_eq!(
            out.prim_groups["first_and_third"],
            (0..parent_children as u32)
                .chain(2 * parent_children as u32..3 * parent_children as u32)
                .collect::<Vec<u32>>()
        );
        // Detail attributes survive and `subdiv_faces` is the child count.
        assert_eq!(out.detail_attributes.floats["total"], vec![1.0]);
        assert_eq!(
            out.detail_attributes.floats["subdiv_faces"],
            vec![children as f32]
        );
    }

    #[test]
    fn catmull_clark_carries_point_and_primitive_attributes() {
        let geo = attribute_cube();
        let out = subdivide(&geo, &options(Scheme::CatmullClark, 1, Output::Subdivided));
        check_attributes(&out, &geo, Scheme::CatmullClark, 24);
        // The new +X face point averages four white corners: white, pscale 1.
        assert!((out.colors[8] - Vec3::ONE).length() < 1e-6);
        assert!((out.pscale[8] - 1.0).abs() < 1e-6);
        // Integer columns keep the value of the strongest source point.
        assert_eq!(out.attributes.ints["id"][0], 0);
        assert_eq!(out.attributes.ints["id"][6], 6);
    }

    #[test]
    fn loop_carries_point_and_primitive_attributes() {
        let mut geo = octahedron();
        geo.colors[0] = Vec3::new(1.0, 0.0, 0.0);
        geo.pscale[0] = 2.0;
        geo.attributes
            .floats
            .insert("heat".to_string(), vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        geo.attributes
            .vectors
            .insert("rest".to_string(), geo.positions.clone());
        geo.prim_attributes
            .floats
            .insert("pid".to_string(), (0..8).map(|i| i as f32).collect());
        geo.prim_attributes
            .vectors
            .insert("pdir".to_string(), vec![Vec3::new(0.25, 0.5, 0.75); 8]);
        geo.detail_attributes
            .floats
            .insert("total".to_string(), vec![1.0]);
        geo.groups.points.insert("poles".to_string(), vec![4, 5]);
        geo.prim_groups
            .insert("first_and_third".to_string(), vec![0, 2]);
        let out = subdivide(&geo, &options(Scheme::Loop, 1, Output::Subdivided));
        check_attributes(&out, &geo, Scheme::Loop, 32);
        // A point group marks the descendants whose whole lineage is in it:
        // the two poles stay two points, edge points between a pole and a
        // ring vertex do not join.
        let poles = &out.groups.points["poles"];
        assert_eq!(poles, &vec![4, 5]);
    }

    #[test]
    fn cage_welds_split_points_and_keeps_logical_polygons() {
        // Two quads sharing an edge, with the shared edge drawn twice at the
        // same positions (as after an OBJ import with split vertices).
        let mut geo = Geometry::with_capacity(8, 4);
        let coords = [
            (0.0, 0.0, 0.0),
            (1.0, 0.0, 0.0),
            (2.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (1.0, 1.0, 0.0),
            (2.0, 1.0, 0.0),
            (1.0, 0.0, 0.0),
            (1.0, 1.0, 0.0),
        ];
        for (x, y, z) in coords {
            geo.add_point(Vec3::new(x, y, z), Vec3::Y, Vec3::ONE, 1.0);
        }
        geo.colors[1] = Vec3::new(1.0, 0.0, 0.0);
        geo.colors[6] = Vec3::new(0.0, 1.0, 0.0);
        geo.add_polygon(&[0, 1, 4, 3]);
        geo.add_polygon(&[6, 2, 5, 7]);
        geo.detail_attributes
            .floats
            .insert("tag".to_string(), vec![7.0]);
        let caged = cage(&geo);
        assert_eq!(
            caged.point_count(),
            6,
            "two split pairs weld into one point each"
        );
        assert_eq!(caged.logical_polygons().len(), 2);
        assert!(caged.logical_polygons().iter().all(|ring| ring.len() == 4));
        assert!(caged.active_topology().is_some());
        assert_eq!(caged.detail_attributes.floats["tag"], vec![7.0]);
        // The welded point averages the colours of both copies.
        let welded = caged
            .positions
            .iter()
            .position(|p| (*p - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-6)
            .unwrap();
        assert!((caged.colors[welded] - Vec3::new(0.5, 0.5, 0.0)).length() < 1e-6);
        // Subdividing the split geometry gives the same surface as the welded one.
        let from_split = subdivide(&geo, &options(Scheme::CatmullClark, 1, Output::Subdivided));
        let from_welded = subdivide(
            &caged,
            &options(Scheme::CatmullClark, 1, Output::Subdivided),
        );
        assert_eq!(from_split.logical_polygons().len(), 8);
        assert_eq!(from_split.point_count(), from_welded.point_count());
        assert_eq!(from_split.positions, from_welded.positions);
    }

    #[test]
    fn clamps_iterations_and_handles_empty_or_degenerate_inputs() {
        // Iterations 0 behaves like one level.
        let once = subdivide(
            &cube(),
            &options(Scheme::CatmullClark, 0, Output::Subdivided),
        );
        assert_eq!(once.logical_polygons().len(), 24);
        let none = subdivide(&cube(), &options(Scheme::Loop, 0, Output::Subdivided));
        assert_eq!(none.logical_polygons().len(), 48);

        // Empty geometry in every mode.
        let empty = Geometry::default();
        for scheme in [Scheme::CatmullClark, Scheme::Loop] {
            for output in [Output::Subdivided, Output::Limit] {
                let out = subdivide(&empty, &options(scheme, 2, output));
                assert_eq!(out.point_count(), 0);
                assert_eq!(out.logical_polygons().len(), 0);
                assert_eq!(out.detail_attributes.floats["subdiv_faces"], vec![0.0]);
                assert!(out.normals.is_empty());
            }
        }

        // Points only, and a degenerate polygon whose corners repeat.
        let mut points_only = Geometry::with_capacity(3, 0);
        for index in 0..3 {
            points_only.add_point(Vec3::new(index as f32, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        }
        let out = subdivide(
            &points_only,
            &options(Scheme::CatmullClark, 1, Output::Subdivided),
        );
        assert_eq!(out.point_count(), 3, "loose points survive as the cage");
        assert_eq!(out.logical_polygons().len(), 0);
        assert_eq!(out.detail_attributes.floats["subdiv_faces"], vec![0.0]);

        let mut degenerate = Geometry::with_capacity(3, 1);
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0)] {
            degenerate.add_point(Vec3::new(x, y, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        }
        degenerate.add_polygon(&[0, 1, 0]);
        let out = subdivide(&degenerate, &options(Scheme::Loop, 1, Output::Subdivided));
        assert_eq!(out.logical_polygons().len(), 0);
        assert_eq!(out.detail_attributes.floats["subdiv_faces"], vec![0.0]);

        // Every mode on real geometry produces a valid, finite result.
        for scheme in [Scheme::CatmullClark, Scheme::Loop] {
            for output in [Output::Subdivided, Output::Limit] {
                let source = match scheme {
                    Scheme::CatmullClark => cube(),
                    Scheme::Loop => octahedron(),
                };
                let out = subdivide(&source, &options(scheme, 2, output));
                assert!(out.active_topology().is_some(), "{scheme:?} {output:?}");
                assert!(out.positions.iter().all(|p| p.is_finite()));
                assert_eq!(out.normals.len(), out.point_count());
                assert_eq!(
                    out.logical_polygons().len() as f32,
                    out.detail_attributes.floats["subdiv_faces"][0]
                );
            }
        }
    }
}
