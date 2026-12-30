//! UV toolset for Stream: project, unwrap, flatten, relax, smooth, stitch,
//! layout/pack, transfer, distortion inspection and seam helpers.
//!
//! UV coordinates live in the vector attribute `name` (usually `"uv"`), one
//! `Vec3` per point with the unused `z` set to zero. Seams persist in
//! `edge_groups.edges[seam_group]` (default `"seams"`) as sorted point-index
//! pairs.
//!
//! Because UVs are stored per point, cutting a welded mesh along interior
//! seams duplicates the points along the cut (the standard Houdini unwrap
//! behaviour) and writes the resulting boundary edges of both sides back into
//! the seam edge group. Running any of the island tools again on the cut mesh
//! works from the seam group and the mesh boundary.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use glam::{Vec2, Vec3};

use crate::attributes::Attributes;
use crate::geometry::Geometry;

const EPS: f32 = 1e-6;
/// Largest island solved with LSCM; larger islands use angle-based flattening.
const LSCM_MAX_VERTICES: usize = 2500;

// ---- small helpers ---------------------------------------------------------

fn seam_name(name: &str) -> &str {
    let name = name.trim();
    if name.is_empty() { "seams" } else { name }
}

fn edge_key(a: u32, b: u32) -> [u32; 2] {
    if a <= b { [a, b] } else { [b, a] }
}

fn tri_at(geo: &Geometry, index: usize) -> Option<[u32; 3]> {
    let base = index * 3;
    let tri = [
        *geo.indices.get(base)?,
        *geo.indices.get(base + 1)?,
        *geo.indices.get(base + 2)?,
    ];
    if tri
        .iter()
        .all(|point| (*point as usize) < geo.point_count())
    {
        Some(tri)
    } else {
        None
    }
}

fn tri_count(geo: &Geometry) -> usize {
    geo.indices.len() / 3
}

fn seam_set(geo: &Geometry, seam_group: &str) -> HashSet<[u32; 2]> {
    geo.edge_groups
        .edges
        .get(seam_name(seam_group))
        .map(|edges| edges.iter().copied().collect())
        .unwrap_or_default()
}

fn clamp_unit(value: Vec2) -> Vec2 {
    if !value.is_finite() {
        return Vec2::ZERO;
    }
    Vec2::new(
        if value.x < 0.0 {
            0.0
        } else if value.x > 1.0 {
            1.0
        } else {
            value.x
        },
        if value.y < 0.0 {
            0.0
        } else if value.y > 1.0 {
            1.0
        } else {
            value.y
        },
    )
}

fn stored(geo: &Geometry, name: &str) -> Vec<Vec3> {
    let count = geo.point_count();
    match geo.attributes.vectors.get(name) {
        Some(column) => {
            let mut out: Vec<Vec3> = (0..count)
                .map(|index| column.get(index).copied().unwrap_or(Vec3::ZERO))
                .collect();
            for value in &mut out {
                value.z = 0.0;
            }
            out
        }
        None => vec![Vec3::ZERO; count],
    }
}

fn write_uvs(out: &mut Geometry, name: &str, uvs: &[Vec3]) {
    if name.trim().is_empty() {
        return;
    }
    let count = out.point_count();
    let column: Vec<Vec3> = (0..count)
        .map(|index| {
            let uv = uvs.get(index).copied().unwrap_or(Vec3::ZERO);
            Vec3::new(uv.x, uv.y, 0.0)
        })
        .collect();
    out.attributes
        .vectors
        .insert(name.trim().to_string(), column);
}

fn find(parent: &mut [usize], mut index: usize) -> usize {
    while parent[index] != index {
        parent[index] = parent[parent[index]];
        index = parent[index];
    }
    index
}

fn union(parent: &mut [usize], a: usize, b: usize) {
    let ra = find(parent, a);
    let rb = find(parent, b);
    if ra != rb {
        parent[ra] = rb;
    }
}

// ---- islands and seams -----------------------------------------------------

struct Island {
    tris: Vec<usize>,
    points: Vec<u32>,
}

/// Split the triangle mesh into islands: triangles that share an edge stay in
/// the same island unless the edge is a seam. Mesh boundaries always split.
fn build_islands(geo: &Geometry, seams: &HashSet<[u32; 2]>) -> Vec<Island> {
    let count = tri_count(geo);
    let mut parent: Vec<usize> = (0..count).collect();
    let mut valid = vec![false; count];
    let mut first_edge: HashMap<[u32; 2], usize> = HashMap::new();
    for index in 0..count {
        let Some(tri) = tri_at(geo, index) else {
            continue;
        };
        valid[index] = true;
        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if u == v {
                continue;
            }
            let key = edge_key(u, v);
            if seams.contains(&key) {
                continue;
            }
            if let Some(&other) = first_edge.get(&key) {
                union(&mut parent, index, other);
            } else {
                first_edge.insert(key, index);
            }
        }
    }
    let mut order: Vec<usize> = Vec::new();
    let mut slot: HashMap<usize, usize> = HashMap::new();
    let mut islands: Vec<Island> = Vec::new();
    for index in 0..count {
        if !valid[index] {
            continue;
        }
        let root = find(&mut parent, index);
        let entry = *slot.entry(root).or_insert_with(|| {
            order.push(root);
            islands.push(Island {
                tris: Vec::new(),
                points: Vec::new(),
            });
            islands.len() - 1
        });
        islands[entry].tris.push(index);
    }
    for island in &mut islands {
        let mut points: Vec<u32> = Vec::new();
        for &index in &island.tris {
            if let Some(tri) = tri_at(geo, index) {
                points.extend_from_slice(&tri);
            }
        }
        points.sort_unstable();
        points.dedup();
        island.points = points;
    }
    if islands.is_empty() && geo.point_count() > 0 {
        islands.push(Island {
            tris: Vec::new(),
            points: (0..geo.point_count() as u32).collect(),
        });
    }
    islands
}

/// Connected UV islands as sorted point-index lists.
pub fn uv_islands(src: &Geometry, seam_group: &str) -> Vec<Vec<u32>> {
    let seams = seam_set(src, seam_group);
    build_islands(src, &seams)
        .into_iter()
        .map(|island| island.points)
        .collect()
}

/// Every mesh edge with both adjacent triangle normals.
fn edge_normals(geo: &Geometry) -> HashMap<[u32; 2], Vec<Vec3>> {
    let mut map: HashMap<[u32; 2], Vec<Vec3>> = HashMap::new();
    for index in 0..tri_count(geo) {
        let Some(tri) = tri_at(geo, index) else {
            continue;
        };
        let normal = (geo.positions[tri[1] as usize] - geo.positions[tri[0] as usize])
            .cross(geo.positions[tri[2] as usize] - geo.positions[tri[0] as usize])
            .normalize_or_zero();
        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if u == v {
                continue;
            }
            map.entry(edge_key(u, v)).or_default().push(normal);
        }
    }
    map
}

/// Seam edges for an automatic seam: edges whose dihedral angle is at least
/// `angle` degrees. `angle <= 0` returns the boundary edges. A closed mesh with
/// no sharp edges gets a spanning-tree cut so the result can be flattened.
pub fn auto_seams(src: &Geometry, angle: f32) -> Vec<[u32; 2]> {
    let normals = edge_normals(src);
    if normals.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<[u32; 2]> = Vec::new();
    if angle <= 0.0 {
        // Boundary edges of the raw topology.
        for (key, list) in &normals {
            if list.len() == 1 {
                out.push(*key);
            }
        }
    } else {
        // Sharp edges are found on the topology welded by position, so
        // primitives that duplicate points per face (box_mesh) or along a
        // parametric seam (sphere_mesh) still get their hard edges marked.
        // The result maps back to the raw edge pairs so cutting and drawing
        // work on the actual point indices.
        let mut welded: HashMap<[(i64, i64, i64); 2], Vec<(Vec3, [u32; 2])>> = HashMap::new();
        for index in 0..tri_count(src) {
            let Some(tri) = tri_at(src, index) else {
                continue;
            };
            let p0 = src.positions[tri[0] as usize];
            let p1 = src.positions[tri[1] as usize];
            let p2 = src.positions[tri[2] as usize];
            let normal = (p1 - p0).cross(p2 - p0).normalize_or_zero();
            for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                if u == v {
                    continue;
                }
                let (Some(&pu), Some(&pv)) =
                    (src.positions.get(u as usize), src.positions.get(v as usize))
                else {
                    continue;
                };
                let raw = edge_key(u, v);
                let a = position_key(pu);
                let b = position_key(pv);
                let key = if a <= b { [a, b] } else { [b, a] };
                welded.entry(key).or_default().push((normal, raw));
            }
        }
        let threshold = angle.clamp(0.0, 180.0);
        for list in welded.values() {
            for (i, (normal_a, raw_a)) in list.iter().enumerate() {
                for (normal_b, raw_b) in &list[i + 1..] {
                    let dot = normal_a.dot(*normal_b).clamp(-1.0, 1.0);
                    if dot.acos().to_degrees() >= threshold {
                        out.push(*raw_a);
                        out.push(*raw_b);
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
    }
    // A raw closed manifold with no sharp edge needs one cut: a spanning tree
    // of its vertex graph turns it into a disk. Meshes that are already open
    // (including generators that duplicate points along their parametric seam)
    // need no extra cut.
    let mut raw_edges: HashMap<[u32; 2], usize> = HashMap::new();
    for index in 0..tri_count(src) {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if u != v {
                *raw_edges.entry(edge_key(u, v)).or_insert(0) += 1;
            }
        }
    }
    let raw_closed = !raw_edges.is_empty() && raw_edges.values().all(|count| *count == 2);
    if out.is_empty() && angle > 0.0 && raw_closed {
        let mut adjacency: Vec<Vec<u32>> = vec![Vec::new(); src.point_count()];
        for key in raw_edges.keys() {
            adjacency[key[0] as usize].push(key[1]);
            adjacency[key[1] as usize].push(key[0]);
        }
        for list in &mut adjacency {
            list.sort_unstable();
            list.dedup();
        }
        let mut seen = vec![false; src.point_count()];
        for start in 0..src.point_count() {
            if seen[start] || adjacency[start].is_empty() {
                continue;
            }
            seen[start] = true;
            let mut queue = VecDeque::from([start as u32]);
            while let Some(point) = queue.pop_front() {
                for &next in &adjacency[point as usize] {
                    if !seen[next as usize] {
                        seen[next as usize] = true;
                        out.push(edge_key(point, next));
                        queue.push_back(next);
                    }
                }
            }
            break;
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Store seams in the edge group `seam_group`. Pairs are sorted, deduplicated
/// and filtered to valid point indices.
pub fn set_seams(src: &Geometry, seam_group: &str, pairs: &[[u32; 2]]) -> Geometry {
    let mut out = src.clone();
    let name = seam_name(seam_group);
    let count = src.point_count() as u32;
    let mut edges: Vec<[u32; 2]> = pairs
        .iter()
        .filter(|[a, b]| *a != *b && *a < count && *b < count)
        .map(|[a, b]| edge_key(*a, *b))
        .collect();
    edges.sort_unstable();
    edges.dedup();
    if edges.is_empty() {
        out.edge_groups.edges.remove(name);
    } else {
        out.edge_groups.edges.insert(name.to_string(), edges);
    }
    out
}

// ---- cutting along seams ---------------------------------------------------

fn duplicate_attributes(attributes: &Attributes, map: &[usize]) -> Attributes {
    let mut out = Attributes::default();
    for (name, column) in &attributes.floats {
        out.floats.insert(
            name.clone(),
            map.iter()
                .map(|old| column.get(*old).copied().unwrap_or(0.0))
                .collect(),
        );
    }
    for (name, column) in &attributes.ints {
        out.ints.insert(
            name.clone(),
            map.iter()
                .map(|old| column.get(*old).copied().unwrap_or(0))
                .collect(),
        );
    }
    for (name, column) in &attributes.vectors {
        out.vectors.insert(
            name.clone(),
            map.iter()
                .map(|old| column.get(*old).copied().unwrap_or(Vec3::ZERO))
                .collect(),
        );
    }
    for (name, column) in &attributes.arrays {
        out.arrays.insert(
            name.clone(),
            map.iter()
                .map(|old| column.get(*old).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, column) in &attributes.vector_arrays {
        out.vector_arrays.insert(
            name.clone(),
            map.iter()
                .map(|old| column.get(*old).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, column) in &attributes.strings {
        out.strings.insert(
            name.clone(),
            map.iter()
                .map(|old| column.get(*old).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, column) in &attributes.dicts {
        out.dicts.insert(
            name.clone(),
            map.iter()
                .map(|old| column.get(*old).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, column) in &attributes.string_arrays {
        out.string_arrays.insert(
            name.clone(),
            map.iter()
                .map(|old| column.get(*old).cloned().unwrap_or_default())
                .collect(),
        );
    }
    out
}

/// Cut a welded mesh along interior seam edges by duplicating points per
/// island. Returns the cut geometry and the seam edges rewritten for the
/// duplicated indices (both sides of each cut). A mesh whose seam edges are
/// already boundaries is returned unchanged.
fn cut_along_seams(
    src: &Geometry,
    seam_group: &str,
    seams: &[[u32; 2]],
) -> (Geometry, Vec<[u32; 2]>) {
    let name = seam_name(seam_group);
    let seam_lookup: HashSet<[u32; 2]> = seams.iter().copied().collect();
    let mut normalized: Vec<[u32; 2]> = seams
        .iter()
        .map(|[a, b]| edge_key(*a, *b))
        .filter(|[a, b]| {
            a != b && (*a as usize) < src.point_count() && (*b as usize) < src.point_count()
        })
        .collect();
    normalized.sort_unstable();
    normalized.dedup();
    if normalized.is_empty() {
        return (src.clone(), Vec::new());
    }
    let islands = build_islands(src, &seam_lookup);
    if islands.len() <= 1 {
        let mut out = src.clone();
        out.edge_groups
            .edges
            .insert(name.to_string(), normalized.clone());
        return (out, normalized);
    }
    // Count how many triangles touch each seam edge. If every seam edge is a
    // boundary edge the topology can stay welded.
    let mut incidence: HashMap<[u32; 2], usize> = HashMap::new();
    for index in 0..tri_count(src) {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if u != v {
                *incidence.entry(edge_key(u, v)).or_insert(0) += 1;
            }
        }
    }
    let interior = normalized
        .iter()
        .any(|key| incidence.get(key).copied().unwrap_or(0) >= 2);
    if !interior {
        let mut out = src.clone();
        out.edge_groups
            .edges
            .insert(name.to_string(), normalized.clone());
        return (out, normalized);
    }

    let mut tri_island = vec![usize::MAX; tri_count(src)];
    for (index, island) in islands.iter().enumerate() {
        for &tri in &island.tris {
            tri_island[tri] = index;
        }
    }
    let mut remap: HashMap<(usize, u32), u32> = HashMap::new();
    let mut sources: Vec<usize> = Vec::new();
    let mut new_indices: Vec<u32> = Vec::with_capacity(src.indices.len());
    let mut lookup = |island: usize, old: u32| -> u32 {
        if let Some(&index) = remap.get(&(island, old)) {
            return index;
        }
        let index = sources.len() as u32;
        sources.push(old as usize);
        remap.insert((island, old), index);
        index
    };
    let mut tri_old: Vec<Option<[u32; 3]>> = Vec::with_capacity(tri_count(src));
    for index in 0..tri_count(src) {
        let Some(tri) = tri_at(src, index) else {
            tri_old.push(None);
            new_indices.extend_from_slice(&[0, 0, 0]);
            continue;
        };
        let island = tri_island[index];
        let mapped = [
            lookup(island, tri[0]),
            lookup(island, tri[1]),
            lookup(island, tri[2]),
        ];
        new_indices.extend_from_slice(&mapped);
        tri_old.push(Some(tri));
    }
    let mut out = src.clone();
    out.positions = sources
        .iter()
        .map(|old| src.positions.get(*old).copied().unwrap_or(Vec3::ZERO))
        .collect();
    out.normals = sources
        .iter()
        .map(|old| src.normals.get(*old).copied().unwrap_or(Vec3::Y))
        .collect();
    out.colors = sources
        .iter()
        .map(|old| src.colors.get(*old).copied().unwrap_or(Vec3::ONE))
        .collect();
    out.pscale = sources
        .iter()
        .map(|old| src.pscale.get(*old).copied().unwrap_or(1.0))
        .collect();
    out.attributes = duplicate_attributes(&src.attributes, &sources);
    out.indices = new_indices;
    // Logical polygons hold old point indices; fall back to the triangle list.
    out.topology = None;
    // Point groups follow every copy of their members.
    let mut old_to_new: Vec<Vec<u32>> = vec![Vec::new(); src.point_count()];
    for (new, old) in sources.iter().enumerate() {
        if let Some(slot) = old_to_new.get_mut(*old) {
            slot.push(new as u32);
        }
    }
    out.groups.points.clear();
    for (group, members) in &src.groups.points {
        let mut mapped: Vec<u32> = members
            .iter()
            .flat_map(|old| old_to_new.get(*old as usize).cloned().unwrap_or_default())
            .collect();
        mapped.sort_unstable();
        mapped.dedup();
        if !mapped.is_empty() {
            out.groups.points.insert(group.clone(), mapped);
        }
    }
    // Edge groups follow the new triangle corners; the seam group is rebuilt
    // from the original seam edges (plus any existing members) so both sides of
    // every cut keep their boundary edge pair.
    let mut original: BTreeMap<String, HashSet<[u32; 2]>> = BTreeMap::new();
    for (group, members) in &src.edge_groups.edges {
        original.insert(group.clone(), members.iter().copied().collect());
    }
    let seam_entry = original.entry(name.to_string()).or_default();
    for pair in &normalized {
        seam_entry.insert(*pair);
    }
    let mut rebuilt: BTreeMap<String, HashSet<[u32; 2]>> = BTreeMap::new();
    for (index, old_tri) in tri_old.iter().enumerate() {
        let Some(old_tri) = old_tri else {
            continue;
        };
        let new_tri = [
            out.indices[index * 3],
            out.indices[index * 3 + 1],
            out.indices[index * 3 + 2],
        ];
        for corner in 0..3 {
            let next = (corner + 1) % 3;
            let old_edge = edge_key(old_tri[corner], old_tri[next]);
            let new_edge = edge_key(new_tri[corner], new_tri[next]);
            if new_tri[corner] == new_tri[next] {
                continue;
            }
            for (group, members) in &original {
                if members.contains(&old_edge) {
                    rebuilt.entry(group.clone()).or_default().insert(new_edge);
                }
            }
        }
    }
    out.edge_groups.edges.clear();
    let mut mapped_seams: Vec<[u32; 2]> = Vec::new();
    for (group, members) in rebuilt {
        let mut edges: Vec<[u32; 2]> = members.into_iter().collect();
        edges.sort_unstable();
        if group == name {
            mapped_seams = edges.clone();
        }
        if !edges.is_empty() {
            out.edge_groups.edges.insert(group, edges);
        }
    }
    if mapped_seams.is_empty() {
        mapped_seams = normalized;
    }
    (out, mapped_seams)
}

// ---- angle-based flattening ------------------------------------------------

fn island_edge_map(geo: &Geometry, island: &Island) -> HashMap<[u32; 2], Vec<usize>> {
    let mut map: HashMap<[u32; 2], Vec<usize>> = HashMap::new();
    for (local, &index) in island.tris.iter().enumerate() {
        let Some(tri) = tri_at(geo, index) else {
            continue;
        };
        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if u != v {
                map.entry(edge_key(u, v)).or_default().push(local);
            }
        }
    }
    map
}

/// Unfold one island by propagating triangle shapes across shared edges
/// (angles and edge lengths are kept, so developable charts stay exact).
fn unfold_island(src: &Geometry, island: &Island) -> HashMap<u32, Vec2> {
    let mut placed: HashMap<u32, Vec2> = HashMap::new();
    if island.tris.is_empty() {
        let count = island.points.len().max(1);
        for (index, point) in island.points.iter().enumerate() {
            let x = if count <= 1 {
                0.5
            } else {
                index as f32 / (count - 1) as f32
            };
            placed.insert(*point, Vec2::new(x, 0.5));
        }
        return placed;
    }
    let edge_map = island_edge_map(src, island);
    let mut done = vec![false; island.tris.len()];
    for seed in 0..island.tris.len() {
        if done[seed] {
            continue;
        }
        let Some(tri) = tri_at(src, island.tris[seed]) else {
            done[seed] = true;
            continue;
        };
        let (a, b, c) = (tri[0], tri[1], tri[2]);
        let pa = src.positions[a as usize];
        let pb = src.positions[b as usize];
        let pc = src.positions[c as usize];
        let lab = (pb - pa).length().max(EPS);
        let lac = (pc - pa).length();
        let lbc = (pc - pb).length();
        let x = ((lac * lac + lab * lab - lbc * lbc) / (2.0 * lab)).clamp(-1e5, 1e5);
        let y = (lac * lac - x * x).max(0.0).sqrt();
        placed.insert(a, Vec2::new(0.0, 0.0));
        placed.insert(b, Vec2::new(lab, 0.0));
        placed.insert(c, Vec2::new(x, y));
        done[seed] = true;
        let mut queue = VecDeque::from([seed]);
        while let Some(local) = queue.pop_front() {
            let Some(ct) = tri_at(src, island.tris[local]) else {
                continue;
            };
            for corner in 0..3 {
                let u = ct[corner];
                let v = ct[(corner + 1) % 3];
                let current_third = ct[(corner + 2) % 3];
                if u == v {
                    continue;
                }
                let key = edge_key(u, v);
                let Some(neighbours) = edge_map.get(&key) else {
                    continue;
                };
                for &other in neighbours {
                    if other == local || done[other] {
                        continue;
                    }
                    let Some(ot) = tri_at(src, island.tris[other]) else {
                        continue;
                    };
                    let Some(&w) = ot.iter().find(|point| **point != u && **point != v) else {
                        continue;
                    };
                    if placed.contains_key(&w) {
                        done[other] = true;
                        queue.push_back(other);
                        continue;
                    }
                    let (Some(&pu), Some(&pv)) = (placed.get(&u), placed.get(&v)) else {
                        done[other] = true;
                        continue;
                    };
                    let base = pv - pu;
                    let len = base.length();
                    if len < EPS {
                        continue;
                    }
                    let ex = base / len;
                    let ey = Vec2::new(-ex.y, ex.x);
                    let pw = src.positions[w as usize];
                    let du = (pw - src.positions[u as usize]).length();
                    let dv = (pw - src.positions[v as usize]).length();
                    let along = ((du * du - dv * dv + len * len) / (2.0 * len)).clamp(-1e5, 1e5);
                    let height = (du * du - along * along).max(0.0).sqrt();
                    let side = placed
                        .get(&current_third)
                        .map(|p| (*p - pu).dot(ey))
                        .unwrap_or(0.0);
                    let sign = if side > 0.0 { -1.0 } else { 1.0 };
                    let position = pu + ex * along + ey * (height * sign);
                    placed.insert(w, position);
                    done[other] = true;
                    queue.push_back(other);
                }
            }
        }
    }
    for &point in &island.points {
        placed.entry(point).or_insert(Vec2::new(0.5, 0.5));
    }
    placed
}

// ---- LSCM conformal solver -------------------------------------------------

struct Row {
    terms: Vec<(usize, f32)>,
    pin_sum: f32,
}

fn matvec(rows: &[Row], x: &[f32]) -> Vec<f32> {
    let mut y = vec![0.0_f32; x.len()];
    for row in rows {
        let mut dot = 0.0_f32;
        for (index, coeff) in &row.terms {
            dot += coeff * x[*index];
        }
        if dot == 0.0 {
            continue;
        }
        for (index, coeff) in &row.terms {
            y[*index] += coeff * dot;
        }
    }
    y
}

/// Least Squares Conformal Map for one island, solved with conjugate gradients
/// on the normal equations. Returns `None` when the island cannot be pinned
/// (closed, degenerate or too large), so callers fall back to angle-based
/// unfolding.
fn lscm_island(src: &Geometry, island: &Island) -> Option<HashMap<u32, Vec2>> {
    let m = island.points.len();
    if island.tris.is_empty() || m < 3 || m > LSCM_MAX_VERTICES {
        return None;
    }
    let local_of: HashMap<u32, usize> = island
        .points
        .iter()
        .enumerate()
        .map(|(index, point)| (*point, index))
        .collect();
    let mut tris: Vec<[usize; 3]> = Vec::with_capacity(island.tris.len());
    let mut edge_count: HashMap<[u32; 2], usize> = HashMap::new();
    for &index in &island.tris {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        let (Some(&i0), Some(&i1), Some(&i2)) = (
            local_of.get(&tri[0]),
            local_of.get(&tri[1]),
            local_of.get(&tri[2]),
        ) else {
            continue;
        };
        tris.push([i0, i1, i2]);
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if a != b {
                *edge_count.entry(edge_key(a, b)).or_insert(0) += 1;
            }
        }
    }
    if tris.is_empty() {
        return None;
    }
    let is_boundary: Vec<bool> = island
        .points
        .iter()
        .map(|point| {
            edge_count
                .iter()
                .any(|(key, count)| *count == 1 && (key[0] == *point || key[1] == *point))
        })
        .collect();
    let mut boundary: Vec<usize> = (0..m).filter(|index| is_boundary[*index]).collect();
    if boundary.len() < 2 {
        return None;
    }
    if boundary.len() > 400 {
        let step = boundary.len().div_ceil(400);
        boundary = boundary.into_iter().step_by(step.max(1)).collect();
    }
    let mut pin_a = boundary[0];
    let mut pin_b = boundary[1];
    let mut best = -1.0_f32;
    for (slot, &a) in boundary.iter().enumerate() {
        for &b in &boundary[slot + 1..] {
            let distance = (src.positions[island.points[b] as usize]
                - src.positions[island.points[a] as usize])
                .length_squared();
            if distance > best {
                best = distance;
                pin_a = a;
                pin_b = b;
            }
        }
    }
    if best <= EPS * EPS {
        return None;
    }
    let distance = best.sqrt().max(1e-4);
    let mut pinned: HashMap<usize, (f32, f32)> = HashMap::new();
    pinned.insert(pin_a, (0.0, 0.0));
    pinned.insert(pin_b, (distance, 0.0));

    let mut var_of: Vec<Option<usize>> = vec![None; m];
    let mut free_vars = 0usize;
    for index in 0..m {
        if !pinned.contains_key(&index) {
            var_of[index] = Some(free_vars);
            free_vars += 2;
        }
    }
    if free_vars == 0 {
        let mut map = HashMap::new();
        for (index, point) in island.points.iter().enumerate() {
            let (u, v) = pinned.get(&index).copied().unwrap_or((0.0, 0.0));
            map.insert(*point, Vec2::new(u, v));
        }
        return Some(map);
    }

    let point_pos = |local: usize| src.positions[island.points[local] as usize];
    let mut rows: Vec<Row> = Vec::with_capacity(tris.len() * 2);
    let mut raw: Vec<([(f32, f32); 3], [(f32, f32); 3])> = Vec::new();
    let mut total_area = 0.0_f32;
    for tri in &tris {
        let p0 = point_pos(tri[0]);
        let p1 = point_pos(tri[1]);
        let p2 = point_pos(tri[2]);
        let e1 = p1 - p0;
        let len = e1.length();
        if len < EPS {
            continue;
        }
        let e1 = e1 / len;
        let normal = e1.cross(p2 - p0);
        let area2 = normal.dot(normal).sqrt();
        if area2 < 1e-10 {
            continue;
        }
        let e2 = (p2 - p0) - e1 * (p2 - p0).dot(e1);
        let e2_len = e2.length();
        if e2_len < EPS {
            continue;
        }
        let e2 = e2 / e2_len;
        let lx = [0.0_f32, (p1 - p0).dot(e1), (p2 - p0).dot(e1)];
        let ly = [0.0_f32, 0.0, (p2 - p0).dot(e2)];
        let signed2 = (lx[1] - lx[0]) * (ly[2] - ly[0]) - (lx[2] - lx[0]) * (ly[1] - ly[0]);
        if signed2.abs() < 1e-10 {
            continue;
        }
        let area = signed2 * 0.5;
        let weight = area.abs().sqrt();
        let mut gu = [(0.0_f32, 0.0_f32); 3];
        let mut gv = [(0.0_f32, 0.0_f32); 3];
        for i in 0..3 {
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            gu[i] = (
                (ly[j] - ly[k]) / (2.0 * area) * weight,
                (lx[k] - lx[j]) / (2.0 * area) * weight,
            );
            gv[i] = gu[i];
        }
        // r1 = sum u_i * g_i.x - v_i * g_i.y
        // r2 = sum u_i * g_i.y + v_i * g_i.x
        let mut row1: Vec<(usize, f32)> = Vec::new();
        let mut row2: Vec<(usize, f32)> = Vec::new();
        let mut pin1 = 0.0_f32;
        let mut pin2 = 0.0_f32;
        for i in 0..3 {
            let local = tri[i];
            let cu1 = gu[i].0;
            let cv1 = -gu[i].1;
            let cu2 = gu[i].1;
            let cv2 = gu[i].0;
            if let Some(base) = var_of[local] {
                if cu1 != 0.0 {
                    row1.push((base, cu1));
                }
                if cv1 != 0.0 {
                    row1.push((base + 1, cv1));
                }
                if cu2 != 0.0 {
                    row2.push((base, cu2));
                }
                if cv2 != 0.0 {
                    row2.push((base + 1, cv2));
                }
            } else if let Some((u, v)) = pinned.get(&local) {
                pin1 += cu1 * u + cv1 * v;
                pin2 += cu2 * u + cv2 * v;
            }
        }
        raw.push((gu, gv));
        if !row1.is_empty() {
            rows.push(Row {
                terms: row1,
                pin_sum: pin1,
            });
        }
        if !row2.is_empty() {
            rows.push(Row {
                terms: row2,
                pin_sum: pin2,
            });
        }
        total_area += area.abs();
    }
    if rows.is_empty() || total_area < 1e-12 {
        return None;
    }

    let mut b = vec![0.0_f32; free_vars];
    for row in &rows {
        for (index, coeff) in &row.terms {
            b[*index] -= coeff * row.pin_sum;
        }
    }

    // Warm start from angle-based unfolding so CG starts close to the answer.
    let warm = unfold_island(src, island);
    let mut x = vec![0.0_f32; free_vars];
    for (local, &point) in island.points.iter().enumerate() {
        if let Some(base) = var_of[local] {
            if let Some(uv) = warm.get(&point) {
                x[base] = uv.x;
                x[base + 1] = uv.y;
            }
        }
    }

    let mut r = b.clone();
    let mx = matvec(&rows, &x);
    for (slot, value) in r.iter_mut().enumerate() {
        *value -= mx[slot];
    }
    let mut p = r.clone();
    let mut rs: f32 = r.iter().map(|value| value * value).sum();
    let b_norm = b
        .iter()
        .map(|value| value * value)
        .sum::<f32>()
        .sqrt()
        .max(1e-12);
    let tolerance = 1e-6 * b_norm + 1e-10;
    for _ in 0..600 {
        if !rs.is_finite() || rs <= tolerance * tolerance {
            break;
        }
        let ap = matvec(&rows, &p);
        let pap: f32 = p.iter().zip(&ap).map(|(a, b)| a * b).sum();
        if !pap.is_finite() || pap <= 1e-20 {
            break;
        }
        let alpha = rs / pap;
        for slot in 0..free_vars {
            x[slot] += alpha * p[slot];
            r[slot] -= alpha * ap[slot];
        }
        let rs_new: f32 = r.iter().map(|value| value * value).sum();
        if !rs_new.is_finite() {
            return None;
        }
        if rs_new.sqrt() <= tolerance {
            break;
        }
        let beta = rs_new / rs.max(1e-20);
        for slot in 0..free_vars {
            p[slot] = r[slot] + beta * p[slot];
        }
        rs = rs_new;
    }

    let mut map: HashMap<u32, Vec2> = HashMap::new();
    for (local, &point) in island.points.iter().enumerate() {
        let uv = if let Some(base) = var_of[local] {
            Vec2::new(x[base], x[base + 1])
        } else {
            let (u, v) = pinned.get(&local).copied().unwrap_or((0.0, 0.0));
            Vec2::new(u, v)
        };
        if !uv.is_finite() {
            return None;
        }
        map.insert(point, uv);
    }
    // Reject collapsed results so the angle-based chart is used instead.
    let mut area2d = 0.0_f32;
    for tri in &tris {
        let a = map.get(&island.points[tri[0]])?;
        let b = map.get(&island.points[tri[1]])?;
        let c = map.get(&island.points[tri[2]])?;
        area2d += ((b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)).abs() * 0.5;
    }
    if area2d < 1e-9 {
        return None;
    }
    Some(map)
}

// ---- normalization and packing ---------------------------------------------

/// Shift an island's chart so its minimum is at the origin, preserving aspect
/// and scaling its larger side to 1. Optionally rotate tall charts 90 degrees.
fn unit_chart(island: &Island, map: &mut HashMap<u32, Vec2>, rotate_to_fit: bool) -> (f32, f32) {
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for &point in &island.points {
        if let Some(uv) = map.get(&point) {
            min = min.min(*uv);
            max = max.max(*uv);
        }
    }
    if !min.is_finite() || !max.is_finite() {
        for &point in &island.points {
            map.insert(point, Vec2::ZERO);
        }
        return (0.0, 0.0);
    }
    let width = max.x - min.x;
    let height = max.y - min.y;
    let span = width.max(height);
    if span < 1e-7 {
        for &point in &island.points {
            map.insert(point, Vec2::new(0.5, 0.5));
        }
        return (0.0, 0.0);
    }
    let scale = 1.0 / span;
    let mut out_w = width * scale;
    let mut out_h = height * scale;
    let rotate = rotate_to_fit && height > width;
    for &point in &island.points {
        if let Some(uv) = map.get_mut(&point) {
            let local = (*uv - min) * scale;
            *uv = if rotate {
                Vec2::new(out_h - local.y, local.x)
            } else {
                local
            };
        }
    }
    if rotate {
        std::mem::swap(&mut out_w, &mut out_h);
    }
    (out_w, out_h)
}

/// Pack normalized island charts into the unit square. `pack == true` uses
/// shelf packing with a gap of `padding`; `pack == false` lays islands out in a
/// grid. Returns false when there is nothing to pack.
fn pack_charts(
    islands: &[Island],
    charts: &mut [HashMap<u32, Vec2>],
    padding: f32,
    pack: bool,
    rotate_to_fit: bool,
) -> bool {
    if islands.is_empty() || charts.len() != islands.len() {
        return false;
    }
    let padding = padding.clamp(0.0, 0.45);
    let count = islands.len();
    let mut sizes: Vec<(f32, f32)> = Vec::with_capacity(count);
    for (index, island) in islands.iter().enumerate() {
        sizes.push(unit_chart(island, &mut charts[index], rotate_to_fit));
    }
    let mut targets: Vec<Vec2> = vec![Vec2::ZERO; count];
    let mut scales: Vec<f32> = vec![1.0; count];
    if pack {
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by(|a, b| {
            sizes[*b]
                .1
                .partial_cmp(&sizes[*a].1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(b))
        });
        // Each unit chart spans at most 1x1. Pick a shelf width near the
        // square root of the count so several islands share a row instead of
        // every island taking its own row (which would leave a thin column in
        // the atlas). The whole shelf block is then normalised together.
        let cols = if count <= 1 {
            1.0
        } else {
            (count as f32).sqrt().ceil().max(1.0)
        };
        // The gap is measured in unit-chart coordinates and later divided by
        // the block extent (~cols), so scaling it by cols makes the final
        // padding in UV space match the requested value.
        let gap = padding * cols;
        let shelf_width = cols * (1.0 + gap);
        let mut cursor_x = 0.0_f32;
        let mut cursor_y = 0.0_f32;
        let mut row_height = 0.0_f32;
        let mut max_right = 0.0_f32;
        let mut max_bottom = 0.0_f32;
        for &index in &order {
            let (w, h) = sizes[index];
            let w = w.max(1e-4);
            let h = h.max(1e-4);
            if cursor_x > 0.0 && cursor_x + w > shelf_width + 1e-5 {
                cursor_y += row_height + gap;
                cursor_x = 0.0;
                row_height = 0.0;
            }
            targets[index] = Vec2::new(cursor_x, cursor_y);
            cursor_x += w + gap;
            row_height = row_height.max(h);
            max_right = max_right.max(targets[index].x + w);
            max_bottom = max_bottom.max(targets[index].y + h);
        }
        let extent = (max_right.max(max_bottom) + gap).max(1e-5);
        for index in 0..count {
            targets[index] *= 1.0 / extent;
            scales[index] = 1.0 / extent;
        }
    } else {
        let cols = (count as f32).sqrt().ceil().max(1.0) as usize;
        let rows = count.div_ceil(cols).max(1);
        let cell_w = 1.0 / cols as f32;
        let cell_h = 1.0 / rows as f32;
        let inner = padding.min(cell_w * 0.4).min(cell_h * 0.4);
        let content_w = (cell_w - 2.0 * inner).max(1e-4);
        let content_h = (cell_h - 2.0 * inner).max(1e-4);
        let scale = content_w.min(content_h);
        for index in 0..count {
            let col = index % cols;
            let row = index / cols;
            let (w, h) = sizes[index];
            let ox = col as f32 * cell_w + inner + (content_w - w * scale).max(0.0) * 0.5;
            let oy = row as f32 * cell_h + inner + (content_h - h * scale).max(0.0) * 0.5;
            targets[index] = Vec2::new(ox, oy);
            scales[index] = scale;
        }
    }
    for index in 0..count {
        for &point in &islands[index].points {
            if let Some(uv) = charts[index].get_mut(&point) {
                let placed = (targets[index] + *uv * scales[index]).to_array();
                *uv = clamp_unit(Vec2::from_array(placed));
            }
        }
    }
    true
}

fn clamp_atlas(value: Vec2, atlas: Vec2) -> Vec2 {
    if !value.is_finite() {
        return Vec2::ZERO;
    }
    Vec2::new(
        value.x.clamp(0.0, atlas.x.max(1e-6)),
        value.y.clamp(0.0, atlas.y.max(1e-6)),
    )
}

/// Scale an island's chart so its UV area matches its 3D surface area (one UV
/// unit per world unit) and move its minimum to the origin. Returns the chart
/// extent in world-length units. This is what keeps texel density even across
/// islands of different sizes.
fn equalise_chart(src: &Geometry, island: &Island, chart: &mut HashMap<u32, Vec2>) -> Vec2 {
    let mut world_area = 0.0_f32;
    let mut chart_area = 0.0_f32;
    for &index in &island.tris {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        let (Some(a), Some(b), Some(c)) = (
            src.positions.get(tri[0] as usize),
            src.positions.get(tri[1] as usize),
            src.positions.get(tri[2] as usize),
        ) else {
            continue;
        };
        world_area += 0.5 * (b - a).cross(c - a).length();
        if let (Some(ua), Some(ub), Some(uc)) = (
            chart.get(&tri[0]).copied(),
            chart.get(&tri[1]).copied(),
            chart.get(&tri[2]).copied(),
        ) {
            chart_area +=
                0.5 * ((ub.x - ua.x) * (uc.y - ua.y) - (uc.x - ua.x) * (ub.y - ua.y)).abs();
        }
    }
    let k = if chart_area > 1e-12 && world_area > 1e-12 {
        (world_area / chart_area).sqrt()
    } else {
        1.0
    };
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for &point in &island.points {
        if let Some(uv) = chart.get_mut(&point) {
            *uv *= k;
            if uv.is_finite() {
                min = min.min(*uv);
                max = max.max(*uv);
            }
        }
    }
    if !min.is_finite() || !max.is_finite() {
        for value in chart.values_mut() {
            *value = Vec2::ZERO;
        }
        return Vec2::splat(1e-5);
    }
    for value in chart.values_mut() {
        *value -= min;
    }
    let size = max - min;
    Vec2::new(size.x.max(1e-5), size.y.max(1e-5))
}

/// Shelf-place `indices` at `scale` inside `shelf_width`, writing the top-left
/// corner of every island into `placements`. Returns the used width and height
/// relative to `origin`, or `None` when an island is wider than the shelf.
fn shelf_layout(
    indices: &[usize],
    sizes: &[Vec2],
    scale: f32,
    shelf_width: f32,
    padding: f32,
    placements: &mut [Vec2],
    origin: Vec2,
) -> Option<(f32, f32)> {
    let mut order = indices.to_vec();
    order.sort_by(|a, b| {
        sizes[*b]
            .y
            .partial_cmp(&sizes[*a].y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.cmp(b))
    });
    if order.is_empty() {
        return Some((0.0, 0.0));
    }
    let mut x = 0.0_f32;
    let mut y = 0.0_f32;
    let mut row_height = 0.0_f32;
    let mut used_width = 0.0_f32;
    for &index in &order {
        let w = sizes[index].x * scale;
        let h = sizes[index].y * scale;
        if w > shelf_width + 1e-5 {
            return None;
        }
        if x > 0.0 && x + w > shelf_width + 1e-5 {
            y += row_height + padding;
            x = 0.0;
            row_height = 0.0;
        }
        placements[index] = origin + Vec2::new(x, y);
        x += w + padding;
        row_height = row_height.max(h);
        used_width = used_width.max(x - padding);
    }
    Some((used_width.max(0.0), y + row_height))
}

fn apply_chart_placements(
    islands: &[Island],
    charts: &mut [HashMap<u32, Vec2>],
    placements: &[Vec2],
    scale: f32,
    atlas: Vec2,
) {
    for (index, island) in islands.iter().enumerate() {
        for &point in &island.points {
            if let Some(uv) = charts[index].get_mut(&point) {
                *uv = clamp_atlas(placements[index] + *uv * scale, atlas);
            }
        }
    }
}

/// Texel-density even packer. Every island chart is first scaled to one UV
/// unit per world unit, then one shared `scale` places all islands, so the
/// ratio of UV area to surface area is the same for every island. Shelf packing
/// tries several shelf widths and keeps the largest uniform scale that fits
/// `atlas` with `padding` between islands; `grid` lays islands into equal cells
/// with one shared scale instead.
fn pack_charts_even(
    src: &Geometry,
    islands: &[Island],
    charts: &mut [HashMap<u32, Vec2>],
    padding: f32,
    rotate_to_fit: bool,
    atlas: Vec2,
    grid: bool,
) -> bool {
    if islands.is_empty() || charts.len() != islands.len() {
        return false;
    }
    let padding = padding.clamp(0.0, 0.45);
    let count = islands.len();
    let mut sizes: Vec<Vec2> = Vec::with_capacity(count);
    for (index, island) in islands.iter().enumerate() {
        let mut size = equalise_chart(src, island, &mut charts[index]);
        if rotate_to_fit && size.y > size.x {
            // Rotate the chart 90 degrees around its bounding box.
            for value in charts[index].values_mut() {
                *value = Vec2::new(size.y - value.y, value.x);
            }
            std::mem::swap(&mut size.x, &mut size.y);
        }
        sizes.push(Vec2::new(size.x.max(1e-5), size.y.max(1e-5)));
    }
    let mut placements = vec![Vec2::ZERO; count];
    if grid {
        let cols = (count as f32).sqrt().ceil().max(1.0) as usize;
        let rows = count.div_ceil(cols).max(1);
        let cell_w = atlas.x / cols as f32;
        let cell_h = atlas.y / rows as f32;
        let inner = padding.min(cell_w * 0.4).min(cell_h * 0.4);
        let content_w = (cell_w - 2.0 * inner).max(1e-4);
        let content_h = (cell_h - 2.0 * inner).max(1e-4);
        let mut scale = f32::INFINITY;
        for size in &sizes {
            scale = scale.min((content_w / size.x).min(content_h / size.y));
        }
        let scale = if scale.is_finite() {
            scale.max(1e-5)
        } else {
            1.0
        };
        for index in 0..count {
            let col = index % cols;
            let row = index / cols;
            placements[index] = Vec2::new(
                col as f32 * cell_w + inner + (content_w - sizes[index].x * scale).max(0.0) * 0.5,
                row as f32 * cell_h + inner + (content_h - sizes[index].y * scale).max(0.0) * 0.5,
            );
        }
        apply_chart_placements(islands, charts, &placements, scale, atlas);
        return true;
    }
    let outer = padding * 0.5;
    let usable_w = (atlas.x - 2.0 * outer).max(1e-4);
    let usable_h = (atlas.y - 2.0 * outer).max(1e-4);
    let max_w = sizes
        .iter()
        .map(|size| size.x)
        .fold(0.0_f32, f32::max)
        .max(1e-5);
    let max_h = sizes
        .iter()
        .map(|size| size.y)
        .fold(0.0_f32, f32::max)
        .max(1e-5);
    let upper = (usable_w / max_w).min(usable_h / max_h).max(1e-5);
    let all: Vec<usize> = (0..count).collect();
    let mut best_scale = 0.0_f32;
    let mut best_width = usable_w;
    let mut scratch = vec![Vec2::ZERO; count];
    for step in 0..=20 {
        let fraction = if count == 1 {
            1.0
        } else {
            0.25 + 0.75 * step as f32 / 20.0
        };
        let shelf_width = (usable_w * fraction).max(1e-4);
        let mut lo = 0.0_f32;
        let mut hi = upper;
        for _ in 0..26 {
            let mid = 0.5 * (lo + hi);
            let fit = shelf_layout(
                &all,
                &sizes,
                mid,
                shelf_width,
                padding,
                &mut scratch,
                Vec2::ZERO,
            )
            .is_some_and(|(width, height)| width <= usable_w + 1e-5 && height <= usable_h + 1e-5);
            if fit {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        if lo > best_scale {
            best_scale = lo;
            best_width = shelf_width;
        }
    }
    let scale = best_scale.max(1e-5);
    let (used_w, used_h) = shelf_layout(
        &all,
        &sizes,
        scale,
        best_width,
        padding,
        &mut placements,
        Vec2::ZERO,
    )
    .unwrap_or((0.0, 0.0));
    let offset = Vec2::new(
        (atlas.x - used_w).max(0.0) * 0.5,
        (atlas.y - used_h).max(0.0) * 0.5,
    );
    for placement in &mut placements {
        *placement += offset;
    }
    apply_chart_placements(islands, charts, &placements, scale, atlas);
    true
}

/// UDIM packer: every island is equalised to world units, assigned to the
/// least loaded tile of a `tiles_u` x `tiles_v` grid, and every tile is packed
/// with one shared scale. Islands never cross a tile boundary, so each tile is
/// a valid 1001+ texture set, and texel density is even across all tiles.
fn pack_udim_charts(
    src: &Geometry,
    islands: &[Island],
    charts: &mut [HashMap<u32, Vec2>],
    padding: f32,
    tiles_u: usize,
    tiles_v: usize,
) -> bool {
    if islands.is_empty() || charts.len() != islands.len() {
        return false;
    }
    let padding = padding.clamp(0.0, 0.45);
    let count = islands.len();
    let tiles_u = tiles_u.clamp(1, 10);
    let tiles_v = tiles_v.clamp(1, 10);
    let atlas = Vec2::new(tiles_u as f32, tiles_v as f32);
    let mut sizes: Vec<Vec2> = Vec::with_capacity(count);
    for (index, island) in islands.iter().enumerate() {
        sizes.push(equalise_chart(src, island, &mut charts[index]));
    }
    let tile_count = tiles_u * tiles_v;
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by(|a, b| {
        (sizes[*b].x * sizes[*b].y)
            .partial_cmp(&(sizes[*a].x * sizes[*a].y))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.cmp(b))
    });
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); tile_count];
    let mut loads = vec![0.0_f32; tile_count];
    for &index in &order {
        let best = (0..tile_count)
            .min_by(|a, b| {
                loads[*a]
                    .partial_cmp(&loads[*b])
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.cmp(b))
            })
            .unwrap_or(0);
        buckets[best].push(index);
        loads[best] += sizes[index].x * sizes[index].y;
    }
    let outer = padding * 0.5;
    let usable = (1.0 - 2.0 * outer).max(1e-4);
    let max_w = sizes
        .iter()
        .map(|size| size.x)
        .fold(0.0_f32, f32::max)
        .max(1e-5);
    let max_h = sizes
        .iter()
        .map(|size| size.y)
        .fold(0.0_f32, f32::max)
        .max(1e-5);
    let fits = |scale: f32, placements: &mut [Vec2]| -> bool {
        for bucket in &buckets {
            if bucket.is_empty() {
                continue;
            }
            let Some((used_w, used_h)) = shelf_layout(
                bucket,
                &sizes,
                scale,
                usable,
                padding,
                placements,
                Vec2::ZERO,
            ) else {
                return false;
            };
            if used_w > usable + 1e-5 || used_h > usable + 1e-5 {
                return false;
            }
        }
        true
    };
    let mut lo = 0.0_f32;
    let mut hi = (usable / max_w).min(usable / max_h).max(1e-5);
    let mut scratch = vec![Vec2::ZERO; count];
    for _ in 0..32 {
        let mid = 0.5 * (lo + hi);
        if fits(mid, &mut scratch) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let scale = lo.max(1e-5);
    let mut placements = vec![Vec2::ZERO; count];
    for (tile, bucket) in buckets.iter().enumerate() {
        if bucket.is_empty() {
            continue;
        }
        let Some((used_w, used_h)) = shelf_layout(
            bucket,
            &sizes,
            scale,
            usable,
            padding,
            &mut placements,
            Vec2::ZERO,
        ) else {
            return false;
        };
        let tx = (tile % tiles_u) as f32;
        let ty = (tile / tiles_u) as f32;
        let origin = Vec2::new(
            tx + outer + (usable - used_w).max(0.0) * 0.5,
            ty + outer + (usable - used_h).max(0.0) * 0.5,
        );
        for &index in bucket {
            placements[index] += origin;
        }
    }
    apply_chart_placements(islands, charts, &placements, scale, atlas);
    true
}

fn write_charts_atlas(
    out: &mut Geometry,
    name: &str,
    islands: &[Island],
    charts: &[HashMap<u32, Vec2>],
    atlas: Vec2,
) {
    let mut uvs = stored(out, name);
    let mut covered = vec![false; uvs.len()];
    for (island, chart) in islands.iter().zip(charts) {
        for &point in &island.points {
            if let Some(uv) = chart.get(&point) {
                let clamped = clamp_atlas(*uv, atlas);
                if let Some(slot) = uvs.get_mut(point as usize) {
                    *slot = Vec3::new(clamped.x, clamped.y, 0.0);
                    covered[point as usize] = true;
                }
            }
        }
    }
    // Points that belong to no triangle (for example unused pole duplicates)
    // park inside the first tile so they never sit at an arbitrary 0,0 corner.
    let fallback = if atlas.x > 1.0 || atlas.y > 1.0 {
        Vec2::splat(0.5)
    } else {
        atlas * 0.5
    };
    for (index, slot) in uvs.iter_mut().enumerate() {
        if !covered[index] {
            *slot = Vec3::new(fallback.x, fallback.y, 0.0);
        }
    }
    write_uvs(out, name, &uvs);
}

fn write_charts(out: &mut Geometry, name: &str, islands: &[Island], charts: &[HashMap<u32, Vec2>]) {
    write_charts_atlas(out, name, islands, charts, Vec2::ONE);
}

// ---- UV Project ------------------------------------------------------------

fn project_planar(position: Vec3, axis: usize) -> Vec2 {
    match axis.min(2) {
        0 => Vec2::new(position.z, position.y),
        1 => Vec2::new(position.x, position.z),
        _ => Vec2::new(position.x, position.y),
    }
}

fn transform_uv(uv: Vec2, scale: Vec2, rotation: f32) -> Vec2 {
    let pivot = Vec2::splat(0.5);
    let local = (uv - pivot) * scale;
    let (sin, cos) = rotation.to_radians().sin_cos();
    let rotated = Vec2::new(local.x * cos - local.y * sin, local.x * sin + local.y * cos);
    let out = pivot + rotated;
    if out.is_finite() { out } else { Vec2::ZERO }
}

fn face_bucket(normal: Vec3) -> usize {
    let abs = [normal.x.abs(), normal.y.abs(), normal.z.abs()];
    let axis = if abs[0] >= abs[1] && abs[0] >= abs[2] {
        0
    } else if abs[1] >= abs[2] {
        1
    } else {
        2
    };
    let positive = match axis {
        0 => normal.x,
        1 => normal.y,
        _ => normal.z,
    } >= 0.0;
    axis * 2 + usize::from(!positive)
}

/// Planar coordinates for one of the six box-projection faces.
fn box_planar(position: Vec3, bucket: usize) -> Vec2 {
    match bucket {
        0 => Vec2::new(position.z, position.y),
        1 => Vec2::new(-position.z, position.y),
        2 => Vec2::new(position.x, position.z),
        3 => Vec2::new(position.x, -position.z),
        4 => Vec2::new(position.x, position.y),
        _ => Vec2::new(-position.x, position.y),
    }
}

/// Atlas cell (column, row) of one box face in the 3 x 2 box layout.
fn box_cell(bucket: usize) -> (f32, f32) {
    ((bucket / 2) as f32 / 3.0, (bucket % 2) as f32 / 2.0)
}

fn triangle_bucket(src: &Geometry, tri: [u32; 3]) -> usize {
    let (Some(a), Some(b), Some(c)) = (
        src.positions.get(tri[0] as usize),
        src.positions.get(tri[1] as usize),
        src.positions.get(tri[2] as usize),
    ) else {
        return 0;
    };
    face_bucket((*b - *a).cross(*c - *a))
}

/// Edges between triangles of different box faces, plus optional sharp edges.
fn box_seam_edges(
    src: &Geometry,
    center: Vec3,
    sharp_angle: f32,
    include_sharp: bool,
) -> Vec<[u32; 2]> {
    let mut edges: HashMap<[u32; 2], usize> = HashMap::new();
    for index in 0..tri_count(src) {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        let bucket = triangle_bucket(src, tri);
        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if u != v {
                edges.entry(edge_key(u, v)).or_insert(bucket);
            }
        }
    }
    let mut seams: HashSet<[u32; 2]> = HashSet::new();
    for index in 0..tri_count(src) {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        let bucket = triangle_bucket(src, tri);
        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if u == v {
                continue;
            }
            let key = edge_key(u, v);
            if edges.get(&key).is_some_and(|other| *other != bucket) {
                seams.insert(key);
            }
        }
    }
    let _ = center;
    if include_sharp && sharp_angle < 179.0 {
        seams.extend(auto_seams(src, sharp_angle));
    }
    let mut list: Vec<[u32; 2]> = seams.into_iter().collect();
    list.sort_unstable();
    list
}

/// Azimuth of a point around the projection axis, measured from the seam
/// angle, in 0..TAU.
fn seam_azimuth(position: Vec3, center: Vec3, axis: usize, mode: usize, seam_rad: f32) -> f32 {
    let relative = position - center;
    let angle = if mode == 1 {
        let (r1, r2) = match axis {
            0 => (relative.y, relative.z),
            1 => (relative.x, relative.z),
            _ => (relative.x, relative.y),
        };
        r2.atan2(r1)
    } else {
        let mut dir = relative;
        if axis == 0 {
            dir = Vec3::new(dir.y, dir.x, dir.z);
        } else if axis == 2 {
            dir = Vec3::new(dir.x, dir.z, dir.y);
        }
        let dir = dir.normalize_or_zero();
        dir.z.atan2(dir.x)
    };
    (angle - seam_rad).rem_euclid(std::f32::consts::TAU)
}

/// Edges whose two points lie on opposite sides of the wrap seam.
fn wrap_seam_edges(
    src: &Geometry,
    mode: usize,
    axis: usize,
    center: Vec3,
    seam_rad: f32,
) -> Vec<[u32; 2]> {
    let azimuth: Vec<f32> = src
        .positions
        .iter()
        .map(|position| seam_azimuth(*position, center, axis, mode, seam_rad))
        .collect();
    let mut seams = HashSet::new();
    for index in 0..tri_count(src) {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if u == v {
                continue;
            }
            let (Some(&au), Some(&av)) = (azimuth.get(u as usize), azimuth.get(v as usize)) else {
                continue;
            };
            if (au - av).abs() > std::f32::consts::PI {
                seams.insert(edge_key(u, v));
            }
        }
    }
    let mut list: Vec<[u32; 2]> = seams.into_iter().collect();
    list.sort_unstable();
    list
}

/// Split triangle corners whose projected u crosses the 0..1 wrap. Every
/// triangle that spans more than half the u range gets its low-u corners
/// shifted by +1 and duplicated where the neighbours disagree, so the result
/// has a continuous chart with no triangle crossing the seam. Edge groups
/// (the seam group in particular) follow the new topology.
fn split_wrap_seam(work: &Geometry, raw: &[Vec2]) -> (Geometry, Vec<Vec2>) {
    let tris = tri_count(work);
    let mut shifted = vec![[false; 3]; tris];
    for index in 0..tris {
        let Some(tri) = tri_at(work, index) else {
            continue;
        };
        let (Some(a), Some(b), Some(c)) = (
            raw.get(tri[0] as usize),
            raw.get(tri[1] as usize),
            raw.get(tri[2] as usize),
        ) else {
            continue;
        };
        let us = [a.x, b.x, c.x];
        let min = us.iter().copied().fold(f32::INFINITY, f32::min);
        let max = us.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        if max - min > 0.5 {
            for corner in 0..3 {
                shifted[index][corner] = us[corner] < 0.5;
            }
        }
    }
    let mut copies: HashMap<u32, u32> = HashMap::new();
    let mut sources: Vec<usize> = (0..work.point_count()).collect();
    let mut new_uvs: Vec<Vec2> = raw.to_vec();
    let mut new_indices: Vec<u32> = Vec::with_capacity(tris * 3);
    let mut remapped: Vec<Option<[u32; 3]>> = vec![None; tris];
    for index in 0..tris {
        let Some(tri) = tri_at(work, index) else {
            new_indices.extend_from_slice(&[0, 0, 0]);
            continue;
        };
        let mut mapped = [0_u32; 3];
        for corner in 0..3 {
            let old = tri[corner];
            if shifted[index][corner] {
                let copy = *copies.entry(old).or_insert_with(|| {
                    let next = sources.len() as u32;
                    sources.push(old as usize);
                    let base = raw.get(old as usize).copied().unwrap_or(Vec2::ZERO);
                    new_uvs.push(Vec2::new(base.x + 1.0, base.y));
                    next
                });
                mapped[corner] = copy;
            } else {
                mapped[corner] = old;
            }
        }
        new_indices.extend_from_slice(&mapped);
        remapped[index] = Some(mapped);
    }
    if copies.is_empty() {
        return (work.clone(), raw.to_vec());
    }
    let mut out = work.clone();
    out.positions = sources
        .iter()
        .map(|old| work.positions.get(*old).copied().unwrap_or(Vec3::ZERO))
        .collect();
    out.normals = sources
        .iter()
        .map(|old| work.normals.get(*old).copied().unwrap_or(Vec3::Y))
        .collect();
    out.colors = sources
        .iter()
        .map(|old| work.colors.get(*old).copied().unwrap_or(Vec3::ONE))
        .collect();
    out.pscale = sources
        .iter()
        .map(|old| work.pscale.get(*old).copied().unwrap_or(1.0))
        .collect();
    out.attributes = duplicate_attributes(&work.attributes, &sources);
    out.indices = new_indices;
    out.topology = None;
    let mut old_to_new: Vec<Vec<u32>> = vec![Vec::new(); work.point_count()];
    for (new, old) in sources.iter().enumerate() {
        if let Some(slot) = old_to_new.get_mut(*old) {
            slot.push(new as u32);
        }
    }
    out.groups.points.clear();
    for (group, members) in &work.groups.points {
        let mut mapped: Vec<u32> = members
            .iter()
            .flat_map(|old| old_to_new.get(*old as usize).cloned().unwrap_or_default())
            .collect();
        mapped.sort_unstable();
        mapped.dedup();
        if !mapped.is_empty() {
            out.groups.points.insert(group.clone(), mapped);
        }
    }
    out.edge_groups.edges.clear();
    for (group, members) in &work.edge_groups.edges {
        let wanted: HashSet<[u32; 2]> = members.iter().copied().collect();
        let mut rebuilt: HashSet<[u32; 2]> = HashSet::new();
        for index in 0..tris {
            let (Some(old_tri), Some(new_tri)) = (tri_at(work, index), remapped[index]) else {
                continue;
            };
            for corner in 0..3 {
                let next = (corner + 1) % 3;
                if old_tri[corner] == old_tri[next] {
                    continue;
                }
                if wanted.contains(&edge_key(old_tri[corner], old_tri[next]))
                    && new_tri[corner] != new_tri[next]
                {
                    rebuilt.insert(edge_key(new_tri[corner], new_tri[next]));
                }
            }
        }
        if !rebuilt.is_empty() {
            let mut list: Vec<[u32; 2]> = rebuilt.into_iter().collect();
            list.sort_unstable();
            out.edge_groups.edges.insert(group.clone(), list);
        }
    }
    (out, new_uvs)
}

/// Project UVs from the geometry with box projection and seam control.
///
/// `mode`: 0 planar (plane perpendicular to `axis`, `center` is removed first),
/// 1 cylindrical around `axis`, 2 spherical with the pole along `axis`
/// (default Y), 3 camera perspective from `camera_pos` towards
/// `camera_target` with a vertical field of view of `camera_fov` degrees,
/// 4 box projection into a 3 x 2 atlas of six face cells.
///
/// Cylindrical and spherical projections place the wrap seam at `seam_angle`
/// degrees around the axis. With `cut_seam` the mesh is cut along the wrap
/// seam (and edges sharper than `seam_cutoff` degrees) so no triangle crosses
/// the seam; the cut edges are written to `seam_group`. Box projection always
/// cuts the face boundaries, keeps each face in its own atlas cell and writes
/// the face seams to `seam_group` when `cut_seam` is on. Planar, cylindrical,
/// spherical and box results are normalised to 0..1, then scaled around the
/// chart centre and rotated by `rotation` degrees.
#[allow(clippy::too_many_arguments)]
pub fn uv_project_with(
    src: &Geometry,
    name: &str,
    mode: usize,
    axis: usize,
    center: Vec3,
    scale: Vec2,
    rotation: f32,
    camera_pos: Vec3,
    camera_target: Vec3,
    camera_fov: f32,
    cut_seam: bool,
    seam_angle: f32,
    seam_group: &str,
    seam_cutoff: f32,
) -> Geometry {
    if name.trim().is_empty() || src.point_count() == 0 {
        return src.clone();
    }
    let axis = axis.min(2);
    let mode = if mode == 4 { 4 } else { mode.min(3) };
    let seam_rad = seam_angle.to_radians();
    let seam_cutoff = if seam_cutoff.is_finite() {
        seam_cutoff.clamp(0.0, 180.0)
    } else {
        45.0
    };
    // Seam cutting. Box projection always cuts face boundaries so each face
    // can live in its own atlas cell; cylindrical and spherical cut only when
    // Cut seam is on.
    let mut work = src.clone();
    let seam_edges = match mode {
        4 => box_seam_edges(src, center, seam_cutoff, cut_seam),
        1 | 2 if cut_seam => {
            let mut edges = wrap_seam_edges(src, mode, axis, center, seam_rad);
            if seam_cutoff < 179.0 {
                let mut sharp = auto_seams(src, seam_cutoff);
                sharp.extend(edges);
                sharp.sort_unstable();
                sharp.dedup();
                edges = sharp;
            }
            edges
        }
        _ => Vec::new(),
    };
    if !seam_edges.is_empty() {
        let group = if cut_seam {
            seam_name(seam_group).to_string()
        } else {
            "__uv_project_cut".to_string()
        };
        let (mut cut, _mapped) = cut_along_seams(src, &group, &seam_edges);
        if !cut_seam {
            cut.edge_groups.edges.remove(&group);
        }
        work = cut;
    }
    let mut uvs = vec![Vec2::ZERO; work.point_count()];
    match mode {
        0 => {
            let pairs: Vec<Vec2> = work
                .positions
                .iter()
                .map(|position| project_planar(*position - center, axis))
                .collect();
            let mut min = Vec2::splat(f32::INFINITY);
            let mut max = Vec2::splat(f32::NEG_INFINITY);
            for pair in &pairs {
                if pair.is_finite() {
                    min = min.min(*pair);
                    max = max.max(*pair);
                }
            }
            let size = (max - min).max(Vec2::splat(EPS));
            for (index, pair) in pairs.iter().enumerate() {
                let local = (*pair - min) / size;
                uvs[index] = if local.is_finite() { local } else { Vec2::ZERO };
            }
        }
        1 => {
            let relative: Vec<Vec3> = work
                .positions
                .iter()
                .map(|position| *position - center)
                .collect();
            let axis_value = |p: Vec3| match axis {
                0 => p.x,
                1 => p.y,
                _ => p.z,
            };
            let mut low = f32::INFINITY;
            let mut high = f32::NEG_INFINITY;
            for p in &relative {
                let value = axis_value(*p);
                if value.is_finite() {
                    low = low.min(value);
                    high = high.max(value);
                }
            }
            let span = (high - low).max(EPS);
            for (index, p) in relative.iter().enumerate() {
                let (r1, r2) = match axis {
                    0 => (p.y, p.z),
                    1 => (p.x, p.z),
                    _ => (p.x, p.y),
                };
                let angle = r2.atan2(r1) - seam_rad;
                let u = angle.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
                let v = (axis_value(*p) - low) / span;
                let uv = Vec2::new(u, v);
                uvs[index] = if uv.is_finite() { uv } else { Vec2::ZERO };
            }
        }
        2 => {
            for (index, position) in work.positions.iter().enumerate() {
                let mut dir = *position - center;
                if axis == 0 {
                    dir = Vec3::new(dir.y, dir.x, dir.z);
                } else if axis == 2 {
                    dir = Vec3::new(dir.x, dir.z, dir.y);
                }
                let dir = dir.normalize_or_zero();
                let azimuth = dir.z.atan2(dir.x) - seam_rad;
                let u = azimuth.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
                let v = dir.y.clamp(-1.0, 1.0).acos() / std::f32::consts::PI;
                let uv = Vec2::new(u, v);
                uvs[index] = if uv.is_finite() { uv } else { Vec2::ZERO };
            }
        }
        3 => {
            let forward = (camera_target - camera_pos).normalize_or(Vec3::NEG_Z);
            let up = if forward.y.abs() > 0.99 {
                Vec3::X
            } else {
                Vec3::Y
            };
            let right = forward.cross(up).normalize_or(Vec3::X);
            let up = right.cross(forward).normalize_or(Vec3::Y);
            let fov = camera_fov.clamp(1.0, 179.0).to_radians();
            let tan = (fov * 0.5).tan().max(1e-4);
            for (index, position) in work.positions.iter().enumerate() {
                let relative = *position - camera_pos;
                let depth = relative.dot(forward);
                if depth <= EPS {
                    uvs[index] = Vec2::new(0.5, 0.5);
                    continue;
                }
                let x = relative.dot(right) / (depth * tan);
                let y = relative.dot(up) / (depth * tan);
                let uv = Vec2::new(0.5 + 0.5 * x, 0.5 + 0.5 * y);
                uvs[index] = if uv.is_finite() {
                    Vec2::new(uv.x.clamp(0.0, 1.0), uv.y.clamp(0.0, 1.0))
                } else {
                    Vec2::new(0.5, 0.5)
                };
            }
        }
        _ => {
            // Box projection: each point belongs to one of six face buckets
            // (cut apart above); normalise each face into its own atlas cell.
            let mut point_bucket = vec![usize::MAX; work.point_count()];
            for index in 0..tri_count(&work) {
                let Some(tri) = tri_at(&work, index) else {
                    continue;
                };
                let bucket = triangle_bucket(&work, tri);
                for &point in &tri {
                    if let Some(slot) = point_bucket.get_mut(point as usize) {
                        *slot = bucket;
                    }
                }
            }
            let mut mins = [Vec2::splat(f32::INFINITY); 6];
            let mut maxs = [Vec2::splat(f32::NEG_INFINITY); 6];
            for (index, position) in work.positions.iter().enumerate() {
                let bucket = point_bucket[index];
                if bucket >= 6 {
                    continue;
                }
                let pair = box_planar(*position - center, bucket);
                if pair.is_finite() {
                    mins[bucket] = mins[bucket].min(pair);
                    maxs[bucket] = maxs[bucket].max(pair);
                }
            }
            let inset = 0.01_f32;
            for (index, position) in work.positions.iter().enumerate() {
                let bucket = point_bucket[index];
                let bucket = if bucket < 6 { bucket } else { 0 };
                let pair = box_planar(*position - center, bucket);
                let min = mins[bucket];
                let size = (maxs[bucket] - min).max(Vec2::splat(EPS));
                let local = if pair.is_finite() {
                    ((pair - min) / size).clamp(Vec2::ZERO, Vec2::ONE)
                } else {
                    Vec2::splat(0.5)
                };
                let (cell_x, cell_y) = box_cell(bucket);
                let cell_w = 1.0 / 3.0;
                let cell_h = 0.5;
                uvs[index] = Vec2::new(
                    cell_x + inset + local.x * (cell_w - 2.0 * inset),
                    cell_y + inset + local.y * (cell_h - 2.0 * inset),
                );
            }
        }
    }
    if cut_seam && matches!(mode, 1 | 2) {
        // Split the wrap seam into a continuous chart and fit u back to 0..1.
        let (split, mut split_uvs) = split_wrap_seam(&work, &uvs);
        work = split;
        let mut min_u = f32::INFINITY;
        let mut max_u = f32::NEG_INFINITY;
        for uv in &split_uvs {
            if uv.x.is_finite() {
                min_u = min_u.min(uv.x);
                max_u = max_u.max(uv.x);
            }
        }
        if min_u.is_finite() && max_u > min_u + 1e-6 {
            for uv in &mut split_uvs {
                uv.x = ((uv.x - min_u) / (max_u - min_u)).clamp(0.0, 1.0);
            }
        }
        uvs = split_uvs;
    }
    let column: Vec<Vec3> = uvs
        .iter()
        .map(|uv| {
            let uv = transform_uv(*uv, scale, rotation);
            Vec3::new(uv.x, uv.y, 0.0)
        })
        .collect();
    let mut out = work;
    out.attributes
        .vectors
        .insert(name.trim().to_string(), column);
    out
}

/// Project UVs from the geometry. Planar, cylindrical, spherical and camera
/// modes without seam cuts, kept for callers that do not need the seam
/// controls of [`uv_project_with`].
pub fn uv_project(
    src: &Geometry,
    name: &str,
    mode: usize,
    axis: usize,
    center: Vec3,
    scale: Vec2,
    rotation: f32,
    camera_pos: Vec3,
    camera_target: Vec3,
    camera_fov: f32,
) -> Geometry {
    uv_project_with(
        src,
        name,
        mode,
        axis,
        center,
        scale,
        rotation,
        camera_pos,
        camera_target,
        camera_fov,
        false,
        180.0,
        "",
        45.0,
    )
}

// ---- UV Unwrap / Flatten ---------------------------------------------------

/// True when the island is closed: every triangle edge is shared by two
/// triangles of the island.
fn island_is_closed(src: &Geometry, island: &Island) -> bool {
    let mut incidence: HashMap<[u32; 2], usize> = HashMap::new();
    let mut count = 0usize;
    for &index in &island.tris {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        count += 1;
        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if u != v {
                *incidence.entry(edge_key(u, v)).or_insert(0) += 1;
            }
        }
    }
    count >= 4 && incidence.values().all(|&uses| uses == 2)
}

/// Sphere check for the geodesic unwrap: the island's points sit on one
/// sphere around their centroid within 20 % of the mean radius.
fn sphere_shape(src: &Geometry, island: &Island) -> Option<(Vec3, f32)> {
    if island.points.len() < 8 || island.tris.len() < 6 {
        return None;
    }
    let mut center = Vec3::ZERO;
    let mut count = 0.0_f32;
    for &point in &island.points {
        if let Some(position) = src.positions.get(point as usize) {
            center += *position;
            count += 1.0;
        }
    }
    if count < 8.0 {
        return None;
    }
    center /= count;
    let mut radii = Vec::with_capacity(island.points.len());
    for &point in &island.points {
        let position = src.positions.get(point as usize).copied()?;
        radii.push(position.distance(center));
    }
    let mean = radii.iter().sum::<f32>() / radii.len() as f32;
    if !mean.is_finite() || mean < 1e-5 {
        return None;
    }
    if radii
        .iter()
        .any(|radius| (*radius - mean).abs() > mean * 0.2)
    {
        return None;
    }
    Some((center, mean))
}

struct WeldedIsland {
    /// Welded vertex id for every original point index (0 for points outside).
    ids: Vec<usize>,
    positions: Vec<Vec3>,
    /// Original point lists for each welded vertex.
    members: Vec<Vec<u32>>,
}

fn weld_island(src: &Geometry, island: &Island, radius: f32) -> WeldedIsland {
    let tolerance = (radius * 1e-4).max(1e-7);
    let mut lookup: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut ids = vec![0usize; src.point_count()];
    let mut positions: Vec<Vec3> = Vec::new();
    let mut members: Vec<Vec<u32>> = Vec::new();
    for &point in &island.points {
        let Some(position) = src.positions.get(point as usize).copied() else {
            continue;
        };
        let key = (
            (position.x / tolerance).round() as i64,
            (position.y / tolerance).round() as i64,
            (position.z / tolerance).round() as i64,
        );
        let id = *lookup.entry(key).or_insert_with(|| {
            positions.push(position);
            members.push(Vec::new());
            positions.len() - 1
        });
        ids[point as usize] = id;
        members[id].push(point);
    }
    WeldedIsland {
        ids,
        positions,
        members,
    }
}

fn welded_adjacency(
    src: &Geometry,
    island: &Island,
    weld: &WeldedIsland,
) -> Vec<Vec<(usize, f32)>> {
    let mut adjacency: Vec<Vec<(usize, f32)>> = vec![Vec::new(); weld.positions.len()];
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    for &index in &island.tris {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        let ids = [
            weld.ids[tri[0] as usize],
            weld.ids[tri[1] as usize],
            weld.ids[tri[2] as usize],
        ];
        for (a, b) in [(ids[0], ids[1]), (ids[1], ids[2]), (ids[2], ids[0])] {
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            if !seen.insert(key) {
                continue;
            }
            let weight = weld.positions[a].distance(weld.positions[b]);
            adjacency[a].push((b, weight.max(1e-7)));
            adjacency[b].push((a, weight.max(1e-7)));
        }
    }
    adjacency
}

/// Shortest edge path over the welded island graph: returns the welded vertex
/// path from the north pole (highest point) to its geodesic antipode plus the
/// distance of every welded vertex from the north pole.
fn geodesic_pole_path(
    island: &Island,
    weld: &WeldedIsland,
    adjacency: &[Vec<(usize, f32)>],
) -> Option<(Vec<usize>, Vec<f32>)> {
    let count = weld.positions.len();
    if count < 4 || island.tris.len() < 4 {
        return None;
    }
    let north = (0..count).max_by(|a, b| {
        weld.positions[*a]
            .y
            .partial_cmp(&weld.positions[*b].y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.cmp(a))
    })?;
    let mut distance = vec![f32::INFINITY; count];
    let mut parent = vec![usize::MAX; count];
    let mut heap: std::collections::BinaryHeap<std::cmp::Reverse<(u32, usize)>> =
        std::collections::BinaryHeap::new();
    distance[north] = 0.0;
    heap.push(std::cmp::Reverse((0.0_f32.to_bits(), north)));
    while let Some(std::cmp::Reverse((bits, node))) = heap.pop() {
        let dist = f32::from_bits(bits);
        if dist > distance[node] + 1e-7 {
            continue;
        }
        for &(next, weight) in &adjacency[node] {
            let candidate = dist + weight;
            if candidate + 1e-6 < distance[next] {
                distance[next] = candidate;
                parent[next] = node;
                heap.push(std::cmp::Reverse((candidate.to_bits(), next)));
            }
        }
    }
    let (south, &farthest) = distance
        .iter()
        .enumerate()
        .filter(|(_, value)| value.is_finite())
        .max_by(|(a_idx, a), (b_idx, b)| {
            a.partial_cmp(b)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b_idx.cmp(a_idx))
        })?;
    if !farthest.is_finite() || farthest < 1e-4 {
        return None;
    }
    let mut path = Vec::new();
    let mut current = south;
    let mut guard = 0;
    while current != usize::MAX && guard <= count {
        path.push(current);
        if current == north {
            break;
        }
        current = parent[current];
        guard += 1;
    }
    if path.last().copied() != Some(north) {
        return None;
    }
    path.reverse();
    Some((path, distance))
}

/// Cut edges (in original point indices) along the geodesic pole-to-pole path
/// of a closed sphere island. Writing these into the seam group and cutting
/// turns the closed sphere into a disk before the geodesic unwrap runs.
fn geodesic_cut_edges(src: &Geometry, island: &Island) -> Vec<[u32; 2]> {
    let Some((_center, radius)) = sphere_shape(src, island) else {
        return Vec::new();
    };
    let weld = weld_island(src, island, radius);
    let adjacency = welded_adjacency(src, island, &weld);
    let Some((path, _)) = geodesic_pole_path(island, &weld, &adjacency) else {
        return Vec::new();
    };
    let mut path_edges: HashSet<(usize, usize)> = HashSet::new();
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        path_edges.insert(if a < b { (a, b) } else { (b, a) });
    }
    let mut edges: Vec<[u32; 2]> = Vec::new();
    for &index in &island.tris {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if u == v {
                continue;
            }
            let a = weld.ids[u as usize];
            let b = weld.ids[v as usize];
            let key = if a < b { (a, b) } else { (b, a) };
            if path_edges.contains(&key) {
                edges.push(edge_key(u, v));
            }
        }
    }
    edges.sort_unstable();
    edges.dedup();
    edges
}

/// Geodesic sphere unwrap for one open island.
///
/// The island is welded by position, the north pole is the highest point, the
/// geodesic distance from it (Dijkstra over mesh edges) gives `v` in world
/// length units, and the azimuth around the pole axis is propagated over the
/// island topology so `u` stays continuous across the whole chart (range
/// 2*pi, also in world length units). The chart is therefore a 2:1 strip that
/// the even-density packer can place with no LSCM blob and little distortion.
fn geodesic_sphere_island(src: &Geometry, island: &Island) -> Option<HashMap<u32, Vec2>> {
    let (center, radius) = sphere_shape(src, island)?;
    if island_is_closed(src, island) {
        return None;
    }
    let weld = weld_island(src, island, radius);
    let adjacency_w = welded_adjacency(src, island, &weld);
    let (_path, distance) = geodesic_pole_path(island, &weld, &adjacency_w)?;
    let max_distance = distance
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .fold(0.0_f32, f32::max);
    if max_distance < radius * 1.2 {
        return None;
    }
    let north = (0..weld.positions.len())
        .filter(|index| distance[*index].is_finite())
        .max_by(|a, b| {
            weld.positions[*a]
                .y
                .partial_cmp(&weld.positions[*b].y)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.cmp(a))
        })?;
    let axis = (weld.positions[north] - center).normalize_or(Vec3::Y);
    let e1 = if axis.x.abs() < 0.9 {
        axis.cross(Vec3::X)
    } else {
        axis.cross(Vec3::Z)
    }
    .normalize_or(Vec3::X);
    let e2 = axis.cross(e1).normalize_or(Vec3::Z);
    let tau = std::f32::consts::TAU;
    let half = std::f32::consts::PI;
    let wrap = |mut delta: f32| {
        while delta > half {
            delta -= tau;
        }
        while delta <= -half {
            delta += tau;
        }
        delta
    };
    let azimuth = |point: u32| -> f32 {
        let relative = src.positions.get(point as usize).copied().unwrap_or(center) - center;
        relative.dot(e2).atan2(relative.dot(e1))
    };
    let polar = |point: u32| -> bool {
        let relative = src.positions.get(point as usize).copied().unwrap_or(center) - center;
        (relative - axis * relative.dot(axis)).length() < radius * 0.02
    };
    // Adjacency over the original (cut) island points.
    let mut adjacency: HashMap<u32, Vec<u32>> = HashMap::new();
    for &index in &island.tris {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if a != b {
                adjacency.entry(a).or_default().push(b);
                adjacency.entry(b).or_default().push(a);
            }
        }
    }
    let root = island.points.iter().copied().find(|point| !polar(*point))?;
    let mut u: HashMap<u32, f32> = HashMap::new();
    let mut queue: VecDeque<u32> = VecDeque::new();
    u.insert(root, azimuth(root));
    queue.push_back(root);
    while let Some(point) = queue.pop_front() {
        let Some(current) = u.get(&point).copied() else {
            continue;
        };
        if let Some(neighbors) = adjacency.get(&point) {
            for &next in neighbors {
                if polar(next) || u.contains_key(&next) {
                    continue;
                }
                let value = current + wrap(azimuth(next) - azimuth(point));
                u.insert(next, value);
                queue.push_back(next);
            }
        }
    }
    // Polar vertices (exact pole duplicates) take the mean of their non-polar
    // neighbours so every fan triangle stays continuous.
    for &point in &island.points {
        if !polar(point) || u.contains_key(&point) {
            continue;
        }
        if let Some(neighbors) = adjacency.get(&point) {
            let mut sum = 0.0_f32;
            let mut count = 0.0_f32;
            for &next in neighbors {
                if let Some(value) = u.get(&next) {
                    sum += *value;
                    count += 1.0;
                }
            }
            if count > 0.0 {
                u.insert(point, sum / count);
            }
        }
    }
    if u.len() < island.points.len() {
        return None;
    }
    let mut min_u = f32::INFINITY;
    let mut max_u = f32::NEG_INFINITY;
    for &value in u.values() {
        if value.is_finite() {
            min_u = min_u.min(value);
            max_u = max_u.max(value);
        }
    }
    if !min_u.is_finite() || !max_u.is_finite() || max_u - min_u < tau * 0.6 {
        return None;
    }
    let mut chart: HashMap<u32, Vec2> = HashMap::with_capacity(island.points.len());
    for &point in &island.points {
        let id = weld.ids[point as usize];
        let v = distance
            .get(id)
            .copied()
            .filter(|value| value.is_finite())?;
        let arc = (u.get(&point).copied()? - min_u) * radius;
        chart.insert(point, Vec2::new(arc, v));
    }
    Some(chart)
}

fn unwrap_island_chart(src: &Geometry, island: &Island, method: usize) -> HashMap<u32, Vec2> {
    if method == 3 || method == 0 {
        if let Some(chart) = geodesic_sphere_island(src, island) {
            return chart;
        }
    }
    let lscm_ok = method != 2;
    if lscm_ok {
        if let Some(chart) = lscm_island(src, island) {
            return chart;
        }
    }
    unfold_island(src, island)
}

fn island_relax(
    charts: &mut [HashMap<u32, Vec2>],
    islands: &[Island],
    geo: &Geometry,
    loops: usize,
    strength: f32,
) {
    for (island, chart) in islands.iter().zip(charts.iter_mut()) {
        if island.tris.len() < 2 {
            continue;
        }
        let edges = island_edge_map(geo, island);
        let mut adjacency: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut boundary: HashSet<u32> = HashSet::new();
        for (key, tris) in &edges {
            if tris.len() == 1 {
                boundary.insert(key[0]);
                boundary.insert(key[1]);
            } else {
                adjacency.entry(key[0]).or_default().push(key[1]);
                adjacency.entry(key[1]).or_default().push(key[0]);
            }
        }
        for _ in 0..loops {
            let previous = chart.clone();
            for (&point, neighbours) in &adjacency {
                if boundary.contains(&point) || neighbours.is_empty() {
                    continue;
                }
                let Some(&current) = previous.get(&point) else {
                    continue;
                };
                let mut sum = Vec2::ZERO;
                let mut count = 0.0_f32;
                for neighbour in neighbours {
                    if let Some(uv) = previous.get(neighbour) {
                        sum += *uv;
                        count += 1.0;
                    }
                }
                if count > 0.0 {
                    chart.insert(point, current.lerp(sum / count, strength));
                }
            }
        }
    }
}

fn seams_or_auto(src: &Geometry, seam_group: &str) -> (Vec<[u32; 2]>, bool) {
    let existing = src
        .edge_groups
        .edges
        .get(seam_name(seam_group))
        .cloned()
        .unwrap_or_default();
    if !existing.is_empty() {
        return (existing, false);
    }
    let auto = auto_seams(src, 45.0);
    let generated = !auto.is_empty();
    (auto, generated)
}

/// Unwrap UVs per island. Seams come from the edge group `seam_group`; when
/// the group is empty an automatic seam is generated and saved. `method`:
/// 0 geodesic sphere for sphere-like islands, then LSCM with angle fallback;
/// 1 LSCM preferred; 2 angle-based only; 3 geodesic sphere unwrap (falls back
/// to LSCM for other shapes). Closed sphere islands are cut pole to pole
/// along the geodesic shortest path first. Every island keeps its texel
/// density (UV area matches 3D area) and the packer places all islands with
/// one shared scale into 0..1.
pub fn uv_unwrap(src: &Geometry, name: &str, seam_group: &str, method: usize) -> Geometry {
    let mut out = src.clone();
    if name.trim().is_empty() || src.point_count() == 0 || tri_count(src) == 0 {
        return out;
    }
    let seam_name = seam_name(seam_group);
    let (seams, _generated) = seams_or_auto(src, seam_group);
    let (mut cut, mut mapped) = cut_along_seams(src, seam_name, &seams);
    if !mapped.is_empty() {
        cut.edge_groups
            .edges
            .insert(seam_name.to_string(), mapped.clone());
    }
    let mut seam_lookup: HashSet<[u32; 2]> = mapped.iter().copied().collect();
    let mut islands = build_islands(&cut, &seam_lookup);
    if islands.is_empty() {
        return cut;
    }
    // Closed sphere islands have no boundary: cut them pole to pole along the
    // geodesic path so the azimuth can be laid out continuously.
    if matches!(method, 0 | 3) {
        let extra: Vec<[u32; 2]> = islands
            .iter()
            .filter(|island| island_is_closed(&cut, island) && sphere_shape(&cut, island).is_some())
            .flat_map(|island| geodesic_cut_edges(&cut, island))
            .collect();
        if !extra.is_empty() {
            let mut all = seams.clone();
            all.extend(extra);
            all.sort_unstable();
            all.dedup();
            let (mut cut_again, mapped_again) = cut_along_seams(&cut, seam_name, &all);
            if !mapped_again.is_empty() {
                cut_again
                    .edge_groups
                    .edges
                    .insert(seam_name.to_string(), mapped_again.clone());
            }
            cut = cut_again;
            mapped = mapped_again;
            seam_lookup = mapped.iter().copied().collect();
            islands = build_islands(&cut, &seam_lookup);
            if islands.is_empty() {
                return cut;
            }
        }
    }
    let mut charts: Vec<HashMap<u32, Vec2>> = islands
        .iter()
        .map(|island| unwrap_island_chart(&cut, island, method))
        .collect();
    if !pack_charts_even(&cut, &islands, &mut charts, 0.01, false, Vec2::ONE, false) {
        return cut;
    }
    write_charts(&mut cut, name, &islands, &charts);
    out = cut;
    out
}

/// Flatten UVs per island into the plane: angle-based unfolding followed by
/// `iterations` relaxation passes on the interior. Seams follow `seam_group`;
/// a closed mesh with no seams gets an automatic seam cut. Islands are packed
/// into 0..1.
pub fn uv_flatten(src: &Geometry, name: &str, seam_group: &str, iterations: i32) -> Geometry {
    let mut out = src.clone();
    if name.trim().is_empty() || src.point_count() == 0 || tri_count(src) == 0 {
        return out;
    }
    let seam_name = seam_name(seam_group);
    let (seams, _generated) = seams_or_auto(src, seam_group);
    let (mut cut, mapped) = cut_along_seams(src, seam_name, &seams);
    if !mapped.is_empty() {
        cut.edge_groups
            .edges
            .insert(seam_name.to_string(), mapped.clone());
    }
    let seam_lookup: HashSet<[u32; 2]> = mapped.iter().copied().collect();
    let islands = build_islands(&cut, &seam_lookup);
    if islands.is_empty() {
        return cut;
    }
    let mut charts: Vec<HashMap<u32, Vec2>> = islands
        .iter()
        .map(|island| unfold_island(&cut, island))
        .collect();
    let passes = iterations.clamp(1, 64) as usize * 2;
    island_relax(&mut charts, &islands, &cut, passes, 0.35);
    if !pack_charts_even(&cut, &islands, &mut charts, 0.02, false, Vec2::ONE, false) {
        return cut;
    }
    write_charts(&mut cut, name, &islands, &charts);
    out = cut;
    out
}

// ---- UV Relax and Smooth ---------------------------------------------------

fn adjacency_for_islands(
    geo: &Geometry,
    islands: &[Island],
    seams: &HashSet<[u32; 2]>,
) -> (Vec<Vec<u32>>, Vec<bool>) {
    let count = geo.point_count();
    let mut adjacency: Vec<Vec<u32>> = vec![Vec::new(); count];
    let mut boundary = vec![false; count];
    for island in islands {
        let map = island_edge_map(geo, island);
        for (key, tris) in &map {
            if seams.contains(key) {
                continue;
            }
            if tris.len() == 1 {
                boundary[key[0] as usize] = true;
                boundary[key[1] as usize] = true;
            } else {
                adjacency[key[0] as usize].push(key[1]);
                adjacency[key[1] as usize].push(key[0]);
            }
        }
    }
    for list in &mut adjacency {
        list.sort_unstable();
        list.dedup();
    }
    (adjacency, boundary)
}

/// Relax UVs with Laplacian smoothing inside each island (never across seams)
/// while pinning island boundaries. `strength` is the blend per pass (0..1).
pub fn uv_relax(
    src: &Geometry,
    name: &str,
    seam_group: &str,
    iterations: i32,
    strength: f32,
) -> Geometry {
    if name.trim().is_empty() || src.point_count() == 0 {
        return src.clone();
    }
    if !src.attributes.vectors.contains_key(name.trim()) {
        return uv_relax(
            &uv_unwrap(src, name, seam_group, 0),
            name,
            seam_group,
            iterations,
            strength,
        );
    }
    let mut out = src.clone();
    let mut uvs = stored(&out, name);
    let seams = seam_set(&out, seam_group);
    let islands = build_islands(&out, &seams);
    let (adjacency, boundary) = adjacency_for_islands(&out, &islands, &seams);
    let strength = strength.clamp(0.0, 1.0);
    for _ in 0..iterations.clamp(1, 200) {
        let previous = uvs.clone();
        for (index, uv) in uvs.iter_mut().enumerate() {
            if boundary[index] || adjacency[index].is_empty() {
                continue;
            }
            let mut sum = Vec3::ZERO;
            let mut count = 0.0_f32;
            for neighbour in &adjacency[index] {
                if let Some(value) = previous.get(*neighbour as usize) {
                    sum += *value;
                    count += 1.0;
                }
            }
            if count > 0.0 {
                let average = sum / count;
                let blended = previous[index].lerp(average, strength);
                if blended.is_finite() {
                    *uv = Vec3::new(blended.x, blended.y, 0.0);
                }
            }
        }
    }
    for uv in &mut uvs {
        let clamped = clamp_unit(Vec2::new(uv.x, uv.y));
        *uv = Vec3::new(clamped.x, clamped.y, 0.0);
    }
    write_uvs(&mut out, name, &uvs);
    out
}

/// Taubin λ/μ smoothing of UVs: removes high-frequency distortion without
/// shrinking the chart. Seams in the `seams` edge group are not crossed.
pub fn uv_smooth(src: &Geometry, name: &str, iterations: i32, strength: f32) -> Geometry {
    let mut out = src.clone();
    if name.trim().is_empty() || src.point_count() == 0 {
        return out;
    }
    let Some(mut uvs) = out.attributes.vectors.get(name.trim()).cloned() else {
        return out;
    };
    if uvs.len() < src.point_count() {
        uvs.resize(src.point_count(), Vec3::ZERO);
    }
    let seams = seam_set(&out, "seams");
    let mut adjacency: Vec<Vec<u32>> = vec![Vec::new(); src.point_count()];
    for index in 0..tri_count(src) {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if u == v || seams.contains(&edge_key(u, v)) {
                continue;
            }
            adjacency[u as usize].push(v);
            adjacency[v as usize].push(u);
        }
    }
    for list in &mut adjacency {
        list.sort_unstable();
        list.dedup();
    }
    let lambda = (strength.clamp(0.01, 1.0) * 0.5).min(0.75);
    let mu = -lambda * 1.02;
    let smooth_pass = |uvs: &mut Vec<Vec3>, factor: f32| {
        let previous = uvs.clone();
        for (index, uv) in uvs.iter_mut().enumerate() {
            let neighbours = &adjacency[index];
            if neighbours.is_empty() {
                continue;
            }
            let mut sum = Vec3::ZERO;
            for neighbour in neighbours {
                sum += previous[*neighbour as usize];
            }
            let average = sum / neighbours.len() as f32;
            let next = previous[index] + (average - previous[index]) * factor;
            if next.is_finite() {
                *uv = Vec3::new(next.x, next.y, 0.0);
            }
        }
    };
    for _ in 0..iterations.clamp(1, 200) {
        smooth_pass(&mut uvs, lambda);
        smooth_pass(&mut uvs, mu);
    }
    write_uvs(&mut out, name, &uvs);
    out
}

// ---- UV Stitch -------------------------------------------------------------

fn position_key(point: Vec3) -> (i64, i64, i64) {
    (
        (point.x * 1000.0).round() as i64,
        (point.y * 1000.0).round() as i64,
        (point.z * 1000.0).round() as i64,
    )
}

/// Stitch UV islands across seams whose UV gap is at most `threshold`. Island
/// charts are translated so their seam points meet, stitched seams are removed
/// from the seam group, and the result is clamped to 0..1.
pub fn uv_stitch(src: &Geometry, name: &str, seam_group: &str, threshold: f32) -> Geometry {
    let mut out = src.clone();
    if name.trim().is_empty() || src.point_count() == 0 {
        return out;
    }
    let Some(mut uvs) = out.attributes.vectors.get(name.trim()).cloned() else {
        return out;
    };
    if uvs.len() < src.point_count() {
        uvs.resize(src.point_count(), Vec3::ZERO);
    }
    let seam_name = seam_name(seam_group);
    let seams = out
        .edge_groups
        .edges
        .get(seam_name)
        .cloned()
        .unwrap_or_default();
    if seams.is_empty() {
        return out;
    }
    let threshold = threshold.max(0.0);
    let seam_lookup: HashSet<[u32; 2]> = seams.iter().copied().collect();
    let islands = build_islands(&out, &seam_lookup);
    if islands.is_empty() {
        return out;
    }
    let mut tri_island = vec![usize::MAX; tri_count(&out)];
    for (index, island) in islands.iter().enumerate() {
        for &tri in &island.tris {
            tri_island[tri] = index;
        }
    }
    let mut edge_tris: HashMap<[u32; 2], Vec<usize>> = HashMap::new();
    for index in 0..tri_count(&out) {
        let Some(tri) = tri_at(&out, index) else {
            continue;
        };
        for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if u != v {
                edge_tris.entry(edge_key(u, v)).or_default().push(index);
            }
        }
    }
    let mut links: Vec<(usize, usize, Vec2)> = Vec::new();
    let mut remove: HashSet<[u32; 2]> = HashSet::new();
    let mut welds: Vec<(u32, u32)> = Vec::new();
    let mut boundary_groups: HashMap<((i64, i64, i64), (i64, i64, i64)), Vec<([u32; 2], usize)>> =
        HashMap::new();
    for edge in &seams {
        let key = edge_key(edge[0], edge[1]);
        let tris = edge_tris.get(&key).cloned().unwrap_or_default();
        if tris.len() >= 2 {
            let a = tri_island[tris[0]];
            let b = tri_island[tris[1]];
            if a != usize::MAX && b != usize::MAX && a != b && threshold >= 0.0 {
                links.push((a, b, Vec2::ZERO));
                remove.insert(key);
            }
            continue;
        }
        let Some(&tri) = tris.first() else {
            continue;
        };
        let island = tri_island[tri];
        if island == usize::MAX {
            continue;
        }
        let pa = position_key(out.positions[edge[0] as usize]);
        let pb = position_key(out.positions[edge[1] as usize]);
        let segment = if pa <= pb { (pa, pb) } else { (pb, pa) };
        boundary_groups
            .entry(segment)
            .or_default()
            .push((key, island));
    }
    for members in boundary_groups.values() {
        if members.len() < 2 {
            continue;
        }
        for first in 0..members.len() {
            for second in first + 1..members.len() {
                let ([a, b], ia) = members[first];
                let ([c, d], ib) = members[second];
                if ia == ib {
                    continue;
                }
                // Both endpoint orders are tried; the smaller UV gap wins.
                let options = [([a, b], [c, d]), ([a, b], [d, c])];
                let mut best: Option<(f32, Vec2, [u32; 2], [u32; 2])> = None;
                for (left, right) in options {
                    let uva0 = Vec2::new(uvs[left[0] as usize].x, uvs[left[0] as usize].y);
                    let uvb0 = Vec2::new(uvs[left[1] as usize].x, uvs[left[1] as usize].y);
                    let uva1 = Vec2::new(uvs[right[0] as usize].x, uvs[right[0] as usize].y);
                    let uvb1 = Vec2::new(uvs[right[1] as usize].x, uvs[right[1] as usize].y);
                    let gap = (uva0 - uva1).length().max((uvb0 - uvb1).length());
                    let delta = ((uva0 - uva1) + (uvb0 - uvb1)) * 0.5;
                    if best.is_none_or(|(current, _, _, _)| gap < current) {
                        best = Some((gap, delta, left, right));
                    }
                }
                if let Some((gap, delta, left, right)) = best {
                    if gap <= threshold + 1e-5 && delta.is_finite() {
                        links.push((ia, ib, delta));
                        welds.push((left[0], right[0]));
                        welds.push((left[1], right[1]));
                        remove.insert(edge_key(a, b));
                        remove.insert(edge_key(c, d));
                    }
                }
            }
        }
    }
    if links.is_empty() {
        return out;
    }
    let mut adjacency: Vec<Vec<(usize, Vec2)>> = vec![Vec::new(); islands.len()];
    for (a, b, delta) in &links {
        adjacency[*a].push((*b, *delta));
        adjacency[*b].push((*a, -*delta));
    }
    let mut offsets: Vec<Option<Vec2>> = vec![None; islands.len()];
    for root in 0..islands.len() {
        if offsets[root].is_some() {
            continue;
        }
        offsets[root] = Some(Vec2::ZERO);
        let mut queue = VecDeque::from([root]);
        while let Some(current) = queue.pop_front() {
            let offset = offsets[current].unwrap_or(Vec2::ZERO);
            for &(neighbour, delta) in &adjacency[current] {
                if offsets[neighbour].is_none() {
                    offsets[neighbour] = Some(offset + delta);
                    queue.push_back(neighbour);
                }
            }
        }
    }
    for (index, island) in islands.iter().enumerate() {
        let offset = offsets[index].unwrap_or(Vec2::ZERO);
        if offset == Vec2::ZERO {
            continue;
        }
        for &point in &island.points {
            if let Some(uv) = uvs.get_mut(point as usize) {
                let moved = Vec2::new(uv.x, uv.y) + offset;
                if moved.is_finite() {
                    *uv = Vec3::new(moved.x, moved.y, 0.0);
                }
            }
        }
    }
    for uv in &mut uvs {
        let clamped = clamp_unit(Vec2::new(uv.x, uv.y));
        *uv = Vec3::new(clamped.x, clamped.y, 0.0);
    }
    write_uvs(&mut out, name, &uvs);
    let remaining: Vec<[u32; 2]> = seams
        .iter()
        .copied()
        .filter(|edge| !remove.contains(&edge_key(edge[0], edge[1])))
        .collect();
    if remaining.is_empty() {
        out.edge_groups.edges.remove(seam_name);
    } else {
        out.edge_groups
            .edges
            .insert(seam_name.to_string(), remaining);
    }
    if !welds.is_empty() {
        out = weld_points(&out, &welds, name);
    }
    out
}

/// Merge the duplicated points created when cutting along seams: the merged
/// point takes the average UV of its cluster and the representative's other
/// attributes. Triangles, point groups and edge groups are renumbered.
fn weld_points(src: &Geometry, welds: &[(u32, u32)], name: &str) -> Geometry {
    let count = src.point_count();
    if welds.is_empty() || count == 0 {
        return src.clone();
    }
    let mut parent: Vec<usize> = (0..count).collect();
    for &(a, b) in welds {
        if (a as usize) < count && (b as usize) < count && a != b {
            union(&mut parent, a as usize, b as usize);
        }
    }
    let mut new_of_root: HashMap<usize, u32> = HashMap::new();
    let mut remap = vec![u32::MAX; count];
    let mut sources: Vec<usize> = Vec::new();
    for index in 0..count {
        let root = find(&mut parent, index);
        let new = *new_of_root.entry(root).or_insert_with(|| {
            sources.push(index);
            (sources.len() - 1) as u32
        });
        remap[index] = new;
    }
    if sources.len() == count {
        return src.clone();
    }
    let mut out = src.clone();
    out.positions = sources
        .iter()
        .map(|old| src.positions.get(*old).copied().unwrap_or(Vec3::ZERO))
        .collect();
    out.normals = sources
        .iter()
        .map(|old| src.normals.get(*old).copied().unwrap_or(Vec3::Y))
        .collect();
    out.colors = sources
        .iter()
        .map(|old| src.colors.get(*old).copied().unwrap_or(Vec3::ONE))
        .collect();
    out.pscale = sources
        .iter()
        .map(|old| src.pscale.get(*old).copied().unwrap_or(1.0))
        .collect();
    out.attributes = duplicate_attributes(&src.attributes, &sources);
    if let Some(column) = src.attributes.vectors.get(name.trim()) {
        let mut sums = vec![Vec3::ZERO; sources.len()];
        let mut counts = vec![0.0_f32; sources.len()];
        for (old, slot) in remap.iter().enumerate() {
            if let Some(value) = column.get(old) {
                sums[*slot as usize] += *value;
                counts[*slot as usize] += 1.0;
            }
        }
        let averaged: Vec<Vec3> = sums
            .iter()
            .zip(&counts)
            .map(|(sum, count)| {
                if *count > 0.0 {
                    let clamped = clamp_unit(Vec2::new(sum.x / count, sum.y / count));
                    Vec3::new(clamped.x, clamped.y, 0.0)
                } else {
                    Vec3::ZERO
                }
            })
            .collect();
        out.attributes
            .vectors
            .insert(name.trim().to_string(), averaged);
    }
    let old_tris = tri_count(src);
    let mut indices = Vec::with_capacity(src.indices.len());
    let mut kept = 0usize;
    for index in 0..old_tris {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        let a = remap[tri[0] as usize];
        let b = remap[tri[1] as usize];
        let c = remap[tri[2] as usize];
        if a == b || b == c || c == a {
            continue;
        }
        indices.extend_from_slice(&[a, b, c]);
        kept += 1;
    }
    out.indices = indices;
    out.topology = None;
    if kept != old_tris {
        out.prim_attributes = Attributes::default();
        out.prim_groups.clear();
        out.vertex_attributes = Attributes::default();
        out.vertex_groups = Default::default();
    }
    out.groups.points.clear();
    for (group, members) in &src.groups.points {
        let mut mapped: Vec<u32> = members
            .iter()
            .filter_map(|member| remap.get(*member as usize).copied())
            .collect();
        mapped.sort_unstable();
        mapped.dedup();
        if !mapped.is_empty() {
            out.groups.points.insert(group.clone(), mapped);
        }
    }
    out.edge_groups.edges.clear();
    for (group, edges) in &src.edge_groups.edges {
        let mut mapped: Vec<[u32; 2]> = edges
            .iter()
            .filter_map(|edge| {
                let a = *remap.get(edge[0] as usize)?;
                let b = *remap.get(edge[1] as usize)?;
                (a != b).then(|| edge_key(a, b))
            })
            .collect();
        mapped.sort_unstable();
        mapped.dedup();
        if !mapped.is_empty() {
            out.edge_groups.edges.insert(group.clone(), mapped);
        }
    }
    out
}

// ---- UV Layout -------------------------------------------------------------

/// Find the islands of the current UV chart and pack them into 0..1.
/// `padding` (0..0.45) is the gap between islands; `pack == true` uses shelf
/// packing, `pack == false` a grid; `rotate_to_fit` turns tall islands 90
/// degrees before packing. With `keep_density` every island is first scaled to
/// the same UV-per-world-unit density and then packed with one shared scale,
/// so texel density stays even across islands; without it every island is
/// normalised to the same size (the old normalise behaviour). Missing UVs are
/// unwrapped first.
pub fn uv_layout_density(
    src: &Geometry,
    name: &str,
    seam_group: &str,
    padding: f32,
    pack: bool,
    rotate_to_fit: bool,
    keep_density: bool,
) -> Geometry {
    if name.trim().is_empty() || src.point_count() == 0 {
        return src.clone();
    }
    let base = if src.attributes.vectors.contains_key(name.trim()) {
        src.clone()
    } else {
        uv_unwrap(src, name, seam_group, 0)
    };
    let mut out = base.clone();
    let uvs = stored(&base, name);
    let seams = seam_set(&base, seam_group);
    let islands = build_islands(&base, &seams);
    if islands.is_empty() {
        return out;
    }
    let mut charts: Vec<HashMap<u32, Vec2>> = islands
        .iter()
        .map(|island| {
            let mut chart = HashMap::new();
            for &point in &island.points {
                let uv = uvs.get(point as usize).copied().unwrap_or(Vec3::ZERO);
                chart.insert(point, Vec2::new(uv.x, uv.y));
            }
            chart
        })
        .collect();
    let packed = if keep_density {
        pack_charts_even(
            &base,
            &islands,
            &mut charts,
            padding,
            rotate_to_fit,
            Vec2::ONE,
            !pack,
        )
    } else {
        pack_charts(&islands, &mut charts, padding, pack, rotate_to_fit)
    };
    if !packed {
        return out;
    }
    write_charts(&mut out, name, &islands, &charts);
    out
}

/// Pack the UV islands into 0..1 with even texel density.
pub fn uv_layout(
    src: &Geometry,
    name: &str,
    seam_group: &str,
    padding: f32,
    pack: bool,
    rotate_to_fit: bool,
) -> Geometry {
    uv_layout_density(src, name, seam_group, padding, pack, rotate_to_fit, true)
}

// ---- UV Noise ---------------------------------------------------------------

fn uv_noise_offset(noise_type: usize, seed: u32, position: Vec3, frequency: f32) -> (f32, f32) {
    use noise::NoiseFn;
    let coords = [
        (position.x * frequency + seed as f32 * 0.137) as f64,
        (position.y * frequency) as f64,
        (position.z * frequency) as f64,
    ];
    if noise_type == 1 {
        let make = |offset: u32| {
            noise::Worley::new(seed.wrapping_add(offset))
                .set_distance_function(noise::core::worley::distance_functions::euclidean)
                .set_return_type(noise::core::worley::ReturnType::Distance)
        };
        let first = 1.0 - 2.0 * (make(0).get(coords) as f32).clamp(0.0, 1.0);
        let second = 1.0 - 2.0 * (make(211).get(coords) as f32).clamp(0.0, 1.0);
        (first, second)
    } else {
        let first = noise::Perlin::new(seed).get(coords) as f32;
        let second = noise::Perlin::new(seed.wrapping_add(211)).get(coords) as f32;
        (first.clamp(-1.0, 1.0), second.clamp(-1.0, 1.0))
    }
}

fn uv_cell_origin(value: f32) -> f32 {
    let floor = value.floor();
    if value > 0.0 && (value - floor).abs() < 1e-5 {
        floor - 1.0
    } else {
        floor
    }
}

/// Move UVs with Perlin or Worley noise. The noise is sampled at the point
/// positions, so points at the same 3D location (seam duplicates) receive the
/// same move and the layout stays intact. `noise_type`: 0 Perlin, 1 Worley;
/// `amplitude` is in UV units; `frequency` scales the 3D position; `mask_u`
/// and `mask_v` choose which UV axes move. Each UV is clamped inside the tile
/// cell that owns it so nothing leaves its tile.
#[allow(clippy::too_many_arguments)]
pub fn uv_noise(
    src: &Geometry,
    name: &str,
    noise_type: usize,
    amplitude: f32,
    frequency: f32,
    seed: u32,
    mask_u: bool,
    mask_v: bool,
) -> Geometry {
    let mut out = src.clone();
    let name = name.trim();
    if name.is_empty()
        || src.point_count() == 0
        || !src.attributes.vectors.contains_key(name)
        || !amplitude.is_finite()
        || !frequency.is_finite()
    {
        return out;
    }
    if amplitude.abs() < 1e-9 {
        return out;
    }
    let mut uvs = stored(src, name);
    for (index, uv) in uvs.iter_mut().enumerate() {
        let position = src.positions.get(index).copied().unwrap_or(Vec3::ZERO);
        let (first, second) = uv_noise_offset(noise_type, seed, position, frequency);
        let cell_x = uv_cell_origin(uv.x);
        let cell_y = uv_cell_origin(uv.y);
        let mut moved = Vec2::new(
            if mask_u {
                uv.x + first * amplitude
            } else {
                uv.x
            },
            if mask_v {
                uv.y + second * amplitude
            } else {
                uv.y
            },
        );
        if !moved.is_finite() {
            moved = Vec2::new(uv.x, uv.y);
        }
        moved.x = moved.x.clamp(cell_x, cell_x + 1.0).clamp(0.0, 10.0);
        moved.y = moved.y.clamp(cell_y, cell_y + 1.0).clamp(0.0, 10.0);
        *uv = Vec3::new(moved.x, moved.y, 0.0);
    }
    write_uvs(&mut out, name, &uvs);
    out
}

// ---- UDIM tiles -------------------------------------------------------------

/// Pack island UVs into a `tiles_u` x `tiles_v` UDIM layout with one shared
/// texel density. Each tile is numbered `1001 + tile_u + 10 * tile_v` and its
/// UVs live in `[tile_u, tile_u + 1]` x `[tile_v, tile_v + 1]`. Islands never
/// cross a tile boundary.
///
/// The point attribute `udim` (integer) stores the tile number of each point.
/// Detail attributes record the layout for the viewport and exporter:
/// `udim_tiles_u`, `udim_tiles_v`, `udim_tile_count` (integers) and
/// `udim_tiles` (sorted tile numbers as strings). Missing UVs are unwrapped
/// first.
pub fn udim_tiles(
    src: &Geometry,
    name: &str,
    seam_group: &str,
    tiles_u: i32,
    tiles_v: i32,
    padding: f32,
) -> Geometry {
    if name.trim().is_empty() || src.point_count() == 0 {
        return src.clone();
    }
    let name = name.trim();
    let tiles_u = tiles_u.clamp(1, 10) as usize;
    let tiles_v = tiles_v.clamp(1, 10) as usize;
    let base = if src.attributes.vectors.contains_key(name) {
        src.clone()
    } else {
        uv_unwrap(src, name, seam_group, 0)
    };
    let mut out = base.clone();
    if tri_count(&base) == 0 {
        return out;
    }
    let uvs = stored(&base, name);
    let seams = seam_set(&base, seam_group);
    let islands = build_islands(&base, &seams);
    if islands.is_empty() {
        return out;
    }
    let mut charts: Vec<HashMap<u32, Vec2>> = islands
        .iter()
        .map(|island| {
            let mut chart = HashMap::new();
            for &point in &island.points {
                let uv = uvs.get(point as usize).copied().unwrap_or(Vec3::ZERO);
                chart.insert(point, Vec2::new(uv.x, uv.y));
            }
            chart
        })
        .collect();
    let atlas = Vec2::new(tiles_u as f32, tiles_v as f32);
    if !pack_udim_charts(&base, &islands, &mut charts, padding, tiles_u, tiles_v) {
        return out;
    }
    write_charts_atlas(&mut out, name, &islands, &charts, atlas);
    let final_uvs = stored(&out, name);
    let mut point_udim: Vec<i32> = Vec::with_capacity(out.point_count());
    let mut used: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
    for uv in &final_uvs {
        let cell_u = (uv.x.floor() as i32).clamp(0, tiles_u as i32 - 1) as u32;
        let cell_v = (uv.y.floor() as i32).clamp(0, tiles_v as i32 - 1) as u32;
        let number = 1001 + cell_u + 10 * cell_v;
        used.insert(number);
        point_udim.push(number as i32);
    }
    for triangle in out.indices.chunks_exact(3) {
        let get = |point: u32| final_uvs.get(point as usize).copied().unwrap_or(Vec3::ZERO);
        let center = (get(triangle[0]) + get(triangle[1]) + get(triangle[2])) / 3.0;
        used.insert(crate::uv_bake::uv_tile_number(Vec2::new(
            center.x, center.y,
        )));
    }
    out.attributes.ints.insert("udim".to_string(), point_udim);
    let used_text: Vec<String> = used.iter().map(|number| number.to_string()).collect();
    out.detail_attributes
        .ints
        .insert("udim_tiles_u".to_string(), vec![tiles_u as i32]);
    out.detail_attributes
        .ints
        .insert("udim_tiles_v".to_string(), vec![tiles_v as i32]);
    out.detail_attributes
        .ints
        .insert("udim_tile_count".to_string(), vec![used.len() as i32]);
    out.detail_attributes
        .string_arrays
        .insert("udim_tiles".to_string(), vec![used_text]);
    out
}

/// The UDIM tile layout of a geometry: tile counts and the used tile numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UdimLayout {
    pub tiles_u: u32,
    pub tiles_v: u32,
    pub tiles: Vec<u32>,
}

/// Read the UDIM layout from the detail attributes written by `udim_tiles`,
/// falling back to the tile numbers inferred from the UVs when the detail
/// attributes are absent. Returns `None` for a plain single-tile UV layout.
pub fn udim_layout(geometry: &Geometry) -> Option<UdimLayout> {
    let declared = geometry
        .detail_attributes
        .string_arrays
        .get("udim_tiles")
        .and_then(|columns| columns.first());
    let declared_u = geometry
        .detail_attributes
        .ints
        .get("udim_tiles_u")
        .and_then(|values| values.first())
        .copied()
        .unwrap_or(0)
        .max(0) as u32;
    let declared_v = geometry
        .detail_attributes
        .ints
        .get("udim_tiles_v")
        .and_then(|values| values.first())
        .copied()
        .unwrap_or(0)
        .max(0) as u32;
    let mut tiles: Vec<u32> = declared
        .map(|list| {
            list.iter()
                .filter_map(|text| text.trim().parse::<u32>().ok())
                .collect()
        })
        .unwrap_or_default();
    let has_metadata = declared.is_some() || declared_u > 0 || declared_v > 0;
    if !has_metadata {
        // UVs outside 0..1 on an ordinary layout are not UDIM tiles.
        return None;
    }
    if tiles.is_empty() {
        tiles = crate::uv_bake::mesh_uv_tiles(geometry, "uv");
    }
    if tiles.is_empty() {
        return None;
    }
    tiles.sort_unstable();
    tiles.dedup();
    let max_u = tiles
        .iter()
        .map(|number| (number.saturating_sub(1001)) % 10 + 1)
        .max()
        .unwrap_or(1);
    let max_v = tiles
        .iter()
        .map(|number| (number.saturating_sub(1001)) / 10 + 1)
        .max()
        .unwrap_or(1);
    Some(UdimLayout {
        tiles_u: if declared_u > 0 { declared_u } else { max_u },
        tiles_v: if declared_v > 0 { declared_v } else { max_v },
        tiles,
    })
}

// ---- UV Transfer -----------------------------------------------------------

fn closest_on_triangle(point: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (f32, [f32; 3]) {
    let ab = b - a;
    let ac = c - a;
    let ap = point - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (point.distance_squared(a), [1.0, 0.0, 0.0]);
    }
    let bp = point - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (point.distance_squared(b), [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = (d1 / (d1 - d3)).clamp(0.0, 1.0);
        return ((point - (a + ab * v)).length_squared(), [1.0 - v, v, 0.0]);
    }
    let cp = point - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (point.distance_squared(c), [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = (d2 / (d2 - d6)).clamp(0.0, 1.0);
        return ((point - (a + ac * w)).length_squared(), [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = ((d4 - d3) / ((d4 - d3) + (d5 - d6))).clamp(0.0, 1.0);
        return (
            (point - (b + (c - b) * w)).length_squared(),
            [0.0, 1.0 - w, w],
        );
    }
    let denom = 1.0 / (va + vb + vc);
    let v = (vb * denom).clamp(0.0, 1.0);
    let w = (vc * denom).clamp(0.0, 1.0);
    let u = (1.0 - v - w).max(0.0);
    let closest = a * u + b * v + c * w;
    (point.distance_squared(closest), [u, v, w])
}

fn nearest_point_uv(point: Vec3, source: &Geometry, uvs: &[Vec3]) -> (Vec2, f32) {
    let mut best = f32::INFINITY;
    let mut uv = Vec2::ZERO;
    for (index, position) in source.positions.iter().enumerate() {
        let distance = position.distance_squared(point);
        if distance < best {
            best = distance;
            if let Some(value) = uvs.get(index) {
                uv = Vec2::new(value.x, value.y);
            }
        }
    }
    (uv, best.sqrt())
}

fn nearest_surface_uv(point: Vec3, source: &Geometry, uvs: &[Vec3]) -> Option<(Vec2, f32)> {
    let mut best = f32::INFINITY;
    let mut uv = Vec2::ZERO;
    for index in 0..tri_count(source) {
        let Some(tri) = tri_at(source, index) else {
            continue;
        };
        let (distance, weights) = closest_on_triangle(
            point,
            source.positions[tri[0] as usize],
            source.positions[tri[1] as usize],
            source.positions[tri[2] as usize],
        );
        if distance < best {
            best = distance;
            let mut blended = Vec2::ZERO;
            for corner in 0..3 {
                if let Some(value) = uvs.get(tri[corner] as usize) {
                    blended += Vec2::new(value.x, value.y) * weights[corner];
                }
            }
            uv = blended;
        }
    }
    if best.is_finite() {
        Some((uv, best.sqrt()))
    } else {
        None
    }
}

/// Transfer UVs from `source` to `target`. `mode`: 0 nearest point, 1 nearest
/// surface (barycentric interpolation), 2 nearest surface inside `distance`
/// with a smooth falloff to the nearest point outside it.
pub fn uv_transfer(
    target: &Geometry,
    source: &Geometry,
    name: &str,
    distance: f32,
    mode: usize,
) -> Geometry {
    let mut out = target.clone();
    if name.trim().is_empty() || target.point_count() == 0 || source.point_count() == 0 {
        return out;
    }
    let Some(source_uvs) = source.attributes.vectors.get(name.trim()) else {
        return out;
    };
    let has_tris = tri_count(source) > 0;
    let mut column = Vec::with_capacity(target.point_count());
    for position in &target.positions {
        let (point_uv, _) = nearest_point_uv(*position, source, source_uvs);
        let uv = match mode {
            0 => point_uv,
            1 => nearest_surface_uv(*position, source, source_uvs)
                .map(|(uv, _)| uv)
                .unwrap_or(point_uv),
            _ => {
                if !has_tris {
                    point_uv
                } else if let Some((surface_uv, surface_distance)) =
                    nearest_surface_uv(*position, source, source_uvs)
                {
                    if distance > 0.0 && surface_distance <= distance {
                        let weight = 1.0 - (surface_distance / distance).clamp(0.0, 1.0);
                        point_uv.lerp(surface_uv, weight)
                    } else {
                        point_uv
                    }
                } else {
                    point_uv
                }
            }
        };
        let uv = if uv.is_finite() { uv } else { Vec2::ZERO };
        column.push(Vec3::new(uv.x, uv.y, 0.0));
    }
    out.attributes
        .vectors
        .insert(name.trim().to_string(), column);
    out
}

// ---- UV Distortion ---------------------------------------------------------

/// Per-point UV distortion in 0..1: the area stretch of each incident triangle
/// relative to the mesh's median UV-to-3D scale, on a log2 scale. Zero means
/// conformal (uniform scale), 1 means at least a 2x stretch or shrink.
pub fn uv_distortion(src: &Geometry, name: &str, seam_group: &str) -> Vec<f32> {
    let count = src.point_count();
    let mut out = vec![0.0_f32; count];
    let Some(uvs) = src.attributes.vectors.get(name.trim()) else {
        return out;
    };
    // Distortion is measured per UV island: packing normalises each island on
    // purpose, so a global area ratio would saturate every island at 1. The
    // log area scale of each triangle is compared with its island's median.
    let seams = seam_set(src, seam_group);
    let islands = build_islands(src, &seams);
    let mut tri_island = vec![usize::MAX; tri_count(src)];
    for (index, island) in islands.iter().enumerate() {
        for &tri in &island.tris {
            if let Some(slot) = tri_island.get_mut(tri) {
                *slot = index;
            }
        }
    }
    let mut samples: Vec<(usize, usize, f32)> = Vec::new();
    for index in 0..tri_count(src) {
        let Some(tri) = tri_at(src, index) else {
            continue;
        };
        let (Some(&a), Some(&b), Some(&c)) = (
            uvs.get(tri[0] as usize),
            uvs.get(tri[1] as usize),
            uvs.get(tri[2] as usize),
        ) else {
            continue;
        };
        let p0 = src.positions[tri[0] as usize];
        let p1 = src.positions[tri[1] as usize];
        let p2 = src.positions[tri[2] as usize];
        let area3 = (p1 - p0).cross(p2 - p0).length() * 0.5;
        let area2 = ((b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)).abs() * 0.5;
        if area3 < 1e-10 || area2 < 1e-12 {
            continue;
        }
        let scale = area2 / area3;
        if scale.is_finite() && scale > 0.0 {
            samples.push((index, tri_island[index], scale.ln()));
        }
    }
    if samples.is_empty() {
        return out;
    }
    let groups = islands.len() + 1;
    let mut logs_by_group: Vec<Vec<f32>> = vec![Vec::new(); groups];
    for (_, group, log) in &samples {
        let slot = (*group).min(islands.len());
        logs_by_group[slot].push(*log);
    }
    let mut median_by_group: Vec<f32> = vec![0.0; groups];
    for (slot, logs) in logs_by_group.iter_mut().enumerate() {
        if logs.is_empty() {
            continue;
        }
        logs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        median_by_group[slot] = logs[logs.len() / 2];
    }
    let ln2 = std::f32::consts::LN_2;
    for (index, group, log) in samples {
        let group = group.min(islands.len());
        let distortion = ((log - median_by_group[group]).abs() / ln2).clamp(0.0, 1.0);
        if let Some(tri) = tri_at(src, index) {
            for corner in tri {
                if let Some(slot) = out.get_mut(corner as usize) {
                    *slot = slot.max(distortion);
                }
            }
        }
    }
    out
}

// ---- Multiple UV sets, texture border and per-face material assignment -----

/// Every UV set on a geometry, with `uv` first and the rest sorted. A set is
/// a point vector attribute named `uv`, `uv0`, `uv2`, `st` and so on.
pub fn uv_set_names(geometry: &Geometry) -> Vec<String> {
    let mut names: Vec<String> = geometry
        .attributes
        .vectors
        .keys()
        .filter(|name| {
            let lower = name.to_ascii_lowercase();
            lower == "st" || lower.starts_with("uv")
        })
        .cloned()
        .collect();
    names.sort_by(|left, right| {
        let rank = |name: &str| usize::from(name != "uv");
        rank(left).cmp(&rank(right)).then(left.cmp(right))
    });
    names
}

fn append_border_point(
    out: &mut Geometry,
    source: &Geometry,
    source_index: u32,
    uv: Vec2,
    uv_name: &str,
) -> u32 {
    let position = source.positions[source_index as usize];
    let index =
        crate::sop_polyedit::append_copy_point(out, source, source_index as usize, position);
    if let Some(column) = out.attributes.vectors.get_mut(uv_name)
        && let Some(slot) = column.get_mut(index as usize)
    {
        slot.x = uv.x;
        slot.y = uv.y;
    }
    index
}

/// Extend every UV island boundary into the texture padding by adding border
/// polygons in UV space. The border quads share the boundary positions and
/// carry shifted UVs, so the baker and glTF textures keep their edge colour
/// outside the island. `group` limits which primitives contribute a border.
pub fn texture_border(
    source: &Geometry,
    uv_name: &str,
    width: f32,
    segments: i32,
    group: &str,
) -> Geometry {
    let uv_name = if uv_name.trim().is_empty() {
        "uv"
    } else {
        uv_name.trim()
    };
    let Some(uvs) = source.attributes.vectors.get(uv_name).cloned() else {
        return source.clone();
    };
    let width = width.abs().clamp(0.0, 0.5);
    let segments = segments.clamp(1, 8) as usize;
    let count = source.point_count();
    if width < 1e-6 || count == 0 || source.tri_count() == 0 {
        return source.clone();
    }
    let faces = crate::sop_polyedit::faces_with_prim_ids(source, group);
    // Triangulate the selected faces so edge counting finds region boundaries.
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    for (_, ring) in &faces {
        if ring.len() < 3 {
            continue;
        }
        if ring.len() == 3 {
            triangles.push([ring[0], ring[1], ring[2]]);
        } else {
            for index in 1..ring.len() - 1 {
                triangles.push([ring[0], ring[index], ring[index + 1]]);
            }
        }
    }
    let mut edge_counts: HashMap<(u32, u32), u32> = HashMap::new();
    for tri in &triangles {
        for edge in 0..3 {
            let a = tri[edge];
            let b = tri[(edge + 1) % 3];
            if a == b || a as usize >= count || b as usize >= count {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_counts.entry(key).or_insert(0) += 1;
        }
    }
    let mut boundary: Vec<(u32, u32, u32)> = Vec::new();
    for tri in &triangles {
        for edge in 0..3 {
            let a = tri[edge];
            let b = tri[(edge + 1) % 3];
            let opposite = tri[(edge + 2) % 3];
            if a == b || a as usize >= count || b as usize >= count {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            if edge_counts.get(&key).copied().unwrap_or(0) == 1 {
                boundary.push((a, b, opposite));
            }
        }
    }
    boundary.sort_unstable();
    let mut out = source.clone();
    for (start, end, opposite) in boundary {
        let ua = Vec2::new(uvs[start as usize].x, uvs[start as usize].y);
        let ub = Vec2::new(uvs[end as usize].x, uvs[end as usize].y);
        let uc = Vec2::new(uvs[opposite as usize].x, uvs[opposite as usize].y);
        let edge = ub - ua;
        let length = edge.length();
        if length < 1e-7 {
            continue;
        }
        let unit = edge / length;
        let mut outward = Vec2::new(unit.y, -unit.x);
        if (uc - ua).dot(outward) > 0.0 {
            outward = -outward;
        }
        let mut previous_a = start;
        let mut previous_b = end;
        for step in 1..=segments {
            let shift = outward * (width * step as f32 / segments as f32);
            let next_a = append_border_point(&mut out, source, start, ua + shift, uv_name);
            let next_b = append_border_point(&mut out, source, end, ub + shift, uv_name);
            out.add_polygon(&[previous_a, previous_b, next_b, next_a]);
            previous_a = next_a;
            previous_b = next_b;
        }
    }
    out
}

/// Assign a material, texture or UV set to the primitives in `group` as prim
/// string attributes (`shop_materialpath`, `texture`, `uvset`). The glTF
/// exporter splits faces by `texture` so each face keeps its own image.
pub fn material_assign(
    source: &Geometry,
    group: &str,
    material: &str,
    texture: &str,
    uv_set: &str,
) -> Geometry {
    let mut out = source.clone();
    let selected: Vec<usize> = if group.trim().is_empty() {
        (0..source.logical_prim_count()).collect()
    } else {
        source
            .prim_group(group)
            .into_iter()
            .map(|index| index as usize)
            .collect()
    };
    if selected.is_empty() {
        return out;
    }
    let rows = out.prim_storage_count();
    let targets: Vec<usize> = selected
        .iter()
        .flat_map(|prim| out.prim_storage_rows(*prim).unwrap_or_default())
        .collect();
    for (name, value) in [
        ("shop_materialpath", material),
        ("texture", texture),
        ("uvset", uv_set),
    ] {
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        let column = out
            .prim_attributes
            .strings
            .entry(name.to_string())
            .or_insert_with(|| vec![String::new(); rows]);
        column.resize(rows, String::new());
        for &row in &targets {
            if let Some(slot) = column.get_mut(row) {
                *slot = value.to_string();
            }
        }
    }
    out
}

// ---- Tests -----------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{box_mesh, grid_mesh, sphere_mesh};

    fn uv_of<'a>(geo: &'a Geometry, name: &str, point: usize) -> Vec2 {
        let value = geo.attributes.vectors.get(name).expect("uv column")[point];
        Vec2::new(value.x, value.y)
    }

    fn all_in_unit(geo: &Geometry, name: &str) -> bool {
        geo.attributes
            .vectors
            .get(name)
            .expect("uv column")
            .iter()
            .all(|uv| {
                uv.is_finite()
                    && (-1e-4..=1.0 + 1e-4).contains(&uv.x)
                    && (-1e-4..=1.0 + 1e-4).contains(&uv.y)
            })
    }

    fn weld_by_position(src: &Geometry) -> Geometry {
        let mut welded = Geometry::new();
        let mut seen: HashMap<(i64, i64, i64), u32> = HashMap::new();
        let mut remap = Vec::with_capacity(src.point_count());
        for position in &src.positions {
            let key = position_key(*position);
            let id = *seen.entry(key).or_insert_with(|| {
                let id = welded.point_count() as u32;
                welded.add_point(*position, Vec3::Y, Vec3::ONE, 1.0);
                id
            });
            remap.push(id);
        }
        for tri in src.indices.chunks_exact(3) {
            let (a, b, c) = (
                remap[tri[0] as usize],
                remap[tri[1] as usize],
                remap[tri[2] as usize],
            );
            if a != b && b != c && c != a {
                welded.add_tri(a, b, c);
            }
        }
        welded
    }

    fn seam_between_x(geo: &Geometry, split: f32) -> Vec<[u32; 2]> {
        let mut out = vec![];
        for index in 0..tri_count(geo) {
            let tri = tri_at(geo, index).unwrap();
            for (u, v) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                let a = geo.positions[u as usize];
                let b = geo.positions[v as usize];
                if (a.x - split).abs() < 1e-5 && (b.x - split).abs() < 1e-5 && a.distance(b) > 1e-5
                {
                    out.push(edge_key(u, v));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    #[test]
    fn project_modes_cover_unit_space() {
        let grid = grid_mesh(Vec2::new(2.0, 2.0), 4);
        for mode in 0..4 {
            let projected = uv_project(
                &grid,
                "uv",
                mode,
                1,
                Vec3::ZERO,
                Vec2::ONE,
                0.0,
                Vec3::new(0.0, 0.0, 5.0),
                Vec3::ZERO,
                60.0,
            );
            let column = projected.attributes.vectors.get("uv").expect("uv");
            assert_eq!(column.len(), grid.point_count());
            assert!(all_in_unit(&projected, "uv"), "mode {mode} left 0..1");
            let min_u = column.iter().map(|v| v.x).fold(f32::INFINITY, f32::min);
            let max_u = column.iter().map(|v| v.x).fold(f32::NEG_INFINITY, f32::max);
            assert!(
                (max_u - min_u) > 0.1 || mode == 3,
                "mode {mode} collapsed u"
            );
        }
        // Cylindrical wraps around the axis; spherical has both poles.
        let cylinder = box_mesh(Vec3::new(2.0, 2.0, 2.0), 2);
        let cyl = uv_project(
            &cylinder,
            "uv",
            1,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        assert!(all_in_unit(&cyl, "uv"));
        let sphere = sphere_mesh(1.0, 8);
        let sph = uv_project(
            &sphere,
            "uv",
            2,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        assert!(all_in_unit(&sph, "uv"));
        let uv = sph.attributes.vectors["uv"].clone();
        assert!(uv.iter().any(|v| v.y < 0.05), "north pole at v=0");
        assert!(uv.iter().any(|v| v.y > 0.95), "south pole at v=1");
    }

    #[test]
    fn rotate_and_scale_apply_around_chart_centre() {
        let grid = grid_mesh(Vec2::new(1.0, 1.0), 2);
        let rotated = uv_project(
            &grid,
            "uv",
            0,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            90.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        let scaled = uv_project(
            &grid,
            "uv",
            0,
            1,
            Vec3::ZERO,
            Vec2::splat(0.5),
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        let base = uv_project(
            &grid,
            "uv",
            0,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        let base_uv = base.attributes.vectors["uv"][0];
        let rot_uv = rotated.attributes.vectors["uv"][0];
        let scaled_uv = scaled.attributes.vectors["uv"][0];
        assert!((rot_uv.x - (1.0 - base_uv.y)).abs() < 1e-4);
        assert!((rot_uv.y - base_uv.x).abs() < 1e-4);
        assert!((scaled_uv.x - (0.5 + (base_uv.x - 0.5) * 0.5)).abs() < 1e-4);
    }

    #[test]
    fn auto_seams_are_empty_on_open_charts_and_cut_a_closed_mesh() {
        let cube = box_mesh(Vec3::ONE, 1);
        // box_mesh has separate points per face; auto seams still finds the
        // twelve sharp cube edges and returns both raw sides of each.
        let cube_seams = auto_seams(&cube, 30.0);
        assert_eq!(
            cube_seams.len(),
            24,
            "cube gets both sides of 12 sharp edges"
        );
        assert!(cube_seams.iter().all(|[a, b]| {
            let pa = cube.positions[*a as usize];
            let pb = cube.positions[*b as usize];
            // Every returned edge lies on a cube edge (two coordinates at +-0.5).
            [
                (pa.x.abs(), pb.x.abs()),
                (pa.y.abs(), pb.y.abs()),
                (pa.z.abs(), pb.z.abs()),
            ]
            .iter()
            .filter(|(a, b)| (*a - 0.5).abs() < 1e-4 && (*b - 0.5).abs() < 1e-4)
            .count()
                >= 2
        }));
        let sphere = sphere_mesh(1.0, 6);
        assert!(
            auto_seams(&sphere, 45.0).is_empty(),
            "the UV sphere is already open along its duplicated seam"
        );
        // Weld the sphere by position: it becomes a closed manifold with no
        // sharp edges, so auto seams must add a spanning-tree cut.
        let welded = weld_by_position(&sphere);
        let seams = auto_seams(&welded, 45.0);
        assert!(!seams.is_empty(), "closed welded sphere gets a cut");
        let with_seams = set_seams(&welded, "seams", &seams);
        assert_eq!(with_seams.edge_groups.edges["seams"], seams);
    }

    #[test]
    fn islands_split_on_seams() {
        let grid = grid_mesh(Vec2::new(2.0, 2.0), 4);
        let seams = seam_between_x(&grid, 0.0);
        assert!(!seams.is_empty());
        let seamed = set_seams(&grid, "seams", &seams);
        let islands = uv_islands(&seamed, "seams");
        assert_eq!(islands.len(), 2, "vertical seam splits the grid in two");
        assert!(islands.iter().all(|island| !island.is_empty()));
        let whole = uv_islands(&grid, "seams");
        assert_eq!(whole.len(), 1);
    }

    #[test]
    fn unwrap_cuts_along_seams_and_keeps_the_group() {
        let grid = grid_mesh(Vec2::new(2.0, 2.0), 4);
        let seams = seam_between_x(&grid, 0.0);
        let seamed = set_seams(&grid, "seams", &seams);
        assert!(seamed.topology.is_some());
        let unwrapped = uv_unwrap(&seamed, "uv", "seams", 0);
        // Cutting duplicates the seam points: 25 -> 30 points for a 4x4 grid.
        assert_eq!(unwrapped.point_count(), 30);
        assert_eq!(tri_count(&unwrapped), 32);
        assert!(all_in_unit(&unwrapped, "uv"));
        let kept = unwrapped
            .edge_groups
            .edges
            .get("seams")
            .expect("seams stay as an edge group");
        assert_eq!(kept.len(), seams.len() * 2, "both sides of every cut edge");
        // The two islands are separate UV charts and do not overlap.
        let islands = uv_islands(&unwrapped, "seams");
        assert_eq!(islands.len(), 2);
        let a = islands[0][0];
        let b = islands[1][0];
        assert!(
            (uv_of(&unwrapped, "uv", a as usize) - uv_of(&unwrapped, "uv", b as usize)).length()
                > 0.05,
            "packed islands are distinct"
        );
    }

    #[test]
    fn unwrap_grid_without_seams_and_lscm_variants() {
        let grid = grid_mesh(Vec2::new(2.0, 2.0), 3);
        for method in 0..3 {
            let unwrapped = uv_unwrap(&grid, "uv", "seams", method);
            assert_eq!(unwrapped.point_count(), grid.point_count());
            assert!(all_in_unit(&unwrapped, "uv"), "method {method}");
            let column = &unwrapped.attributes.vectors["uv"];
            let area: f32 = column.iter().map(|uv| uv.x * uv.y).sum::<f32>().abs();
            assert!(area > 0.0, "method {method} produced finite charts");
            let width = column
                .iter()
                .map(|uv| uv.x)
                .fold(f32::NEG_INFINITY, f32::max)
                - column.iter().map(|uv| uv.x).fold(f32::INFINITY, f32::min);
            let height = column
                .iter()
                .map(|uv| uv.y)
                .fold(f32::NEG_INFINITY, f32::max)
                - column.iter().map(|uv| uv.y).fold(f32::INFINITY, f32::min);
            assert!(
                width > 0.5 && height > 0.5,
                "method {method}: chart is not degenerate"
            );
        }
    }

    #[test]
    fn flatten_welded_box_auto_seams_and_packs() {
        let welded = weld_by_position(&box_mesh(Vec3::ONE, 1));
        let flat = uv_flatten(&welded, "uv", "seams", 4);
        assert!(all_in_unit(&flat, "uv"));
        assert!(
            flat.edge_groups.edges.get("seams").map_or(0, Vec::len) > 0,
            "flatten wrote the automatic seam cut"
        );
        assert!(flat.point_count() > welded.point_count());
        // An already open chart needs no cut and keeps its point count.
        let grid = grid_mesh(Vec2::new(2.0, 2.0), 3);
        let flat_grid = uv_flatten(&grid, "uv", "seams", 2);
        assert_eq!(flat_grid.point_count(), grid.point_count());
        assert!(all_in_unit(&flat_grid, "uv"));
    }

    #[test]
    fn layout_packs_islands_with_padding_inside_unit_square() {
        let grid = grid_mesh(Vec2::new(2.0, 2.0), 4);
        let seams = set_seams(&grid, "seams", &seam_between_x(&grid, 0.0));
        let unwrapped = uv_unwrap(&seams, "uv", "seams", 2);
        // Overlap the two islands on purpose before laying them out.
        let mut column = unwrapped.attributes.vectors["uv"].clone();
        for value in &mut column {
            value.x = value.x.min(0.5);
            value.y = value.y.min(0.5);
        }
        let mut mashed = unwrapped.clone();
        mashed.attributes.vectors.insert("uv".to_string(), column);
        for (padding, pack, rotate) in
            [(0.05, true, false), (0.05, true, true), (0.1, false, false)]
        {
            let laid = uv_layout(&mashed, "uv", "seams", padding, pack, rotate);
            assert!(all_in_unit(&laid, "uv"), "packing stays in 0..1");
            let islands = uv_islands(&laid, "seams");
            assert_eq!(islands.len(), 2);
            let bbox = |island: &Vec<u32>| {
                let mut min = Vec2::splat(f32::INFINITY);
                let mut max = Vec2::splat(f32::NEG_INFINITY);
                for &point in island {
                    let uv = uv_of(&laid, "uv", point as usize);
                    min = min.min(uv);
                    max = max.max(uv);
                }
                (min, max)
            };
            let (min_a, max_a) = bbox(&islands[0]);
            let (min_b, max_b) = bbox(&islands[1]);
            let separated = max_a.x + padding * 0.5 < min_b.x + 1e-4
                || max_b.x + padding * 0.5 < min_a.x + 1e-4
                || max_a.y + padding * 0.5 < min_b.y + 1e-4
                || max_b.y + padding * 0.5 < min_a.y + 1e-4;
            assert!(separated, "islands overlap with padding {padding}");
        }
    }

    #[test]
    fn relax_and_smooth_keep_bounds_and_reduce_roughness() {
        let grid = grid_mesh(Vec2::new(2.0, 2.0), 4);
        let projected = uv_project(
            &grid,
            "uv",
            0,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        let mut noisy = projected.clone();
        let column = noisy.attributes.vectors.get_mut("uv").unwrap();
        for (index, value) in column.iter_mut().enumerate() {
            value.x += ((index * 7) % 5) as f32 * 0.01;
        }
        let rough = |geo: &Geometry| -> f32 {
            let mut total = 0.0_f32;
            for index in 0..tri_count(geo) {
                let tri = tri_at(geo, index).unwrap();
                let a = uv_of(geo, "uv", tri[0] as usize);
                let b = uv_of(geo, "uv", tri[1] as usize);
                let c = uv_of(geo, "uv", tri[2] as usize);
                total += ((b - a).length() - (c - b).length()).abs();
            }
            total
        };
        let before = rough(&noisy);
        let relaxed = uv_relax(&noisy, "uv", "seams", 12, 0.5);
        let smoothed = uv_smooth(&noisy, "uv", 12, 0.5);
        assert!(relaxed.point_count() == grid.point_count());
        assert!(all_in_unit(&relaxed, "uv"));
        assert!(
            smoothed.attributes.vectors["uv"]
                .iter()
                .all(|v| v.is_finite())
        );
        assert!(rough(&relaxed) <= before + 1e-3, "relax reduced roughness");
        assert!(
            rough(&smoothed) <= before + 1e-3,
            "smooth reduced roughness"
        );
        // Seams block relaxation across the cut.
        let seams = set_seams(&grid, "seams", &seam_between_x(&grid, 0.0));
        let relaxed_seamed = uv_relax(&seams, "uv", "seams", 4, 0.5);
        assert!(all_in_unit(&relaxed_seamed, "uv"));
    }

    #[test]
    fn stitch_joins_a_shifted_seam_island() {
        let grid = grid_mesh(Vec2::new(2.0, 2.0), 4);
        let seams = set_seams(&grid, "seams", &seam_between_x(&grid, 0.0));
        let mut unwrapped = uv_unwrap(&seams, "uv", "seams", 2);
        assert_eq!(uv_islands(&unwrapped, "seams").len(), 2);
        // Bring the two matching seam edges close together (as they would be
        // after editing neighbouring islands) and leave a UV gap of 0.02.
        let islands = uv_islands(&unwrapped, "seams");
        let island_of = |point: u32| -> usize {
            islands
                .iter()
                .position(|island| island.contains(&point))
                .unwrap_or(0)
        };
        let seam_edges = unwrapped.edge_groups.edges["seams"].clone();
        let segment = |edge: &[u32; 2]| {
            let a = position_key(unwrapped.positions[edge[0] as usize]);
            let b = position_key(unwrapped.positions[edge[1] as usize]);
            if a <= b { (a, b) } else { (b, a) }
        };
        let mut pair = None;
        'outer: for (i, first) in seam_edges.iter().enumerate() {
            for second in &seam_edges[i + 1..] {
                if segment(first) == segment(second) && island_of(first[0]) != island_of(second[0])
                {
                    pair = Some((*first, *second));
                    break 'outer;
                }
            }
        }
        let (edge_a, edge_b) = pair.expect("paired seam edges");
        let uv_now = |point: u32| -> Vec2 {
            let value = unwrapped.attributes.vectors["uv"][point as usize];
            Vec2::new(value.x, value.y)
        };
        let (a0, a1, b0, b1) = (edge_a[0], edge_a[1], edge_b[0], edge_b[1]);
        let pa = unwrapped.positions[a0 as usize];
        let pb = unwrapped.positions[a1 as usize];
        let swap = (unwrapped.positions[b0 as usize] - pa).length_squared()
            > (unwrapped.positions[b0 as usize] - pb).length_squared();
        let (m0, m1) = if swap { (b1, b0) } else { (b0, b1) };
        let delta =
            (uv_now(a0) - uv_now(m0) + uv_now(a1) - uv_now(m1)) * 0.5 + Vec2::new(0.02, 0.0);
        let target_island = island_of(m0);
        for point in &islands[target_island] {
            let value = unwrapped.attributes.vectors.get_mut("uv").unwrap();
            value[*point as usize].x += delta.x;
            value[*point as usize].y += delta.y;
        }
        // Make sure only the two islands exist and the gap is really 0.02.
        assert_eq!(uv_islands(&unwrapped, "seams").len(), 2);
        let before = uv_islands(&unwrapped, "seams").len();
        let stitched = uv_stitch(&unwrapped, "uv", "seams", 0.05);
        assert!(all_in_unit(&stitched, "uv"), "stitched UVs stay in 0..1");
        let after = uv_islands(&stitched, "seams").len();
        assert_eq!(before, 2);
        assert_eq!(after, 1, "the seam below the threshold is gone");
        assert!(
            stitched
                .edge_groups
                .edges
                .get("seams")
                .map(Vec::len)
                .unwrap_or(0)
                == 0,
            "no seam remains after stitching"
        );
        // With a tiny threshold the seam is left alone.
        let kept = uv_stitch(&unwrapped, "uv", "seams", 0.001);
        assert_eq!(uv_islands(&kept, "seams").len(), 2);
        assert!(
            kept.edge_groups
                .edges
                .get("seams")
                .map(Vec::len)
                .unwrap_or(0)
                > 0
        );
    }

    #[test]
    fn transfer_copies_interpolates_and_falls_off_with_distance() {
        let source = grid_mesh(Vec2::new(2.0, 2.0), 4);
        let uv_source = uv_project(
            &source,
            "uv",
            0,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        let mut target = Geometry::new();
        target.add_point(Vec3::new(0.1, 0.0, 0.2), Vec3::Y, Vec3::ONE, 1.0);
        target.add_point(Vec3::new(5.0, 2.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        for mode in 0..3 {
            let out = uv_transfer(&target, &uv_source, "uv", 0.5, mode);
            let column = &out.attributes.vectors["uv"];
            assert_eq!(column.len(), 2);
            assert!(column.iter().all(|v| v.is_finite()));
        }
        let surface = uv_transfer(&target, &uv_source, "uv", 0.0, 1);
        let interpolated = uv_of(&surface, "uv", 0);
        assert!(interpolated.x > 0.5 && interpolated.x < 0.6);
        assert!(interpolated.y > 0.5 && interpolated.y < 0.6);
        let far = uv_transfer(&target, &uv_source, "uv", 0.1, 2);
        assert!(uv_of(&far, "uv", 0).distance(interpolated) < 0.2);
        // Source attribute and target extras stay intact.
        let mut with_attr = target.clone();
        with_attr
            .attributes
            .floats
            .insert("height".to_string(), vec![1.0, 2.0]);
        let out = uv_transfer(&with_attr, &uv_source, "uv", 0.0, 0);
        assert_eq!(out.attributes.floats["height"], vec![1.0, 2.0]);
    }

    #[test]
    fn distortion_is_zero_on_a_square_chart_and_grows_on_a_stretch() {
        let grid = grid_mesh(Vec2::new(2.0, 2.0), 4);
        let projected = uv_project(
            &grid,
            "uv",
            0,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        let flat = uv_distortion(&projected, "uv", "seams");
        assert_eq!(flat.len(), grid.point_count());
        assert!(flat.iter().all(|value| value.is_finite() && *value <= 1.0));
        assert!(
            flat.iter().all(|value| *value < 1e-3),
            "uniform chart reads as zero"
        );
        let mut stretched = projected.clone();
        for value in stretched.attributes.vectors.get_mut("uv").unwrap() {
            if value.x > 0.5 {
                value.x = 0.5 + (value.x - 0.5) * 2.0;
            }
        }
        let heat = uv_distortion(&stretched, "uv", "seams");
        assert!(
            heat.iter().any(|value| *value > 0.9),
            "stretch shows up hot"
        );
        assert!(heat.iter().all(|value| *value <= 1.0));
        // No uv attribute: all zeros, never a panic.
        assert_eq!(
            uv_distortion(&grid, "missing", "seams"),
            vec![0.0; grid.point_count()]
        );
    }

    #[test]
    fn empty_and_tiny_inputs_do_not_panic() {
        let empty = Geometry::new();
        let _ = uv_project(
            &empty,
            "uv",
            1,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        let _ = uv_unwrap(&empty, "uv", "seams", 0);
        let _ = uv_flatten(&empty, "uv", "seams", 2);
        let _ = uv_relax(&empty, "uv", "seams", 2, 0.5);
        let _ = uv_smooth(&empty, "uv", 2, 0.5);
        let _ = uv_stitch(&empty, "uv", "seams", 0.1);
        let _ = uv_layout(&empty, "uv", "seams", 0.05, true, false);
        let _ = uv_transfer(&empty, &empty, "uv", 0.0, 0);
        assert!(uv_distortion(&empty, "uv", "seams").is_empty());
        let mut point = Geometry::new();
        point.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        let projected = uv_project(
            &point,
            "uv",
            1,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        assert!(
            projected.attributes.vectors["uv"]
                .iter()
                .all(|uv| uv.is_finite())
        );
        let _ = uv_unwrap(&point, "uv", "seams", 0);
        let _ = uv_layout(&point, "uv", "seams", 0.05, true, false);
    }

    fn append_geometry(dst: &mut Geometry, src: &Geometry) {
        let base = dst.point_count() as u32;
        for index in 0..src.point_count() {
            dst.add_point(
                src.positions[index],
                src.normals[index],
                src.colors[index],
                src.pscale[index],
            );
        }
        dst.indices
            .extend(src.indices.iter().map(|index| index + base));
        for (name, column) in &src.attributes.vectors {
            dst.attributes
                .vectors
                .entry(name.clone())
                .or_default()
                .extend(column.iter().copied());
        }
    }

    #[test]
    fn geodesic_sphere_unwrap_lays_out_a_wide_even_chart() {
        let sphere = crate::geometry::sphere_mesh(1.0, 16);
        let planar = |geo: &Geometry| {
            uv_project(
                geo,
                "uv",
                0,
                1,
                Vec3::ZERO,
                Vec2::ONE,
                0.0,
                Vec3::ZERO,
                Vec3::ZERO,
                60.0,
            )
        };
        let _ = planar;
        let unlocked = uv_unwrap(&sphere, "uv", "seams", 3);
        assert!(all_in_unit(&unlocked, "uv"));
        let uvs = unlocked.attributes.vectors.get("uv").expect("uv");
        assert_eq!(uvs.len(), unlocked.point_count());
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = Vec2::splat(f32::NEG_INFINITY);
        for triangle in unlocked.indices.chunks_exact(3) {
            for &index in triangle {
                let uv = uvs[index as usize];
                let point = Vec2::new(uv.x, uv.y);
                min = min.min(point);
                max = max.max(point);
            }
        }
        let size = max - min;
        // The geodesic chart is a 2:1 strip: it spans the atlas width and
        // about half its height, not a normalised 1x1 LSCM blob.
        assert!(
            size.x > 0.9,
            "geodesic chart spans the atlas width: {size:?}"
        );
        assert!(
            size.y > 0.42 && size.y < 0.58,
            "geodesic chart keeps a 2:1 aspect: {size:?}"
        );
        // UV-per-world edge length is nearly constant over the sphere.
        let mut ratios: Vec<f32> = Vec::new();
        for triangle in unlocked.indices.chunks_exact(3) {
            let idx = [
                triangle[0] as usize,
                triangle[1] as usize,
                triangle[2] as usize,
            ];
            let mut uv_perimeter = 0.0_f32;
            let mut world_perimeter = 0.0_f32;
            for (a, b) in [(idx[0], idx[1]), (idx[1], idx[2]), (idx[2], idx[0])] {
                let ua = Vec2::new(uvs[a].x, uvs[a].y);
                let ub = Vec2::new(uvs[b].x, uvs[b].y);
                uv_perimeter += ua.distance(ub);
                world_perimeter += unlocked.positions[a].distance(unlocked.positions[b]);
            }
            if world_perimeter > 1e-4 {
                ratios.push(uv_perimeter / world_perimeter);
            }
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let low = ratios[ratios.len() / 10].max(1e-6);
        let high = ratios[ratios.len() * 9 / 10];
        assert!(
            high / low < 3.0,
            "geodesic chart keeps an even texel density (p90/p10 = {:.2})",
            high / low
        );
        // Method 0 detects the sphere automatically and gives the same strip.
        let automatic = uv_unwrap(&sphere, "uv", "seams", 0);
        let auto_uvs = automatic.attributes.vectors.get("uv").expect("uv");
        let auto_max_x = auto_uvs.iter().map(|uv| uv.x).fold(f32::MIN, f32::max);
        let auto_min_x = auto_uvs.iter().map(|uv| uv.x).fold(f32::MAX, f32::min);
        assert!(auto_max_x - auto_min_x > 0.9);
        // A closed (fused) sphere is cut pole to pole before unwrapping.
        let welded = crate::geometry::fuse(&sphere, 1e-4);
        let cut = uv_unwrap(&welded, "uv", "seams", 3);
        assert!(cut.attributes.vectors.contains_key("uv"));
        assert!(all_in_unit(&cut, "uv"));
        assert!(
            cut.edge_groups.edges.get("seams").map_or(0, Vec::len) > 0,
            "the closed sphere got a pole-to-pole seam cut"
        );
    }

    #[test]
    fn even_packer_keeps_texel_density_across_islands() {
        let big = uv_project(
            &crate::geometry::grid_mesh(Vec2::splat(2.0), 2),
            "uv",
            0,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        let small = uv_project(
            &crate::geometry::grid_mesh(Vec2::splat(0.5), 2),
            "uv",
            0,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        let mut combined = big.clone();
        append_geometry(&mut combined, &small);
        let big_points = big.point_count();
        let bbox = |geo: &Geometry, points: std::ops::Range<usize>| {
            let mut min = Vec2::splat(f32::INFINITY);
            let mut max = Vec2::splat(f32::NEG_INFINITY);
            let column = &geo.attributes.vectors["uv"];
            for point in points {
                let uv = Vec2::new(column[point].x, column[point].y);
                min = min.min(uv);
                max = max.max(uv);
            }
            (min, max)
        };
        let laid = uv_layout(&combined, "uv", "seams", 0.02, true, false);
        assert!(all_in_unit(&laid, "uv"));
        let (big_min, big_max) = bbox(&laid, 0..big_points);
        let (small_min, small_max) = bbox(&laid, big_points..laid.point_count());
        let big_area = (big_max.x - big_min.x) * (big_max.y - big_min.y);
        let small_area = (small_max.x - small_min.x) * (small_max.y - small_min.y);
        let ratio = small_area / big_area;
        // World area ratio is 0.25 / 4 = 0.0625; the even packer keeps it.
        assert!(
            (ratio - 0.0625).abs() < 0.012,
            "UV area follows world area (ratio {ratio:.4})"
        );
        // The two islands stay apart with padding.
        let separated = big_max.x + 0.01 < small_min.x
            || small_max.x + 0.01 < big_min.x
            || big_max.y + 0.01 < small_min.y
            || small_max.y + 0.01 < big_min.y;
        assert!(separated, "even shelf packing keeps islands apart");
        // The old normalise mode gives both islands the same UV size.
        let normalized = uv_layout_density(&combined, "uv", "seams", 0.02, true, false, false);
        let (n_big_min, n_big_max) = bbox(&normalized, 0..big_points);
        let (n_small_min, n_small_max) = bbox(&normalized, big_points..normalized.point_count());
        let n_ratio = ((n_small_max.x - n_small_min.x) * (n_small_max.y - n_small_min.y))
            / ((n_big_max.x - n_big_min.x) * (n_big_max.y - n_big_min.y));
        assert!(
            (n_ratio - 1.0).abs() < 0.15,
            "normalise mode ignores world size"
        );
    }

    #[test]
    fn box_and_seam_cut_projections_keep_triangles_inside_their_charts() {
        let cube = crate::geometry::box_mesh(Vec3::ONE, 1);
        let boxed = uv_project_with(
            &cube,
            "uv",
            4,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
            true,
            180.0,
            "seams",
            45.0,
        );
        assert!(all_in_unit(&boxed, "uv"));
        assert!(
            boxed.point_count() >= cube.point_count(),
            "box projection keeps per-face points"
        );
        assert_eq!(uv_islands(&boxed, "seams").len(), 6, "six box faces");
        assert!(
            boxed.edge_groups.edges.get("seams").map_or(0, Vec::len) >= 12,
            "box face seams are written to the seam group"
        );
        let uvs = &boxed.attributes.vectors["uv"];
        for cell_x in 0..3 {
            for cell_y in 0..2 {
                let left = cell_x as f32 / 3.0;
                let right = (cell_x + 1) as f32 / 3.0;
                let bottom = cell_y as f32 / 2.0;
                let top = (cell_y + 1) as f32 / 2.0;
                assert!(
                    uvs.iter()
                        .any(|uv| uv.x > left && uv.x < right && uv.y > bottom && uv.y < top),
                    "box cell ({cell_x}, {cell_y}) holds a face"
                );
            }
        }
        // Box projection without cutting off seams still produces valid UVs
        // and removes the temporary cut group.
        let plain = uv_project_with(
            &cube,
            "uv",
            4,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
            false,
            180.0,
            "myseams",
            45.0,
        );
        assert!(all_in_unit(&plain, "uv"));
        assert!(!plain.edge_groups.edges.contains_key("__uv_project_cut"));

        // Cylinder: no triangle crosses the wrap seam after cutting.
        let cylinder = crate::geometry::tube_mesh(1.0, 2.0, 24, false);
        let cylindrical = uv_project_with(
            &cylinder,
            "uv",
            1,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
            true,
            180.0,
            "seams",
            45.0,
        );
        assert!(all_in_unit(&cylindrical, "uv"));
        assert!(
            cylindrical
                .edge_groups
                .edges
                .get("seams")
                .map_or(0, Vec::len)
                > 0
        );
        let c_uvs = &cylindrical.attributes.vectors["uv"];
        for triangle in cylindrical.indices.chunks_exact(3) {
            let xs = [
                c_uvs[triangle[0] as usize].x,
                c_uvs[triangle[1] as usize].x,
                c_uvs[triangle[2] as usize].x,
            ];
            let span = xs.iter().fold(f32::MIN, |a, b| a.max(*b))
                - xs.iter().fold(f32::MAX, |a, b| a.min(*b));
            assert!(
                span < 0.5,
                "cylinder triangle crosses the wrap seam ({span})"
            );
        }

        // Sphere: no triangle crosses the azimuth seam after cutting.
        let sphere = crate::geometry::sphere_mesh(1.0, 12);
        let spherical = uv_project_with(
            &sphere,
            "uv",
            2,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
            true,
            180.0,
            "seams",
            45.0,
        );
        assert!(all_in_unit(&spherical, "uv"));
        let s_uvs = &spherical.attributes.vectors["uv"];
        for triangle in spherical.indices.chunks_exact(3) {
            let xs = [
                s_uvs[triangle[0] as usize].x,
                s_uvs[triangle[1] as usize].x,
                s_uvs[triangle[2] as usize].x,
            ];
            let span = xs.iter().fold(f32::MIN, |a, b| a.max(*b))
                - xs.iter().fold(f32::MAX, |a, b| a.min(*b));
            if span > 1e-6 {
                assert!(
                    span < 0.5,
                    "sphere triangle crosses the azimuth seam ({span})"
                );
            }
        }
    }

    #[test]
    fn uv_noise_moves_uvs_with_perlin_worley_and_axis_mask() {
        let grid = crate::geometry::grid_mesh(Vec2::new(2.0, 2.0), 8);
        let projected = uv_project(
            &grid,
            "uv",
            0,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        let base = &projected.attributes.vectors["uv"];
        let perlin = uv_noise(&projected, "uv", 0, 0.05, 3.0, 7, true, true);
        let p = &perlin.attributes.vectors["uv"];
        assert!(all_in_unit(&perlin, "uv"));
        let moved = p
            .iter()
            .zip(base)
            .map(|(a, b)| Vec2::new(a.x - b.x, a.y - b.y).length())
            .fold(0.0_f32, f32::max);
        assert!(
            moved > 1e-3 && moved <= 0.09,
            "Perlin noise moves UVs ({moved})"
        );
        // Axis mask: only U changes, V stays exactly.
        let u_only = uv_noise(&projected, "uv", 0, 0.05, 3.0, 7, true, false);
        let u_uvs = &u_only.attributes.vectors["uv"];
        assert!(
            u_uvs
                .iter()
                .zip(base)
                .all(|(a, b)| (a.y - b.y).abs() < 1e-6)
        );
        assert!(
            u_uvs
                .iter()
                .zip(base)
                .any(|(a, b)| (a.x - b.x).abs() > 1e-3)
        );
        // Worley moves differently from Perlin and is finite.
        let worley = uv_noise(&projected, "uv", 1, 0.05, 3.0, 7, true, true);
        let w = &worley.attributes.vectors["uv"];
        assert!(all_in_unit(&worley, "uv"));
        assert!(w.iter().all(|uv| uv.is_finite()));
        assert!(
            w.iter()
                .zip(p)
                .any(|(a, b)| (a.x - b.x).abs() > 1e-4 || (a.y - b.y).abs() > 1e-4)
        );
        // Zero amplitude and missing UVs are safe no-ops.
        let zero = uv_noise(&projected, "uv", 0, 0.0, 3.0, 7, true, true);
        assert_eq!(
            zero.attributes.vectors["uv"],
            projected.attributes.vectors["uv"]
        );
        let missing = uv_noise(&grid, "uv", 0, 0.05, 3.0, 7, true, true);
        assert!(!missing.attributes.vectors.contains_key("uv"));
    }

    #[test]
    fn udim_tiles_assigns_1001_plus_tiles_and_metadata() {
        let cube = crate::geometry::box_mesh(Vec3::ONE, 1);
        let seamed = set_seams(&cube, "seams", &auto_seams(&cube, 60.0));
        let waited = uv_unwrap(&seamed, "uv", "seams", 2);
        let tiles = udim_tiles(&waited, "uv", "seams", 2, 1, 0.02);
        let uvs = &tiles.attributes.vectors["uv"];
        assert!(uvs.iter().all(|uv| uv.x >= 0.0 && uv.x <= 2.0 + 1e-4));
        assert!(uvs.iter().all(|uv| uv.y >= 0.0 && uv.y <= 1.0 + 1e-4));
        let point_udim = tiles.attributes.ints.get("udim").expect("udim point attr");
        assert_eq!(point_udim.len(), tiles.point_count());
        let unique: std::collections::BTreeSet<i32> = point_udim.iter().copied().collect();
        assert!(unique.iter().all(|number| [1001, 1002].contains(number)));
        assert_eq!(unique.len(), 2, "both U tiles are used");
        let layout = udim_layout(&tiles).expect("udim layout");
        assert_eq!(layout.tiles_u, 2);
        assert_eq!(layout.tiles_v, 1);
        assert_eq!(layout.tiles, vec![1001, 1002]);
        let names = tiles.detail_attributes.names();
        for name in [
            "udim_tiles_u",
            "udim_tiles_v",
            "udim_tile_count",
            "udim_tiles",
        ] {
            assert!(
                names.iter().any(|entry| entry == name),
                "detail attr {name}"
            );
        }
        // No triangle straddles the tile boundary at u = 1.
        for triangle in tiles.indices.chunks_exact(3) {
            let cell = |point: u32| uvs[point as usize].x.floor();
            assert_eq!(cell(triangle[0]), cell(triangle[1]));
            assert_eq!(cell(triangle[1]), cell(triangle[2]));
        }
        // A single tile (1 x 1) still publishes the metadata and 1001.
        let single = udim_tiles(&waited, "uv", "seams", 1, 1, 0.02);
        let single_udim = &single.attributes.ints["udim"];
        assert!(single_udim.iter().all(|number| *number == 1001));
        assert_eq!(
            udim_layout(&single).map(|layout| layout.tiles),
            Some(vec![1001])
        );
        // A plain UV mesh without metadata is not a UDIM layout.
        let plain = uv_project(
            &crate::geometry::grid_mesh(Vec2::splat(2.0), 2),
            "uv",
            0,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
        );
        assert!(udim_layout(&plain).is_none());
    }

    #[test]
    fn udim_packs_ten_by_ten_and_reaches_tile_1100() {
        let mut geo = Geometry::new();
        for island in 0..100u32 {
            let x = (island % 10) as f32 * 2.0;
            let z = (island / 10) as f32 * 2.0;
            let base = geo.point_count() as u32;
            for (dx, dz) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                geo.add_point(Vec3::new(x + dx, 0.0, z + dz), Vec3::Y, Vec3::ONE, 1.0);
            }
            geo.add_tri(base, base + 1, base + 2);
            geo.add_tri(base, base + 2, base + 3);
        }
        let uvs: Vec<Vec3> = (0..geo.point_count())
            .map(|index| {
                let corner = index % 4;
                let (u, v) = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)][corner];
                Vec3::new(u, v, 0.0)
            })
            .collect();
        geo.attributes.vectors.insert("uv".to_string(), uvs);
        let packed = udim_tiles(&geo, "uv", "seams", 10, 10, 0.02);
        let used: Vec<u32> = packed.detail_attributes.string_arrays["udim_tiles"][0]
            .iter()
            .filter_map(|text| text.parse::<u32>().ok())
            .collect();
        assert_eq!(
            used.len(),
            100,
            "all 100 tiles of a 10 x 10 layout must be used"
        );
        assert_eq!(used.first().copied(), Some(1001));
        assert_eq!(used.last().copied(), Some(1100));
        assert_eq!(packed.detail_attributes.ints["udim_tiles_u"], vec![10]);
        assert_eq!(packed.detail_attributes.ints["udim_tiles_v"], vec![10]);
        assert!(packed.attributes.ints["udim"].contains(&1100));
        let layout = udim_layout(&packed).expect("layout");
        assert_eq!((layout.tiles_u, layout.tiles_v), (10, 10));
        assert_eq!(layout.tiles.len(), 100);
        assert_eq!(layout.tiles.last().copied(), Some(1100));
        let final_uvs = &packed.attributes.vectors["uv"];
        for triangle in packed.indices.chunks_exact(3) {
            let get = |point: u32| final_uvs[point as usize];
            let center = (get(triangle[0]) + get(triangle[1]) + get(triangle[2])) / 3.0;
            let number = crate::uv_bake::uv_tile_number(Vec2::new(center.x, center.y));
            assert!(
                (1001..=1100).contains(&number),
                "tile {number} outside 10 x 10"
            );
        }
        assert_eq!(crate::uv_bake::uv_tile_number(Vec2::new(9.5, 9.5)), 1100);
        assert_eq!(crate::uv_bake::tile_origin(1100), (9, 9));
    }

    #[test]
    fn multiple_uv_sets_are_listed_and_picked_by_uv_nodes() {
        let grid = grid_mesh(Vec2::new(2.0, 2.0), 2);
        let projected = uv_project_with(
            &grid,
            "uv2",
            0,
            1,
            Vec3::ZERO,
            Vec2::ONE,
            0.0,
            Vec3::ZERO,
            Vec3::ZERO,
            60.0,
            false,
            180.0,
            "seams",
            45.0,
        );
        assert!(projected.attributes.vectors.contains_key("uv2"));
        assert!(!projected.attributes.vectors.contains_key("uv"));
        assert_eq!(uv_set_names(&projected), vec!["uv2".to_string()]);

        let mut both = projected.clone();
        let base_uv: Vec<Vec3> = grid
            .positions
            .iter()
            .map(|point| Vec3::new(point.x * 0.25 + 0.5, point.z * 0.25 + 0.5, 0.0))
            .collect();
        both.attributes
            .vectors
            .insert("uv".to_string(), base_uv.clone());
        assert_eq!(
            uv_set_names(&both),
            vec!["uv".to_string(), "uv2".to_string()]
        );
        let uv2_before = both.attributes.vectors["uv2"].clone();
        let laid = uv_layout_density(&both, "uv2", "seams", 0.02, true, true, false);
        assert_eq!(
            laid.attributes.vectors["uv"], base_uv,
            "uv must stay untouched"
        );
        assert!(
            uv2_before
                .iter()
                .zip(&laid.attributes.vectors["uv2"])
                .any(|(a, b)| a.distance(*b) > 1e-4),
            "the layout must move uv2"
        );

        // UV Fuse picks the named set: a welded duplicate averages uv2 only.
        let mut duplicated = both.clone();
        let position = duplicated.positions[0];
        duplicated.add_point(position, Vec3::Y, Vec3::ONE, 1.0);
        let original_uv2 = duplicated.attributes.vectors["uv2"][0];
        let original_uv = duplicated.attributes.vectors["uv"][0];
        duplicated
            .attributes
            .vectors
            .get_mut("uv")
            .unwrap()
            .push(Vec3::new(0.2, 0.2, 0.0));
        duplicated
            .attributes
            .vectors
            .get_mut("uv2")
            .unwrap()
            .push(Vec3::new(0.8, 0.8, 0.0));
        let fused = crate::nodes::evaluate(
            crate::nodes::NodeKind::UvFuse,
            &[Some(&duplicated)],
            &crate::nodes::Values(vec![crate::nodes::Value::Text("uv2".to_string())]),
        );
        assert!(
            fused.attributes.vectors["uv2"][0] != original_uv2,
            "uv2 must be fused"
        );
        assert_eq!(fused.attributes.vectors["uv"][0], original_uv);
        assert_eq!(
            fused.attributes.vectors["uv"].last().copied(),
            Some(Vec3::new(0.2, 0.2, 0.0))
        );

        // UV Texture writes both named sets.
        let textured = crate::nodes::evaluate(
            crate::nodes::NodeKind::UvTexture,
            &[Some(&grid)],
            &crate::nodes::Values(vec![
                crate::nodes::Value::Enum(1),
                crate::nodes::Value::Float(2.0),
                crate::nodes::Value::Text("uv".to_string()),
                crate::nodes::Value::Text("uv2".to_string()),
            ]),
        );
        assert!(textured.attributes.vectors.contains_key("uv"));
        assert!(textured.attributes.vectors.contains_key("uv2"));
        assert_ne!(
            textured.attributes.vectors["uv"][0],
            textured.attributes.vectors["uv2"][0]
        );
    }

    #[test]
    fn texture_border_extends_island_uvs_with_border_quads() {
        let mut geo = grid_mesh(Vec2::new(2.0, 2.0), 1);
        let uvs: Vec<Vec3> = geo
            .positions
            .iter()
            .map(|point| Vec3::new(point.x * 0.5 + 0.5, point.z * 0.5 + 0.5, 0.0))
            .collect();
        geo.attributes.vectors.insert("uv".to_string(), uvs.clone());
        geo.attributes
            .vectors
            .insert("uv2".to_string(), uvs.iter().map(|uv| *uv * 2.0).collect());
        let base_prims = geo.logical_prim_count();
        let source_points = geo.point_count();
        let bordered = texture_border(&geo, "uv", 0.1, 2, "");
        assert_eq!(bordered.logical_prim_count(), base_prims + 4 * 2);
        assert_eq!(bordered.point_count(), source_points + 4 * 2 * 2);
        let border_uv = &bordered.attributes.vectors["uv"];
        let uv_min = border_uv
            .iter()
            .fold(f32::INFINITY, |acc, uv| acc.min(uv.x));
        let uv_max = border_uv
            .iter()
            .fold(f32::NEG_INFINITY, |acc, uv| acc.max(uv.x));
        assert!(uv_min < -0.09, "border extends past u = 0: {uv_min}");
        assert!(uv_max > 1.09, "border extends past u = 1: {uv_max}");
        assert_eq!(
            &bordered.attributes.vectors["uv2"][..source_points],
            &geo.attributes.vectors["uv2"][..],
            "only the chosen UV set gets border UVs; new points carry copied uv2 values"
        );
        assert!(
            bordered.attributes.vectors["uv2"][source_points..]
                .iter()
                .all(|uv| uv.x <= 2.0),
            "border UVs do not move uv2"
        );
        let uv2_bordered = texture_border(&geo, "uv2", 0.1, 1, "");
        assert!(
            uv2_bordered.attributes.vectors["uv2"]
                .iter()
                .any(|uv| uv.x > 2.05)
        );
        assert_eq!(
            &uv2_bordered.attributes.vectors["uv"][..source_points],
            &geo.attributes.vectors["uv"][..]
        );
        let grouped = texture_border(&geo, "uv", 0.1, 1, "0");
        assert_eq!(grouped.logical_prim_count(), base_prims + 4);
        let untouched = texture_border(&geo, "uv", 0.0, 2, "");
        assert_eq!(untouched.logical_prim_count(), base_prims);
    }

    #[test]
    fn material_assign_writes_per_face_material_texture_and_uv_set() {
        let geo = grid_mesh(Vec2::ONE, 2);
        assert_eq!(geo.logical_prim_count(), 4);
        let rows = geo.prim_storage_count();
        let assigned = material_assign(&geo, "0-1", "wood", "bark.png", "uv2");
        let material: Vec<&str> = assigned.prim_attributes.strings["shop_materialpath"]
            .iter()
            .map(String::as_str)
            .collect();
        let texture: Vec<&str> = assigned.prim_attributes.strings["texture"]
            .iter()
            .map(String::as_str)
            .collect();
        let uvset: Vec<&str> = assigned.prim_attributes.strings["uvset"]
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(material.len(), rows);
        for row in 0..rows {
            let selected = row < 4;
            assert_eq!(material[row], if selected { "wood" } else { "" });
            assert_eq!(texture[row], if selected { "bark.png" } else { "" });
            assert_eq!(uvset[row], if selected { "uv2" } else { "" });
        }
        let all = material_assign(&geo, "", "stone", "rock.png", "");
        assert!(
            all.prim_attributes.strings["texture"]
                .iter()
                .all(|value| value == "rock.png")
        );
        assert!(!all.prim_attributes.strings.contains_key("uvset"));
        let none = material_assign(&geo, "0", "", "", "");
        assert!(none.prim_attributes.strings.is_empty());
    }
}
