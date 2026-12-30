//! Group operators: create, combine, expand, shrink, promote, transfer and
//! delete for point, primitive, vertex and edge groups.
//!
//! Class indices match the Group Create node: 0 point, 1 primitive, 2 vertex,
//! 3 edge. A class of 4 (or `GUESS`) detects the class from the source group
//! name and falls back to points for numeric specifications.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use glam::Vec3;

use crate::geometry::Geometry;

pub const GUESS: usize = 4;
pub const GROUP_CLASSES: [&str; 4] = ["Point", "Primitive", "Vertex", "Edge"];
pub const GROUP_CLASSES_GUESS: [&str; 5] = ["Guess", "Point", "Primitive", "Vertex", "Edge"];

/// One selectable group entity with the point indices that support it and the
/// sample point used by transfer.
#[derive(Clone, Debug)]
struct Entity {
    points: Vec<u32>,
    sample: Vec3,
}

fn polygon_centroid(geo: &Geometry, points: &[u32]) -> Vec3 {
    if points.is_empty() {
        return Vec3::ZERO;
    }
    let mut sum = Vec3::ZERO;
    for point in points {
        sum += geo
            .positions
            .get(*point as usize)
            .copied()
            .unwrap_or(Vec3::ZERO);
    }
    sum / points.len() as f32
}

/// Every entity of one class, in its natural index order.
fn entities(geo: &Geometry, class: usize) -> Vec<Entity> {
    match class {
        1 => geo
            .logical_polygons()
            .iter()
            .map(|ring| Entity {
                points: ring.clone(),
                sample: polygon_centroid(geo, ring),
            })
            .collect(),
        2 => (0..geo.logical_vertex_count())
            .map(|vertex| {
                let point = geo.logical_vertex_point(vertex).unwrap_or(0);
                Entity {
                    points: vec![point],
                    sample: geo
                        .positions
                        .get(point as usize)
                        .copied()
                        .unwrap_or(Vec3::ZERO),
                }
            })
            .collect(),
        3 => geo
            .unique_edges()
            .iter()
            .map(|[a, b]| {
                let pa = geo
                    .positions
                    .get(*a as usize)
                    .copied()
                    .unwrap_or(Vec3::ZERO);
                let pb = geo
                    .positions
                    .get(*b as usize)
                    .copied()
                    .unwrap_or(Vec3::ZERO);
                Entity {
                    points: vec![*a, *b],
                    sample: (pa + pb) * 0.5,
                }
            })
            .collect(),
        _ => (0..geo.point_count())
            .map(|point| Entity {
                points: vec![point as u32],
                sample: geo.positions.get(point).copied().unwrap_or(Vec3::ZERO),
            })
            .collect(),
    }
}

/// The index of the first class that holds a group called `name`.
fn detect_class(geo: &Geometry, spec: &str, requested: usize) -> usize {
    if requested < 4 {
        return requested;
    }
    let name = spec.trim().strip_prefix('@').unwrap_or(spec.trim());
    if !name.is_empty() {
        if geo.groups.points.contains_key(name) {
            return 0;
        }
        if geo.prim_groups.contains_key(name) {
            return 1;
        }
        if geo.vertex_groups.corners.contains_key(name) {
            return 2;
        }
        if geo.edge_groups.edges.contains_key(name) {
            return 3;
        }
    }
    // A numeric point range is the default for expand and transfer.
    0
}

/// Resolve a group specification to entity indices of one class.
fn resolve(geo: &Geometry, spec: &str, class: usize) -> Vec<u32> {
    match class {
        1 => geo.prim_group(spec),
        2 => {
            let trimmed = spec.trim();
            let name = trimmed.strip_prefix('@').unwrap_or(trimmed);
            let count = geo.logical_vertex_count();
            if !name.is_empty()
                && let Some(members) = geo.vertex_groups.corners.get(name)
            {
                let mut indices: Vec<u32> = members
                    .iter()
                    .copied()
                    .filter(|index| (*index as usize) < count)
                    .collect();
                indices.sort_unstable();
                indices.dedup();
                return indices;
            }
            crate::attributes::parse_group(spec, count)
        }
        3 => {
            let entities = entities(geo, 3);
            let trimmed = spec.trim();
            let name = trimmed.strip_prefix('@').unwrap_or(trimmed);
            if !name.is_empty()
                && let Some(members) = geo.edge_groups.edges.get(name)
            {
                let lookup: HashMap<[u32; 2], u32> = entities
                    .iter()
                    .enumerate()
                    .map(|(index, entity)| {
                        let a = entity.points.first().copied().unwrap_or(0);
                        let b = entity.points.get(1).copied().unwrap_or(0);
                        ([a.min(b), a.max(b)], index as u32)
                    })
                    .collect();
                let mut indices: Vec<u32> = members
                    .iter()
                    .filter_map(|pair| {
                        let key = [pair[0].min(pair[1]), pair[0].max(pair[1])];
                        lookup.get(&key).copied()
                    })
                    .collect();
                indices.sort_unstable();
                indices.dedup();
                return indices;
            }
            let mut indices: Vec<u32> = geo
                .edge_group(spec)
                .iter()
                .filter_map(|pair| {
                    let key = [pair[0].min(pair[1]), pair[0].max(pair[1])];
                    entities.iter().position(|entity| {
                        let a = entity.points.first().copied().unwrap_or(0);
                        let b = entity.points.get(1).copied().unwrap_or(0);
                        [a.min(b), a.max(b)] == key
                    })
                })
                .map(|index| index as u32)
                .collect();
            if indices.is_empty() && (trimmed.is_empty() || trimmed == "*") {
                indices = (0..entities.len() as u32).collect();
            } else if indices.is_empty() {
                // A numeric edge-number range selects edges by index.
                for index in crate::attributes::parse_group(spec, entities.len()) {
                    indices.push(index);
                }
            }
            indices.sort_unstable();
            indices.dedup();
            indices
        }
        _ => geo.point_group(spec),
    }
}

fn write_members(geo: &mut Geometry, name: &str, class: usize, members: Vec<u32>) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    let count = entities(geo, class).len();
    let mut members: Vec<u32> = members
        .into_iter()
        .filter(|index| (*index as usize) < count)
        .collect();
    members.sort_unstable();
    members.dedup();
    match class {
        1 => {
            geo.prim_groups.insert(name.to_string(), members);
        }
        2 => {
            geo.vertex_groups.corners.insert(name.to_string(), members);
        }
        3 => {
            let all = entities(geo, 3);
            let edges: Vec<[u32; 2]> = members
                .iter()
                .filter_map(|index| all.get(*index as usize))
                .map(|entity| {
                    let a = entity.points.first().copied().unwrap_or(0);
                    let b = entity.points.get(1).copied().unwrap_or(0);
                    [a.min(b), a.max(b)]
                })
                .collect();
            geo.edge_groups.edges.insert(name.to_string(), edges);
        }
        _ => {
            geo.groups.points.insert(name.to_string(), members);
        }
    }
}

fn combine_map(
    map: &mut BTreeMap<String, Vec<u32>>,
    first: &str,
    second: &str,
    target: &str,
    mode: usize,
) {
    let target = target.trim();
    if target.is_empty() {
        return;
    }
    let left = map.get(first.trim()).cloned().unwrap_or_default();
    let right = map.get(second.trim()).cloned().unwrap_or_default();
    let mut members = match mode {
        1 => left
            .iter()
            .copied()
            .filter(|index| right.binary_search(index).is_ok())
            .collect(),
        2 => left
            .iter()
            .copied()
            .filter(|index| right.binary_search(index).is_err())
            .collect(),
        _ => {
            let mut members = left;
            members.extend(right);
            members
        }
    };
    members.sort_unstable();
    members.dedup();
    map.insert(target.to_string(), members);
}

/// Group Create: insert a group on the chosen class from a spec.
pub fn group_create(geo: &Geometry, name: &str, members: &str, class: usize) -> Geometry {
    let mut out = geo.clone();
    let name = name.trim();
    if name.is_empty() {
        return out;
    }
    let class = class.min(3);
    let indices = resolve(&out, members, class);
    write_members(&mut out, name, class, indices);
    out
}

/// Group Combine: union (0), intersection (1) or difference (2) on all four
/// classes at once. A group missing on a class reads as empty.
pub fn group_combine(
    geo: &Geometry,
    first: &str,
    second: &str,
    target: &str,
    mode: usize,
) -> Geometry {
    let mut out = geo.clone();
    combine_map(&mut out.groups.points, first, second, target, mode);
    combine_map(&mut out.prim_groups, first, second, target, mode);
    combine_map(&mut out.vertex_groups.corners, first, second, target, mode);
    // Edge members are stored as point pairs, so combine them as sets of pairs.
    let target = target.trim();
    if !target.is_empty() {
        let left = out
            .edge_groups
            .edges
            .get(first.trim())
            .cloned()
            .unwrap_or_default();
        let right = out
            .edge_groups
            .edges
            .get(second.trim())
            .cloned()
            .unwrap_or_default();
        let mut members: Vec<[u32; 2]> = match mode {
            1 => left
                .iter()
                .copied()
                .filter(|pair| right.binary_search(pair).is_ok())
                .collect(),
            2 => left
                .iter()
                .copied()
                .filter(|pair| right.binary_search(pair).is_err())
                .collect(),
            _ => {
                let mut members = left;
                members.extend(right);
                members
            }
        };
        members.sort_unstable();
        members.dedup();
        out.edge_groups.edges.insert(target.to_string(), members);
    }
    out
}

/// Point adjacency and edge-use counts from the logical primitives.
fn mesh_topology(geo: &Geometry) -> (Vec<Vec<u32>>, Vec<bool>) {
    let points = geo.point_count();
    let mut neighbours: Vec<HashSet<u32>> = vec![HashSet::new(); points];
    let mut uses: HashMap<[u32; 2], usize> = HashMap::new();
    for ring in geo.logical_polygons() {
        if ring.len() < 2 {
            continue;
        }
        for index in 0..ring.len() {
            let a = ring[index];
            let b = ring[(index + 1) % ring.len()];
            if (a as usize) >= points || (b as usize) >= points || a == b {
                continue;
            }
            neighbours[a as usize].insert(b);
            neighbours[b as usize].insert(a);
            *uses.entry([a.min(b), a.max(b)]).or_insert(0) += 1;
        }
    }
    let mut boundary = vec![false; points];
    for (edge, count) in &uses {
        if *count <= 1 {
            if let Some(slot) = boundary.get_mut(edge[0] as usize) {
                *slot = true;
            }
            if let Some(slot) = boundary.get_mut(edge[1] as usize) {
                *slot = true;
            }
        }
    }
    let neighbours = neighbours
        .into_iter()
        .map(|set| set.into_iter().collect())
        .collect();
    (neighbours, boundary)
}

fn prim_adjacency(geo: &Geometry, polygons: &[Vec<u32>]) -> Vec<Vec<u32>> {
    let mut edge_prims: HashMap<[u32; 2], Vec<u32>> = HashMap::new();
    for (prim, ring) in polygons.iter().enumerate() {
        for index in 0..ring.len() {
            let a = ring[index];
            let b = ring[(index + 1) % ring.len()];
            if a == b {
                continue;
            }
            edge_prims
                .entry([a.min(b), a.max(b)])
                .or_default()
                .push(prim as u32);
        }
    }
    let mut adjacency = vec![Vec::new(); polygons.len()];
    for prims in edge_prims.values() {
        for &a in prims {
            for &b in prims {
                if a != b && !adjacency[a as usize].contains(&b) {
                    adjacency[a as usize].push(b);
                }
            }
        }
    }
    adjacency
}

fn boundary_points(
    support: &HashSet<u32>,
    neighbours: &[Vec<u32>],
    mesh_boundary: &[bool],
) -> HashSet<u32> {
    let mut boundary: HashSet<u32> = HashSet::new();
    for point in support {
        let index = *point as usize;
        if mesh_boundary.get(index).copied().unwrap_or(false) {
            boundary.insert(*point);
            continue;
        }
        if neighbours
            .get(index)
            .is_some_and(|list| list.iter().any(|next| !support.contains(next)))
        {
            boundary.insert(*point);
        }
    }
    boundary
}

/// Shared expand (positive steps) and shrink (negative steps or `shrink`)
/// for all four classes. `class` may be `GUESS` to detect from the source
/// group name.
pub fn group_expand(
    geo: &Geometry,
    spec: &str,
    name: &str,
    steps: i32,
    class: usize,
    shrink: bool,
) -> Geometry {
    let mut out = geo.clone();
    let name = name.trim();
    if name.is_empty() || steps == 0 {
        return out;
    }
    let class = detect_class(geo, spec, class);
    let entities = entities(geo, class);
    if entities.is_empty() {
        return out;
    }
    let mut members: BTreeSet<u32> = resolve(geo, spec, class).into_iter().collect();
    let (neighbours, mesh_boundary) = mesh_topology(geo);
    let shrink = shrink || steps < 0;
    let mut remaining = steps.abs().min(64);
    if shrink {
        while remaining > 0 {
            remaining -= 1;
            if members.is_empty() {
                break;
            }
            let mut support: HashSet<u32> = HashSet::new();
            for member in &members {
                if let Some(entity) = entities.get(*member as usize) {
                    support.extend(entity.points.iter().copied());
                }
            }
            let boundary = boundary_points(&support, &neighbours, &mesh_boundary);
            let removed: Vec<u32> = members
                .iter()
                .copied()
                .filter(|member| {
                    entities.get(*member as usize).is_some_and(|entity| {
                        entity.points.iter().any(|point| boundary.contains(point))
                    })
                })
                .collect();
            for member in removed {
                members.remove(&member);
            }
        }
    } else {
        // Entity adjacency for each class.
        let adjacency: Vec<Vec<u32>> = match class {
            1 => {
                let polygons: Vec<Vec<u32>> = entities
                    .iter()
                    .map(|entity| entity.points.clone())
                    .collect();
                prim_adjacency(geo, &polygons)
            }
            3 => {
                let mut adjacency = vec![Vec::new(); entities.len()];
                let mut by_point: HashMap<u32, Vec<u32>> = HashMap::new();
                for (index, entity) in entities.iter().enumerate() {
                    for point in &entity.points {
                        by_point.entry(*point).or_default().push(index as u32);
                    }
                }
                for list in by_point.values() {
                    for &a in list {
                        for &b in list {
                            if a != b && !adjacency[a as usize].contains(&b) {
                                adjacency[a as usize].push(b);
                            }
                        }
                    }
                }
                adjacency
            }
            2 => {
                // Vertex groups grow across shared points and mesh edges.
                let mut by_point: HashMap<u32, Vec<u32>> = HashMap::new();
                for (index, entity) in entities.iter().enumerate() {
                    for point in &entity.points {
                        by_point.entry(*point).or_default().push(index as u32);
                    }
                }
                let mut adjacency = vec![Vec::new(); entities.len()];
                for (index, entity) in entities.iter().enumerate() {
                    let point = entity.points.first().copied().unwrap_or(0);
                    let mut reach: Vec<u32> = vec![point];
                    if let Some(list) = neighbours.get(point as usize) {
                        reach.extend(list.iter().copied());
                    }
                    for other in reach {
                        if let Some(list) = by_point.get(&other) {
                            for &candidate in list {
                                if candidate as usize != index
                                    && !adjacency[index].contains(&candidate)
                                {
                                    adjacency[index].push(candidate);
                                }
                            }
                        }
                    }
                }
                adjacency
            }
            _ => (0..entities.len())
                .map(|index| neighbours.get(index).cloned().unwrap_or_default())
                .collect(),
        };
        while remaining > 0 {
            remaining -= 1;
            let mut grown = members.clone();
            for member in &members {
                if let Some(list) = adjacency.get(*member as usize) {
                    for next in list {
                        if (*next as usize) < entities.len() {
                            grown.insert(*next);
                        }
                    }
                }
            }
            members = grown;
        }
    }
    let mut result: Vec<u32> = members.into_iter().collect();
    result.retain(|index| (*index as usize) < entities.len());
    write_members(&mut out, name, class, result);
    out
}

/// Group Shrink: remove boundary members from a group of any class.
pub fn group_shrink(geo: &Geometry, spec: &str, name: &str, steps: i32, class: usize) -> Geometry {
    group_expand(geo, spec, name, steps.abs().max(1), class, true)
}

/// Group Promote: convert a group from one class to another.
pub fn group_promote(
    geo: &Geometry,
    from: &str,
    to: &str,
    from_class: usize,
    to_class: usize,
) -> Geometry {
    let mut out = geo.clone();
    let to = to.trim();
    if to.is_empty() || from.trim().is_empty() {
        return out;
    }
    let source_class = detect_class(geo, from, from_class);
    let target_class = to_class.min(3);
    let source_members: HashSet<u32> = resolve(geo, from, source_class).into_iter().collect();
    let source_entities = entities(geo, source_class);
    let source_points: HashSet<u32> = source_members
        .iter()
        .filter_map(|index| source_entities.get(*index as usize))
        .flat_map(|entity| entity.points.iter().copied())
        .collect();
    let source_edges: HashSet<[u32; 2]> = source_entities
        .iter()
        .enumerate()
        .filter(|(index, _)| source_members.contains(&(*index as u32)))
        .filter_map(|(_, entity)| {
            if entity.points.len() == 2 {
                Some(entity.points.clone())
            } else {
                None
            }
        })
        .map(|pair| [pair[0].min(pair[1]), pair[0].max(pair[1])])
        .collect();
    let prims = geo.logical_polygons();
    let result: Vec<u32> = match target_class {
        1 => prims
            .iter()
            .enumerate()
            .filter(|(index, ring)| match source_class {
                0 | 2 => !ring.is_empty() && ring.iter().all(|point| source_points.contains(point)),
                3 => {
                    !ring.is_empty()
                        && (0..ring.len()).all(|index| {
                            let a = ring[index];
                            let b = ring[(index + 1) % ring.len()];
                            source_edges.contains(&[a.min(b), a.max(b)])
                        })
                }
                _ => source_members.contains(&(*index as u32)),
            })
            .map(|(index, _)| index as u32)
            .collect(),
        2 => (0..geo.logical_vertex_count() as u32)
            .filter(|vertex| {
                let point = geo.logical_vertex_point(*vertex as usize).unwrap_or(0);
                match source_class {
                    0 | 2 => source_points.contains(&point),
                    1 => {
                        // Vertex belongs to a source primitive.
                        let (prim, _) = match geo.logical_vertex_location(*vertex as usize) {
                            Some(location) => location,
                            None => return false,
                        };
                        source_entities.get(prim).is_some_and(|_| {
                            source_members.iter().any(|member| {
                                source_entities.get(*member as usize).is_some_and(|entity| {
                                    !entity.points.is_empty()
                                        && prims
                                            .get(prim)
                                            .is_some_and(|ring| ring == &entity.points)
                                })
                            })
                        })
                    }
                    _ => {
                        // Vertex on a member edge.
                        let (prim, corner) = match geo.logical_vertex_location(*vertex as usize) {
                            Some(location) => location,
                            None => return false,
                        };
                        let Some(ring) = prims.get(prim) else {
                            return false;
                        };
                        if ring.is_empty() {
                            return false;
                        }
                        let next = ring[(corner + 1) % ring.len()];
                        let prev = ring[(corner + ring.len() - 1) % ring.len()];
                        let here = ring[corner.min(ring.len() - 1)];
                        source_edges.contains(&[here.min(next), here.max(next)])
                            || source_edges.contains(&[prev.min(here), prev.max(here)])
                    }
                }
            })
            .collect(),
        3 => {
            let mut selected: BTreeSet<[u32; 2]> = BTreeSet::new();
            for (prim, ring) in prims.iter().enumerate() {
                if ring.is_empty() {
                    continue;
                }
                for index in 0..ring.len() {
                    let a = ring[index];
                    let b = ring[(index + 1) % ring.len()];
                    let key = [a.min(b), a.max(b)];
                    let keep = match source_class {
                        0 => source_points.contains(&a) && source_points.contains(&b),
                        1 => source_members.contains(&(prim as u32)),
                        2 => {
                            let va = geo.logical_vertex_index(prim, index);
                            let vb = geo.logical_vertex_index(prim, (index + 1) % ring.len());
                            va.is_some_and(|v| source_members.contains(&(v as u32)))
                                && vb.is_some_and(|v| source_members.contains(&(v as u32)))
                        }
                        _ => source_edges.contains(&key),
                    };
                    if keep {
                        selected.insert(key);
                    }
                }
            }
            let all = entities(geo, 3);
            all.iter()
                .enumerate()
                .filter(|(_, entity)| {
                    let a = entity.points.first().copied().unwrap_or(0);
                    let b = entity.points.get(1).copied().unwrap_or(0);
                    selected.contains(&[a.min(b), a.max(b)])
                })
                .map(|(index, _)| index as u32)
                .collect()
        }
        _ => source_points.iter().copied().collect(),
    };
    write_members(&mut out, to, target_class, result);
    out
}

/// Group Transfer: copy a group from the second input to the first. Every
/// entity of the chosen class joins when its sample point is within
/// `distance` of a source member sample; a zero distance takes the nearest
/// source member.
pub fn group_transfer(
    target: &Geometry,
    source: &Geometry,
    spec: &str,
    distance: f32,
    requested_class: usize,
) -> Geometry {
    let mut out = target.clone();
    let name = spec.trim();
    let name = name.strip_prefix('@').unwrap_or(name);
    if name.is_empty() {
        return out;
    }
    let class = detect_class(source, spec, requested_class);
    let source_members = resolve(source, spec, class);
    let source_entities = entities(source, class);
    let source_samples: Vec<Vec3> = source_members
        .iter()
        .filter_map(|index| {
            source_entities
                .get(*index as usize)
                .map(|entity| entity.sample)
        })
        .collect();
    let target_entities = entities(target, class);
    if source_samples.is_empty() || target_entities.is_empty() {
        write_members(&mut out, name, class, Vec::new());
        return out;
    }
    // Guard huge pair counts like the old point transfer did.
    if source_samples.len().saturating_mul(target_entities.len()) > 4_000_000 {
        return out;
    }
    let limit = distance.max(0.0);
    let limit_squared = limit * limit;
    let mut result = Vec::new();
    for (index, entity) in target_entities.iter().enumerate() {
        let mut best = f32::INFINITY;
        for sample in &source_samples {
            let squared = (entity.sample - *sample).length_squared();
            if squared < best {
                best = squared;
            }
        }
        if limit <= f32::EPSILON || best <= limit_squared {
            result.push(index as u32);
        }
    }
    write_members(&mut out, name, class, result);
    out
}

/// Group Delete: remove a group from every class.
pub fn group_delete(geo: &Geometry, spec: &str) -> Geometry {
    let mut out = geo.clone();
    for token in spec.split([' ', ',', '\t', '\n']) {
        let name = token.trim().trim_start_matches('@');
        if name.is_empty() {
            continue;
        }
        out.groups.points.remove(name);
        out.prim_groups.remove(name);
        out.vertex_groups.corners.remove(name);
        out.edge_groups.edges.remove(name);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{box_mesh, grid_mesh};
    use glam::Vec2;

    #[test]
    fn group_create_and_delete_cover_all_four_classes() {
        let grid = grid_mesh(Vec2::splat(2.0), 2);
        let created = group_create(&grid, "pts", "0-2", 0);
        assert_eq!(created.groups.points["pts"], vec![0, 1, 2]);
        let created = group_create(&grid, "prims", "0-1", 1);
        assert_eq!(created.prim_groups["prims"], vec![0, 1]);
        let created = group_create(&grid, "verts", "0-3", 2);
        assert_eq!(created.vertex_groups.corners["verts"], vec![0, 1, 2, 3]);
        let created = group_create(&created, "edges", "0 1", 3);
        let edge_count = created.edge_groups.edges["edges"].len();
        assert!(edge_count > 0);
        let deleted = group_delete(&created, "pts prims verts edges");
        assert!(deleted.groups.points.is_empty());
        assert!(deleted.prim_groups.is_empty());
        assert!(deleted.vertex_groups.corners.is_empty());
        assert!(deleted.edge_groups.edges.is_empty());
    }

    #[test]
    fn group_combine_union_intersect_difference_includes_primitives() {
        let grid = grid_mesh(Vec2::splat(2.0), 2);
        let mut geo = group_create(&grid, "a", "0-1", 1);
        geo = group_create(&geo, "b", "1-2", 1);
        let union = group_combine(&geo, "a", "b", "both", 0);
        assert_eq!(union.prim_groups["both"], vec![0, 1, 2]);
        let intersect = group_combine(&geo, "a", "b", "both", 1);
        assert_eq!(intersect.prim_groups["both"], vec![1]);
        let difference = group_combine(&geo, "a", "b", "both", 2);
        assert_eq!(difference.prim_groups["both"], vec![0]);
        let mut with_points = group_create(&geo, "pa", "0-1", 0);
        with_points = group_create(&with_points, "pb", "1-3", 0);
        let combined = group_combine(&with_points, "pa", "pb", "pc", 0);
        assert_eq!(combined.groups.points["pc"], vec![0, 1, 2, 3]);
    }

    #[test]
    fn group_expand_and_shrink_work_on_points() {
        let grid = grid_mesh(Vec2::splat(2.0), 3);
        let seed = group_create(&grid, "seed", "10", 0);
        // Point 10 is (2,2) of the 4 x 4 point grid; its neighbours are 6, 9, 11 and 14.
        let grown = group_expand(&seed, "seed", "grown", 1, GUESS, false);
        assert_eq!(grown.groups.points["grown"], vec![6, 9, 10, 11, 14]);
        let all = group_create(&grid, "all", "*", 0);
        let expanded_all = group_expand(&all, "all", "inner", 1, GUESS, false);
        assert_eq!(expanded_all.groups.points["inner"].len(), 16);
        let shrunk = group_shrink(&all, "all", "core", 1, GUESS);
        assert_eq!(shrunk.groups.points["core"], vec![5, 6, 9, 10]);
        let twice = group_shrink(&all, "all", "core", 2, GUESS);
        assert!(twice.groups.points["core"].is_empty());
    }

    #[test]
    fn group_expand_and_shrink_work_on_primitives() {
        let grid = grid_mesh(Vec2::splat(3.0), 3);
        let seed = group_create(&grid, "seed", "0", 1);
        let grown = group_expand(&seed, "seed", "grown", 1, GUESS, false);
        // Prim 0 shares edges with prim 1 (right) and prim 3 (below).
        assert_eq!(grown.prim_groups["grown"], vec![0, 1, 3]);
        let grown2 = group_expand(&seed, "seed", "grown", 2, GUESS, false);
        assert_eq!(grown2.prim_groups["grown"], vec![0, 1, 2, 3, 4, 6]);
        let all = group_create(&grid, "all", "*", 1);
        assert_eq!(all.prim_groups["all"].len(), 9);
        let shrunk = group_shrink(&all, "all", "core", 1, GUESS);
        assert_eq!(
            shrunk.prim_groups["core"],
            vec![4],
            "only the centre quad survives"
        );
    }

    #[test]
    fn group_expand_and_shrink_work_on_edges_and_vertices() {
        let grid = grid_mesh(Vec2::splat(3.0), 3);
        let all_edges = group_create(&grid, "all_edges", "*", 3);
        let edge_total = grid.unique_edges().len();
        assert_eq!(all_edges.edge_groups.edges["all_edges"].len(), edge_total);
        let grown = group_expand(&all_edges, "all_edges", "grown", 1, GUESS, false);
        assert_eq!(grown.edge_groups.edges["grown"].len(), edge_total);
        let shrunk = group_shrink(&all_edges, "all_edges", "inner", 1, GUESS);
        assert!(shrunk.edge_groups.edges["inner"].len() < edge_total);
        assert!(!shrunk.edge_groups.edges["inner"].is_empty());

        let seed_edge = group_create(&grid, "seed", "0", 3);
        let grown_edge = group_expand(&seed_edge, "seed", "grown", 1, GUESS, false);
        assert!(grown_edge.edge_groups.edges["grown"].len() > 1);

        let all_vertices = group_create(&grid, "all_vertices", "*", 2);
        let vertex_total = grid.logical_vertex_count();
        assert_eq!(
            all_vertices.vertex_groups.corners["all_vertices"].len(),
            vertex_total
        );
        let shrunk_vertices = group_shrink(&all_vertices, "all_vertices", "inner", 1, GUESS);
        assert!(shrunk_vertices.vertex_groups.corners["inner"].len() < vertex_total);
        assert!(!shrunk_vertices.vertex_groups.corners["inner"].is_empty());
        let seed_vertex = group_create(&grid, "seed", "0", 2);
        let grown_vertex = group_expand(&seed_vertex, "seed", "grown", 1, GUESS, false);
        assert!(
            grown_vertex.vertex_groups.corners["grown"].len() > 1,
            "vertex groups grow across shared points"
        );
    }

    #[test]
    fn group_promote_converts_between_all_classes() {
        let grid = grid_mesh(Vec2::splat(2.0), 2);
        let seed = group_create(&grid, "seed", "0", 1);
        let from_prim = group_promote(&seed, "seed", "points", GUESS, 0);
        assert_eq!(from_prim.groups.points["points"], vec![0, 1, 3, 4]);
        let from_prim_edges = group_promote(&seed, "seed", "edges", GUESS, 3);
        assert_eq!(from_prim_edges.edge_groups.edges["edges"].len(), 4);
        let from_prim_vertices = group_promote(&seed, "seed", "verts", GUESS, 2);
        assert_eq!(
            from_prim_vertices.vertex_groups.corners["verts"],
            vec![0, 1, 2, 3]
        );

        let points = group_create(&grid, "pts", "0-3", 0);
        let to_prim = group_promote(&points, "pts", "only", GUESS, 1);
        assert!(
            to_prim.prim_groups["only"].is_empty(),
            "no prim is fully inside 0-3"
        );
        let full_points = group_create(&grid, "all_pts", "*", 0);
        let to_prims = group_promote(&full_points, "all_pts", "all_prims", GUESS, 1);
        assert_eq!(to_prims.prim_groups["all_prims"], vec![0, 1, 2, 3]);
        let to_edges = group_promote(&full_points, "all_pts", "all_edges", GUESS, 3);
        assert_eq!(
            to_edges.edge_groups.edges["all_edges"].len(),
            grid.unique_edges().len()
        );
        let to_verts = group_promote(&full_points, "all_pts", "all_verts", GUESS, 2);
        assert_eq!(
            to_verts.vertex_groups.corners["all_verts"].len(),
            grid.logical_vertex_count()
        );

        let edges = group_create(&grid, "eds", "0-1", 3);
        let edge_points = group_promote(&edges, "eds", "eps", GUESS, 0);
        assert_eq!(edge_points.groups.points["eps"], vec![0, 1]);
        let edge_prims = group_promote(&edges, "eds", "eprims", GUESS, 1);
        assert!(
            edge_prims.prim_groups["eprims"].is_empty(),
            "no prim has only edge 0-1"
        );
        let edge_verts = group_promote(&edges, "eds", "everts", GUESS, 2);
        assert_eq!(edge_verts.vertex_groups.corners["everts"], vec![0, 3]);

        let vertices = group_create(&grid, "vs", "0-3", 2);
        let vertex_points = group_promote(&vertices, "vs", "vpts", GUESS, 0);
        assert_eq!(vertex_points.groups.points["vpts"], vec![0, 1, 3, 4]);
        let vertex_prims = group_promote(&vertices, "vs", "vprims", GUESS, 1);
        assert_eq!(vertex_prims.prim_groups["vprims"], vec![0]);
        let vertex_edges = group_promote(&vertices, "vs", "vedges", GUESS, 3);
        assert_eq!(vertex_edges.edge_groups.edges["vedges"].len(), 4);
    }

    #[test]
    fn group_transfer_copies_all_four_classes_by_nearest_member() {
        let source = grid_mesh(Vec2::splat(2.0), 2);
        let mut target = source.clone();
        for position in &mut target.positions {
            position.y += 0.15;
        }
        let point_group = group_create(&source, "g", "0", 0);
        let transferred = group_transfer(&target, &point_group, "g", 0.3, GUESS);
        assert!(transferred.groups.points["g"].contains(&0));
        assert!(!transferred.groups.points["g"].contains(&2));

        let prim_group = group_create(&source, "gp", "0", 1);
        let transferred = group_transfer(&target, &prim_group, "gp", 0.5, GUESS);
        assert!(transferred.prim_groups["gp"].contains(&0));
        assert!(!transferred.prim_groups["gp"].contains(&3));

        let edge_group = group_create(&source, "ge", "0", 3);
        let transferred = group_transfer(&target, &edge_group, "ge", 0.5, GUESS);
        assert!(!transferred.edge_groups.edges["ge"].is_empty());
        let vertex_group = group_create(&source, "gv", "0", 2);
        let transferred = group_transfer(&target, &vertex_group, "gv", 0.5, GUESS);
        assert!(transferred.vertex_groups.corners["gv"].contains(&0));

        let far = box_mesh(Vec3::splat(1.0), 1);
        let mut far_target = far.clone();
        far_target
            .positions
            .iter_mut()
            .for_each(|p| *p += Vec3::new(5.0, 0.0, 0.0));
        let waited = group_transfer(&far_target, &group_create(&far, "g", "*", 0), "g", 1.0, 0);
        assert!(waited.groups.points["g"].is_empty());
    }

    #[test]
    fn group_transfer_explicit_class_allows_a_different_requested_class() {
        let source = grid_mesh(Vec2::splat(2.0), 2);
        let target = source.clone();
        let prims = group_create(&source, "g", "0", 1);
        let transferred = group_transfer(&target, &prims, "g", 0.3, 1);
        assert_eq!(transferred.prim_groups["g"], vec![0]);
    }
}
