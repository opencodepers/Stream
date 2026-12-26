//! Twelve labs systems: half-edge topology, repair, Catmull-Clark,
//! UV packing, heightfields, erosion, ocean, hair guides, wire, Bezier
//! surfaces, attribute conversion and volume isosurfaces.
//!
//! These operators are deliberately additive. They read and write the same
//! `Geometry` buffers as every other SOP, so they work in an existing network
//! without converting the rest of the library to a new mesh type.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use glam::{Vec2, Vec3};
use noise::NoiseFn;

use crate::attributes::Attributes;
use crate::geometry::{self, Geometry};

// ---- half-edge topology -------------------------------------------------------

/// One directed triangle corner and its opposite corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HalfEdge {
    pub origin: u32,
    pub face: u32,
    pub next: u32,
    pub twin: Option<u32>,
}

/// Triangle adjacency built from the index list. Every edge has two
/// half-edges when it is manifold, one when it is a boundary, and none when
/// the faces around it are non-manifold.
#[derive(Clone, Debug, Default)]
pub struct HalfEdgeMesh {
    pub half_edges: Vec<HalfEdge>,
    pub face_count: usize,
    edge_faces: BTreeMap<[u32; 2], Vec<u32>>,
}

impl HalfEdgeMesh {
    /// Build adjacency from positions, not raw indices. Flat-shaded generators
    /// store one point per face, so welding by position is required before an
    /// edge can have two faces. Returned groups use the welded representative
    /// points; those indices are valid on the original geometry.
    pub fn build(geo: &Geometry) -> Self {
        let reps = crate::sop_extra::weld(geo, 1e-5);
        let mut half_edges = Vec::with_capacity(geo.tri_count() * 3);
        let mut face_count = 0usize;
        for tri in geo.indices.chunks_exact(3) {
            if tri.iter().any(|index| *index as usize >= reps.len()) {
                continue;
            }
            let mapped = [
                reps[tri[0] as usize],
                reps[tri[1] as usize],
                reps[tri[2] as usize],
            ];
            if mapped[0] == mapped[1] || mapped[1] == mapped[2] || mapped[2] == mapped[0] {
                continue;
            }
            let base = half_edges.len() as u32;
            for corner in 0..3 {
                half_edges.push(HalfEdge {
                    origin: mapped[corner],
                    face: face_count as u32,
                    next: base + ((corner + 1) % 3) as u32,
                    twin: None,
                });
            }
            face_count += 1;
        }

        let mut edge_faces: BTreeMap<[u32; 2], Vec<u32>> = BTreeMap::new();
        for (index, half) in half_edges.iter().enumerate() {
            let origin = half.origin;
            let destination = half_edges[half.next as usize].origin;
            let key = edge_key(origin, destination);
            edge_faces.entry(key).or_default().push(index as u32);
        }

        let twins: Vec<(u32, u32)> = edge_faces
            .values()
            .filter(|corners| corners.len() == 2)
            .map(|corners| (corners[0], corners[1]))
            .collect();
        for (a, b) in twins {
            half_edges[a as usize].twin = Some(b);
            half_edges[b as usize].twin = Some(a);
        }

        Self {
            half_edges,
            face_count,
            edge_faces,
        }
    }

    pub fn edges(&self) -> Vec<[u32; 2]> {
        self.edge_faces.keys().copied().collect()
    }

    pub fn boundary_edges(&self) -> Vec<[u32; 2]> {
        self.edge_faces
            .iter()
            .filter(|(_, faces)| faces.len() == 1)
            .map(|(edge, _)| *edge)
            .collect()
    }

    pub fn nonmanifold_edges(&self) -> Vec<[u32; 2]> {
        self.edge_faces
            .iter()
            .filter(|(_, faces)| faces.len() > 2)
            .map(|(edge, _)| *edge)
            .collect()
    }

    /// Points joined to `point` by one edge, sorted and deduplicated.
    pub fn vertex_neighbors(&self, point: u32) -> Vec<u32> {
        let mut neighbors = Vec::new();
        for half in &self.half_edges {
            if half.origin == point {
                neighbors.push(self.half_edges[half.next as usize].origin);
            }
        }
        neighbors.sort_unstable();
        neighbors.dedup();
        neighbors
    }

    /// Every edge of every face that contains `seed`, sorted. On a triangle
    /// mesh this is the one-face ring around a seed edge.
    pub fn edge_ring(&self, seed: [u32; 2]) -> Vec<[u32; 2]> {
        let seed = edge_key(seed[0], seed[1]);
        let mut ring = HashSet::new();
        let Some(corners) = self.edge_faces.get(&seed) else {
            return Vec::new();
        };
        for corner in corners {
            let face = self.half_edges[*corner as usize].face;
            for half in self.half_edges.iter().filter(|half| half.face == face) {
                ring.insert(edge_key(
                    half.origin,
                    self.half_edges[half.next as usize].origin,
                ));
            }
        }
        let mut ring: Vec<[u32; 2]> = ring.into_iter().collect();
        ring.sort_unstable();
        ring
    }

    /// Walk a boundary chain from `seed`. Interior edges return only the seed.
    pub fn boundary_loop(&self, seed: [u32; 2]) -> Vec<[u32; 2]> {
        let seed = edge_key(seed[0], seed[1]);
        if !self
            .edge_faces
            .get(&seed)
            .is_some_and(|faces| faces.len() == 1)
        {
            return vec![seed];
        }
        let mut loop_edges = vec![seed];
        let mut used = HashSet::from([seed]);
        let mut current = seed;
        for _ in 0..self.edge_faces.len() {
            let mut next = None;
            for candidate in self.boundary_edges() {
                if used.contains(&candidate) || !shares_endpoint(candidate, current) {
                    continue;
                }
                if at_boundary_vertex(candidate, current, &self.boundary_edges()) {
                    next = Some(candidate);
                    break;
                }
            }
            let Some(candidate) = next else {
                break;
            };
            used.insert(candidate);
            loop_edges.push(candidate);
            current = candidate;
            if candidate == seed {
                break;
            }
        }
        loop_edges
    }
}

fn edge_key(a: u32, b: u32) -> [u32; 2] {
    if a <= b { [a, b] } else { [b, a] }
}

fn parse_seed(spec: &str) -> Option<[u32; 2]> {
    let (first, second) = spec.trim().split_once('-')?;
    let a = first.trim().parse::<u32>().ok()?;
    let b = second.trim().parse::<u32>().ok()?;
    (a != b).then_some(edge_key(a, b))
}

fn shares_endpoint(a: [u32; 2], b: [u32; 2]) -> bool {
    a[0] == b[0] || a[0] == b[1] || a[1] == b[0] || a[1] == b[1]
}

fn at_boundary_vertex(edge: [u32; 2], current: [u32; 2], boundary: &[[u32; 2]]) -> bool {
    let shared = if edge[0] == current[0] || edge[0] == current[1] {
        edge[0]
    } else {
        edge[1]
    };
    boundary
        .iter()
        .filter(|other| other.contains(&shared))
        .count()
        <= 2
}

/// Write boundary and non-manifold topology as point and edge groups, plus
/// counts that the Spreadsheet can read. A seed edge adds its one-face ring,
/// its boundary loop when it has one, and the seed vertex's neighbours.
pub fn topology(geo: &Geometry, prefix: &str, seed_edge: &str) -> Geometry {
    let mesh = HalfEdgeMesh::build(geo);
    let mut out = geo.clone();
    let prefix = if prefix.trim().is_empty() {
        "topo"
    } else {
        prefix.trim()
    };
    let boundary = mesh.boundary_edges();
    let nonmanifold = mesh.nonmanifold_edges();
    let mut boundary_points: Vec<u32> = boundary.iter().flat_map(|edge| *edge).collect();
    boundary_points.sort_unstable();
    boundary_points.dedup();
    let mut nonmanifold_points: Vec<u32> = nonmanifold.iter().flat_map(|edge| *edge).collect();
    nonmanifold_points.sort_unstable();
    nonmanifold_points.dedup();

    out.groups
        .points
        .insert(format!("{prefix}_boundary"), boundary_points);
    out.groups
        .points
        .insert(format!("{prefix}_nonmanifold"), nonmanifold_points);
    out.edge_groups
        .edges
        .insert(format!("{prefix}_boundary"), boundary.clone());
    out.edge_groups
        .edges
        .insert(format!("{prefix}_nonmanifold"), nonmanifold.clone());
    if let Some(seed) = parse_seed(seed_edge) {
        let mut ring = mesh.edge_ring(seed);
        ring.sort_unstable();
        out.edge_groups.edges.insert(format!("{prefix}_ring"), ring);
        let mut loop_edges = mesh.boundary_loop(seed);
        loop_edges.sort_unstable();
        out.edge_groups
            .edges
            .insert(format!("{prefix}_loop"), loop_edges);
        out.groups.points.insert(
            format!("{prefix}_neighbors"),
            mesh.vertex_neighbors(seed[0]),
        );
    }

    let vertices: HashSet<u32> = mesh.half_edges.iter().map(|half| half.origin).collect();
    let euler = vertices.len() as f32 - mesh.edges().len() as f32 + mesh.face_count as f32;
    out.detail_attributes
        .floats
        .insert("edge_count".to_string(), vec![mesh.edges().len() as f32]);
    out.detail_attributes
        .floats
        .insert("face_count".to_string(), vec![mesh.face_count as f32]);
    out.detail_attributes
        .floats
        .insert("boundary_edges".to_string(), vec![boundary.len() as f32]);
    out.detail_attributes.floats.insert(
        "nonmanifold_edges".to_string(),
        vec![nonmanifold.len() as f32],
    );
    out.detail_attributes
        .floats
        .insert("euler".to_string(), vec![euler]);
    out
}

// ---- repair -------------------------------------------------------------------

/// Weld close points, remove degenerate and duplicate triangles, and make
/// shared edges wind the same way. The input is not changed.
pub fn repair(geo: &Geometry, tolerance: f32, weld: bool, fix_winding: bool) -> Geometry {
    if geo.tri_count() == 0 {
        let mut out = geo.clone();
        out.detail_attributes
            .floats
            .insert("repair_removed".to_string(), vec![0.0]);
        out.detail_attributes
            .floats
            .insert("repair_flipped".to_string(), vec![0.0]);
        return out;
    }
    let reps = if weld {
        crate::sop_extra::weld(geo, tolerance.max(0.0))
    } else {
        (0..geo.point_count() as u32).collect()
    };
    let mut triangles = Vec::with_capacity(geo.tri_count());
    let mut seen = HashSet::with_capacity(geo.tri_count());
    let mut removed = 0usize;
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= reps.len()) {
            removed += 1;
            continue;
        }
        let mapped = [
            reps[tri[0] as usize],
            reps[tri[1] as usize],
            reps[tri[2] as usize],
        ];
        if mapped[0] == mapped[1] || mapped[1] == mapped[2] || mapped[2] == mapped[0] {
            removed += 1;
            continue;
        }
        let mut key = mapped;
        key.sort_unstable();
        if !seen.insert(key) {
            removed += 1;
            continue;
        }
        triangles.push(mapped);
    }

    let mut out = crate::sop_extra::rebuild(geo, &triangles, &reps);
    let flipped = if fix_winding {
        orient_faces(&mut out)
    } else {
        0
    };
    // A face flip swaps corners 1 and 2. Vertex attributes and vertex groups
    // are indexed by corner, so they cannot be carried over unchanged.
    if flipped > 0 {
        out.vertex_attributes = Attributes::default();
        out.vertex_groups = Default::default();
    }
    out.compute_normals();
    out.detail_attributes
        .floats
        .insert("repair_removed".to_string(), vec![removed as f32]);
    out.detail_attributes
        .floats
        .insert("repair_flipped".to_string(), vec![flipped as f32]);
    out
}

fn orient_faces(geo: &mut Geometry) -> usize {
    let faces: Vec<[u32; 3]> = geo
        .indices
        .chunks_exact(3)
        .map(|tri| [tri[0], tri[1], tri[2]])
        .collect();
    if faces.is_empty() {
        return 0;
    }
    let mut edge_faces: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (face, tri) in faces.iter().enumerate() {
        for corner in 0..3 {
            let a = tri[corner];
            let b = tri[(corner + 1) % 3];
            if a != b {
                edge_faces
                    .entry((a.min(b), a.max(b)))
                    .or_default()
                    .push(face);
            }
        }
    }

    let mut flip = vec![false; faces.len()];
    let mut visited = vec![false; faces.len()];
    let mut queue = VecDeque::new();
    for seed in 0..faces.len() {
        if visited[seed] {
            continue;
        }
        visited[seed] = true;
        queue.push_back(seed);
        while let Some(face) = queue.pop_front() {
            for corner in 0..3 {
                let a = faces[face][corner];
                let b = faces[face][(corner + 1) % 3];
                let key = (a.min(b), a.max(b));
                let Some(neighbors) = edge_faces.get(&key) else {
                    continue;
                };
                if neighbors.len() != 2 {
                    continue;
                }
                let other = if neighbors[0] == face {
                    neighbors[1]
                } else {
                    neighbors[0]
                };
                if visited[other] {
                    continue;
                }
                let Some(face_dir) = face_direction(faces[face], flip[face], key) else {
                    continue;
                };
                let other_dir = face_direction(faces[other], flip[other], key).unwrap_or((b, a));
                if face_dir == other_dir {
                    flip[other] = !flip[other];
                }
                visited[other] = true;
                queue.push_back(other);
            }
        }
    }

    let flipped = flip.iter().filter(|value| **value).count();
    for (face, should_flip) in flip.into_iter().enumerate() {
        if should_flip {
            geo.indices.swap(face * 3 + 1, face * 3 + 2);
        }
    }
    flipped
}

fn face_direction(face: [u32; 3], flipped: bool, key: (u32, u32)) -> Option<(u32, u32)> {
    let face = if flipped {
        [face[0], face[2], face[1]]
    } else {
        face
    };
    for corner in 0..3 {
        let a = face[corner];
        let b = face[(corner + 1) % 3];
        if (a.min(b), a.max(b)) == key {
            return Some((a, b));
        }
    }
    None
}

// ---- Catmull-Clark subdivision -------------------------------------------------

#[derive(Clone, Debug)]
struct ControlMesh {
    positions: Vec<Vec3>,
    colors: Vec<Vec3>,
    pscale: Vec<f32>,
    attributes: Attributes,
    faces: Vec<Vec<u32>>,
}

fn control_mesh(geo: &Geometry) -> ControlMesh {
    let reps = crate::sop_extra::weld(geo, 1e-5);
    let mut remap: HashMap<u32, u32> = HashMap::new();
    let mut positions = Vec::new();
    let mut colors = Vec::new();
    let mut pscale = Vec::new();
    for (point, rep) in reps.iter().enumerate() {
        if *rep as usize >= geo.point_count() {
            continue;
        }
        if remap.contains_key(rep) {
            continue;
        }
        let index = positions.len() as u32;
        remap.insert(*rep, index);
        positions.push(geo.positions[*rep as usize]);
        colors.push(geo.colors.get(point).copied().unwrap_or(Vec3::ONE));
        pscale.push(geo.pscale.get(point).copied().unwrap_or(1.0));
    }

    let mut attributes = Attributes::default();
    for (name, column) in &geo.attributes.floats {
        let mut values = vec![0.0; positions.len()];
        for (point, rep) in reps.iter().enumerate() {
            if let Some(index) = remap.get(rep) {
                values[*index as usize] = column.get(point).copied().unwrap_or(0.0);
            }
        }
        attributes.floats.insert(name.clone(), values);
    }
    for (name, column) in &geo.attributes.vectors {
        let mut values = vec![Vec3::ZERO; positions.len()];
        for (point, rep) in reps.iter().enumerate() {
            if let Some(index) = remap.get(rep) {
                values[*index as usize] = column.get(point).copied().unwrap_or(Vec3::ZERO);
            }
        }
        attributes.vectors.insert(name.clone(), values);
    }

    let mut faces = Vec::with_capacity(geo.logical_prim_count());
    for polygon in geo.logical_polygons() {
        if polygon.len() < 3 || polygon.iter().any(|index| *index as usize >= reps.len()) {
            continue;
        }
        let mut ring = Vec::with_capacity(polygon.len());
        let mut valid = true;
        for index in polygon {
            let Some(&mapped) = remap.get(&reps[index as usize]) else {
                valid = false;
                break;
            };
            if ring.last().copied() == Some(mapped) {
                continue;
            }
            ring.push(mapped);
        }
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        if valid
            && ring.len() >= 3
            && ring
                .iter()
                .all(|point| ring.iter().filter(|other| *other == point).count() == 1)
        {
            faces.push(ring);
        }
    }

    ControlMesh {
        positions,
        colors,
        pscale,
        attributes,
        faces,
    }
}

fn subdivide_once(
    mesh: &ControlMesh,
    crease: &HashSet<[u32; 2]>,
) -> (ControlMesh, HashSet<[u32; 2]>) {
    let point_count = mesh.positions.len();
    let face_count = mesh.faces.len();
    if point_count == 0 || face_count == 0 {
        return (mesh.clone(), HashSet::new());
    }

    let mut edge_faces: BTreeMap<[u32; 2], Vec<usize>> = BTreeMap::new();
    let mut vertex_faces: Vec<Vec<usize>> = vec![Vec::new(); point_count];
    for (face, corners) in mesh.faces.iter().enumerate() {
        for corner in corners {
            if (*corner as usize) < point_count {
                vertex_faces[*corner as usize].push(face);
            }
        }
        for index in 0..corners.len() {
            let key = edge_key(corners[index], corners[(index + 1) % corners.len()]);
            edge_faces.entry(key).or_default().push(face);
        }
    }

    let face_points: Vec<Vec3> = mesh
        .faces
        .iter()
        .map(|face| {
            let count = face.len().max(1) as f32;
            face.iter()
                .map(|point| mesh.positions[*point as usize])
                .sum::<Vec3>()
                / count
        })
        .collect();

    let edge_keys: Vec<[u32; 2]> = edge_faces.keys().copied().collect();
    let mut edge_index = HashMap::with_capacity(edge_keys.len());
    for (index, key) in edge_keys.iter().enumerate() {
        edge_index.insert(*key, index);
    }
    let edge_points: Vec<Vec3> = edge_keys
        .iter()
        .map(|key| {
            let a = mesh.positions[key[0] as usize];
            let b = mesh.positions[key[1] as usize];
            let faces = &edge_faces[key];
            if faces.len() == 2 && !crease.contains(key) {
                (a + b + face_points[faces[0]] + face_points[faces[1]]) * 0.25
            } else {
                (a + b) * 0.5
            }
        })
        .collect();

    let mut vertex_edges: Vec<Vec<usize>> = vec![Vec::new(); point_count];
    for (index, key) in edge_keys.iter().enumerate() {
        vertex_edges[key[0] as usize].push(index);
        vertex_edges[key[1] as usize].push(index);
    }

    let vertex_points: Vec<Vec3> = (0..point_count)
        .map(|point| {
            let position = mesh.positions[point];
            let sharp: Vec<usize> = vertex_edges[point]
                .iter()
                .copied()
                .filter(|edge| {
                    edge_faces[&edge_keys[*edge]].len() != 2 || crease.contains(&edge_keys[*edge])
                })
                .collect();
            if !sharp.is_empty() {
                let neighbors: Vec<Vec3> = sharp
                    .iter()
                    .map(|edge| {
                        let key = edge_keys[*edge];
                        let other = if key[0] as usize == point {
                            key[1]
                        } else {
                            key[0]
                        };
                        mesh.positions[other as usize]
                    })
                    .collect();
                return match neighbors.len() {
                    0 => position,
                    1 => (position * 3.0 + neighbors[0]) * 0.25,
                    2 => (position * 6.0 + neighbors[0] + neighbors[1]) / 8.0,
                    _ => position,
                };
            }
            let faces = &vertex_faces[point];
            if faces.is_empty() {
                return position;
            }
            let count = faces.len() as f32;
            let face_average = faces.iter().map(|face| face_points[*face]).sum::<Vec3>() / count;
            let edge_average = vertex_edges[point]
                .iter()
                .map(|edge| {
                    let key = edge_keys[*edge];
                    (mesh.positions[key[0] as usize] + mesh.positions[key[1] as usize]) * 0.5
                })
                .sum::<Vec3>()
                / (vertex_edges[point].len().max(1) as f32);
            (face_average + edge_average * 2.0 + position * (count - 3.0)) / count
        })
        .collect();

    let mut positions = Vec::with_capacity(point_count + face_count + edge_keys.len());
    let mut sources: Vec<Vec<usize>> = Vec::with_capacity(positions.capacity());
    for point in 0..point_count {
        positions.push(vertex_points[point]);
        sources.push(vec![point]);
    }
    for (face, corners) in mesh.faces.iter().enumerate() {
        positions.push(face_points[face]);
        sources.push(corners.iter().map(|point| *point as usize).collect());
    }
    for (edge, key) in edge_keys.iter().enumerate() {
        positions.push(edge_points[edge]);
        sources.push(vec![key[0] as usize, key[1] as usize]);
    }

    let attributes = average_attributes(&mesh.attributes, &sources);
    let colors: Vec<Vec3> = sources
        .iter()
        .map(|source| average_vec3(&mesh.colors, source))
        .collect();
    let pscale: Vec<f32> = sources
        .iter()
        .map(|source| average_f32(&mesh.pscale, source))
        .collect();

    let face_base = point_count;
    let edge_base = point_count + face_count;
    let mut faces = Vec::with_capacity(face_count * 4);
    for (face, corners) in mesh.faces.iter().enumerate() {
        let center = (face_base + face) as u32;
        for index in 0..corners.len() {
            let point = corners[index];
            let next = corners[(index + 1) % corners.len()];
            let previous = corners[(index + corners.len() - 1) % corners.len()];
            let next_edge = edge_base + edge_index[&edge_key(point, next)];
            let previous_edge = edge_base + edge_index[&edge_key(previous, point)];
            faces.push(vec![point, next_edge as u32, center, previous_edge as u32]);
        }
    }

    let mut next_crease = HashSet::new();
    for key in crease {
        let Some(edge) = edge_index.get(key) else {
            continue;
        };
        let edge_point = (edge_base + edge) as u32;
        next_crease.insert(edge_key(key[0], edge_point));
        next_crease.insert(edge_key(edge_point, key[1]));
    }

    (
        ControlMesh {
            positions,
            colors,
            pscale,
            attributes,
            faces,
        },
        next_crease,
    )
}

fn average_attributes(attributes: &Attributes, sources: &[Vec<usize>]) -> Attributes {
    let mut out = Attributes::default();
    for (name, column) in &attributes.floats {
        let values = sources
            .iter()
            .map(|source| average_f32(column, source))
            .collect();
        out.floats.insert(name.clone(), values);
    }
    for (name, column) in &attributes.vectors {
        let values = sources
            .iter()
            .map(|source| average_vec3(column, source))
            .collect();
        out.vectors.insert(name.clone(), values);
    }
    out
}

fn average_f32(column: &[f32], sources: &[usize]) -> f32 {
    let mut sum = 0.0;
    let mut count = 0;
    for source in sources {
        if let Some(value) = column.get(*source) {
            sum += *value;
            count += 1;
        }
    }
    if count == 0 { 0.0 } else { sum / count as f32 }
}

fn average_vec3(column: &[Vec3], sources: &[usize]) -> Vec3 {
    let mut sum = Vec3::ZERO;
    let mut count = 0;
    for source in sources {
        if let Some(value) = column.get(*source) {
            sum += *value;
            count += 1;
        }
    }
    if count == 0 {
        Vec3::ZERO
    } else {
        sum / count as f32
    }
}

fn control_to_geometry(mesh: &ControlMesh, detail: &Attributes, extra_faces: usize) -> Geometry {
    let mut out = Geometry::with_capacity(mesh.positions.len(), mesh.faces.len() * 2);
    for (index, position) in mesh.positions.iter().enumerate() {
        out.add_point(
            *position,
            Vec3::Y,
            mesh.colors.get(index).copied().unwrap_or(Vec3::ONE),
            mesh.pscale.get(index).copied().unwrap_or(1.0),
        );
    }
    for face in &mesh.faces {
        if face.len() >= 3 {
            out.add_polygon(face);
        }
    }
    out.attributes = mesh.attributes.clone();
    out.detail_attributes = detail.clone();
    out.detail_attributes.floats.insert(
        "subdiv_faces".to_string(),
        vec![(mesh.faces.len() + extra_faces) as f32],
    );
    out.compute_normals();
    out
}

/// Catmull-Clark subdivision of the triangle control mesh. Each iteration
/// turns every face into one quad per corner. Boundary and crease edges stay
/// sharp; a named edge group supplies the creases.
pub fn catmull_clark(geo: &Geometry, iterations: u32, crease_group: &str) -> Geometry {
    let mut mesh = control_mesh(geo);
    let mut crease: HashSet<[u32; 2]> = HashSet::new();
    let reps = crate::sop_extra::weld(geo, 1e-5);
    if let Some(members) = geo.edge_groups.edges.get(crease_group.trim()) {
        for edge in members {
            let (Some(&a), Some(&b)) = (reps.get(edge[0] as usize), reps.get(edge[1] as usize))
            else {
                continue;
            };
            if a != b {
                crease.insert(edge_key(a, b));
            }
        }
    }
    let iterations = iterations.clamp(1, 2);
    for _ in 0..iterations {
        if mesh.faces.is_empty() || mesh.positions.len() > geometry::MAX_POINTS / 2 {
            break;
        }
        let (next, next_crease) = subdivide_once(&mesh, &crease);
        mesh = next;
        crease = next_crease;
    }
    control_to_geometry(&mesh, &geo.detail_attributes, 0)
}

// ---- UV packing ---------------------------------------------------------------

struct DisjointSet {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl DisjointSet {
    fn new(count: usize) -> Self {
        Self {
            parent: (0..count).collect(),
            rank: vec![0; count],
        }
    }

    fn find(&mut self, value: usize) -> usize {
        if self.parent[value] != value {
            self.parent[value] = self.find(self.parent[value]);
        }
        self.parent[value]
    }

    fn union(&mut self, a: usize, b: usize) {
        let (mut a, mut b) = (self.find(a), self.find(b));
        if a == b {
            return;
        }
        if self.rank[a] < self.rank[b] {
            std::mem::swap(&mut a, &mut b);
        }
        self.parent[b] = a;
        if self.rank[a] == self.rank[b] {
            self.rank[a] += 1;
        }
    }
}

fn quantized(value: f32) -> i64 {
    (value * 100_000.0).round() as i64
}

/// Pack UV islands into the unit square using a shelf, then offset them into
/// a UDIM tile. The `udim` point attribute stores 1001 plus the tile index.
pub fn uv_pack(geo: &Geometry, name: &str, margin: f32, tile_u: u32, tile_v: u32) -> Geometry {
    let name = name.trim();
    let Some(uv) = geo.attributes.vectors.get(name).cloned() else {
        return geo.clone();
    };
    if uv.len() != geo.point_count() || geo.tri_count() == 0 {
        return geo.clone();
    }
    let faces = geo.tri_count();
    let mut dsu = DisjointSet::new(faces);
    let mut edge_map: HashMap<[i64; 4], Vec<usize>> = HashMap::new();
    for (face, tri) in geo.indices.chunks_exact(3).enumerate() {
        for corner in 0..3 {
            let a = tri[corner] as usize;
            let b = tri[(corner + 1) % 3] as usize;
            let (Some(ua), Some(ub)) = (uv.get(a), uv.get(b)) else {
                continue;
            };
            let mut key = [
                quantized(ua.x),
                quantized(ua.y),
                quantized(ub.x),
                quantized(ub.y),
            ];
            if (key[0], key[1]) > (key[2], key[3]) {
                key.swap(0, 2);
                key.swap(1, 3);
            }
            edge_map.entry(key).or_default().push(face);
        }
    }
    for members in edge_map.values() {
        if let Some(first) = members.first() {
            for member in &members[1..] {
                dsu.union(*first, *member);
            }
        }
    }

    let mut islands: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for face in 0..faces {
        islands.entry(dsu.find(face)).or_default().push(face);
    }
    let mut bounds: Vec<(Vec2, Vec2, Vec<usize>)> = Vec::new();
    for members in islands.values() {
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = Vec2::splat(f32::NEG_INFINITY);
        for face in members {
            for corner in 0..3 {
                let point = geo.indices[face * 3 + corner] as usize;
                if let Some(coord) = uv.get(point) {
                    min = min.min(Vec2::new(coord.x, coord.y));
                    max = max.max(Vec2::new(coord.x, coord.y));
                }
            }
        }
        if min.is_finite() && max.is_finite() {
            bounds.push((min, max, members.clone()));
        }
    }
    bounds.sort_by(|a, b| {
        (b.1.y - b.0.y)
            .partial_cmp(&(a.1.y - a.0.y))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let margin = margin.clamp(0.0, 0.45);
    let mut placements = Vec::with_capacity(bounds.len());
    let mut cursor = Vec2::ZERO;
    let mut row_height = 0.0f32;
    let mut used_width = 0.0f32;
    for (island, (min, max, members)) in bounds.iter().enumerate() {
        let width = (max.x - min.x).max(1e-4) + margin;
        let height = (max.y - min.y).max(1e-4) + margin;
        if cursor.x + width > 1.0 && cursor.x > 0.0 {
            cursor.y += row_height;
            cursor.x = 0.0;
            row_height = 0.0;
        }
        let tile = Vec2::new(
            tile_u as f32 + (island % 10) as f32,
            tile_v as f32 + (island / 10) as f32,
        );
        placements.push((
            Vec2::new(cursor.x + margin * 0.5, cursor.y + margin * 0.5),
            *min,
            *max,
            members.clone(),
            tile,
        ));
        cursor.x += width;
        used_width = used_width.max(cursor.x);
        row_height = row_height.max(height);
    }
    let used_height = cursor.y + row_height;
    let scale = 1.0 / used_height.max(used_width).max(1.0);
    let mut island_of_face = vec![0usize; faces];
    let mut point_islands: Vec<Vec<usize>> = vec![Vec::new(); geo.point_count()];
    for (island, (_, _, _, members, _)) in placements.iter().enumerate() {
        for face in members {
            island_of_face[*face] = island;
            for corner in 0..3 {
                let point = geo.indices[face * 3 + corner] as usize;
                if point < point_islands.len() && !point_islands[point].contains(&island) {
                    point_islands[point].push(island);
                }
            }
        }
    }
    if point_islands.iter().any(|islands| islands.len() > 1) {
        return split_uv_pack(
            geo,
            name,
            &uv,
            &placements,
            &island_of_face,
            &point_islands,
            scale,
        );
    }

    let mut packed = uv.clone();
    let mut udim = vec![1001.0f32; geo.point_count()];
    for (offset, min, _max, members, tile) in placements {
        let tile_number = 1001.0 + tile.x + tile.y * 10.0;
        for face in members {
            for corner in 0..3 {
                let point = geo.indices[face * 3 + corner] as usize;
                if let Some(coord) = uv.get(point) {
                    let local = (Vec2::new(coord.x, coord.y) - min) * scale;
                    packed[point] = Vec3::new(
                        local.x + offset.x * scale + tile.x,
                        local.y + offset.y * scale + tile.y,
                        0.0,
                    );
                    udim[point] = tile_number;
                }
            }
        }
    }

    let mut out = geo.clone();
    out.attributes.vectors.insert(name.to_string(), packed);
    out.attributes.floats.insert("udim".to_string(), udim);
    out.detail_attributes
        .floats
        .insert("island_count".to_string(), vec![bounds.len() as f32]);
    out
}

fn split_uv_pack(
    geo: &Geometry,
    name: &str,
    uv: &[Vec3],
    placements: &[(Vec2, Vec2, Vec2, Vec<usize>, Vec2)],
    island_of_face: &[usize],
    point_islands: &[Vec<usize>],
    scale: f32,
) -> Geometry {
    let mut sources = Vec::new();
    let mut new_index: HashMap<(usize, usize), u32> = HashMap::new();
    for (point, islands) in point_islands.iter().enumerate() {
        if islands.is_empty() {
            let new = sources.len() as u32;
            sources.push(point);
            new_index.insert((point, usize::MAX), new);
        } else {
            for island in islands {
                let new = sources.len() as u32;
                sources.push(point);
                new_index.insert((point, *island), new);
            }
        }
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
    for (attribute, column) in &geo.attributes.floats {
        out.attributes.floats.insert(
            attribute.clone(),
            sources
                .iter()
                .map(|source| column.get(*source).copied().unwrap_or(0.0))
                .collect(),
        );
    }
    for (attribute, column) in &geo.attributes.vectors {
        out.attributes.vectors.insert(
            attribute.clone(),
            sources
                .iter()
                .map(|source| column.get(*source).copied().unwrap_or(Vec3::ZERO))
                .collect(),
        );
    }
    out.vertex_attributes = geo.vertex_attributes.clone();
    out.vertex_groups = geo.vertex_groups.clone();
    out.prim_attributes = geo.prim_attributes.clone();
    out.prim_groups = geo.prim_groups.clone();
    out.detail_attributes = geo.detail_attributes.clone();

    for (face, tri) in geo.indices.chunks_exact(3).enumerate() {
        let island = island_of_face[face];
        for point in tri {
            let index = new_index[&(*point as usize, island)];
            out.indices.push(index);
        }
    }

    for (group, members) in &geo.groups.points {
        let mut mapped = Vec::new();
        for member in members {
            for (source, new) in sources.iter().zip(0..) {
                if *source == *member as usize {
                    mapped.push(new as u32);
                }
            }
        }
        mapped.sort_unstable();
        mapped.dedup();
        out.groups.points.insert(group.clone(), mapped);
    }
    for (group, members) in &geo.edge_groups.edges {
        let mut mapped = Vec::new();
        for edge in members {
            for island in 0..placements.len() {
                let Some(&a) = new_index.get(&(edge[0] as usize, island)) else {
                    continue;
                };
                let Some(&b) = new_index.get(&(edge[1] as usize, island)) else {
                    continue;
                };
                mapped.push(if a < b { [a, b] } else { [b, a] });
            }
        }
        mapped.sort_unstable();
        mapped.dedup();
        out.edge_groups.edges.insert(group.clone(), mapped);
    }

    let mut packed = vec![Vec3::ZERO; out.point_count()];
    let mut udim = vec![1001.0f32; out.point_count()];
    for (island, (offset, min, _max, members, tile)) in placements.iter().enumerate() {
        let tile_number = 1001.0 + tile.x + tile.y * 10.0;
        for face in members {
            for corner in 0..3 {
                let point = geo.indices[face * 3 + corner] as usize;
                let Some(coord) = uv.get(point) else {
                    continue;
                };
                let new = new_index[&(point, island)] as usize;
                let local = (Vec2::new(coord.x, coord.y) - *min) * scale;
                packed[new] = Vec3::new(
                    local.x + offset.x * scale + tile.x,
                    local.y + offset.y * scale + tile.y,
                    0.0,
                );
                udim[new] = tile_number;
            }
        }
    }
    for (point, islands) in point_islands.iter().enumerate() {
        if islands.is_empty()
            && let Some(coord) = uv.get(point)
            && let Some(index) = new_index.get(&(point, usize::MAX))
        {
            packed[*index as usize] = *coord;
        }
    }
    out.attributes.vectors.insert(name.to_string(), packed);
    out.attributes.floats.insert("udim".to_string(), udim);
    out.detail_attributes
        .floats
        .insert("island_count".to_string(), vec![placements.len() as f32]);
    out.detail_attributes.floats.insert(
        "uv_split_points".to_string(),
        vec![(out.point_count().saturating_sub(geo.point_count())) as f32],
    );
    out
}

// ---- heightfields and erosion --------------------------------------------------

/// A noise heightfield on the XZ plane, with `height` and `uv` attributes.
pub fn heightfield(
    size: f32,
    resolution: u32,
    height: f32,
    frequency: f32,
    octaves: u32,
    seed: u32,
    ridged: bool,
) -> Geometry {
    let size = size.max(0.01);
    let resolution = resolution.clamp(1, 256);
    let mut out = geometry::grid_mesh(Vec2::splat(size), resolution);
    let perlin = noise::Perlin::new(seed);
    let octaves = octaves.clamp(1, 8);
    for position in &mut out.positions {
        let mut sum = 0.0;
        let mut weight = 1.0;
        let mut total = 0.0;
        let mut step = 1.0;
        for _ in 0..octaves {
            let sample = perlin.get([
                position.x as f64 * frequency as f64 * step,
                position.z as f64 * frequency as f64 * step,
                0.37,
            ]) as f32;
            let sample = if ridged { 1.0 - sample.abs() } else { sample };
            sum += sample * weight;
            total += weight;
            weight *= 0.5;
            step *= 2.0;
        }
        position.y = if total > 0.0 {
            height * sum / total
        } else {
            0.0
        };
    }
    let heights: Vec<f32> = out.positions.iter().map(|point| point.y).collect();
    out.attributes.floats.insert("height".to_string(), heights);
    let uv: Vec<Vec3> = out
        .positions
        .iter()
        .map(|point| Vec3::new(point.x / size + 0.5, point.z / size + 0.5, 0.0))
        .collect();
    out.attributes.vectors.insert("uv".to_string(), uv);
    out.compute_normals();
    out.detail_attributes.floats.insert(
        "heightfield_resolution".to_string(),
        vec![(resolution + 1) as f32],
    );
    out
}

/// Thermal erosion: move material from every point to its lowest neighbour
/// when the height difference is larger than the talus angle.
pub fn erode(geo: &Geometry, iterations: u32, strength: f32, talus: f32) -> Geometry {
    let mut out = geo.clone();
    let count = out.point_count();
    if count == 0 || out.tri_count() == 0 {
        return out;
    }
    let mut neighbors: Vec<Vec<u32>> = vec![Vec::new(); count];
    for edge in out.unique_edges() {
        neighbors[edge[0] as usize].push(edge[1]);
        neighbors[edge[1] as usize].push(edge[0]);
    }
    let mut heights: Vec<f32> = out.positions.iter().map(|point| point.y).collect();
    let mut erosion = vec![0.0f32; count];
    let mut sediment = vec![0.0f32; count];
    let strength = strength.clamp(0.0, 1.0);
    for _ in 0..iterations.clamp(1, 256) {
        let before = heights.clone();
        let mut lost = vec![0.0f32; count];
        let mut gained = vec![0.0f32; count];
        for point in 0..count {
            let mut lowest = None;
            let mut lowest_height = before[point];
            for neighbor in &neighbors[point] {
                let height = before[*neighbor as usize];
                if height < lowest_height {
                    lowest_height = height;
                    lowest = Some(*neighbor as usize);
                }
            }
            let Some(lowest) = lowest else {
                continue;
            };
            let drop = before[point] - before[lowest];
            if drop > talus {
                let amount = (drop - talus) * strength * 0.5;
                lost[point] += amount;
                gained[lowest] += amount;
            }
        }
        for point in 0..count {
            heights[point] += gained[point] - lost[point];
            erosion[point] += lost[point];
            sediment[point] += gained[point];
        }
    }
    for (point, height) in heights.iter().enumerate() {
        out.positions[point].y = *height;
    }
    out.attributes
        .floats
        .insert("erosion".to_string(), erosion.clone());
    out.attributes
        .floats
        .insert("sediment".to_string(), sediment);
    out.attributes.floats.insert("height".to_string(), heights);
    out.compute_normals();
    out.detail_attributes
        .floats
        .insert("eroded_volume".to_string(), vec![erosion.iter().sum()]);
    out
}

// ---- ocean ---------------------------------------------------------------

/// Gerstner ocean surface. Four deterministic wave trains combine height,
/// horizontal chop and a foam attribute. The time parameter can be keyed.
pub fn ocean(
    size: f32,
    resolution: u32,
    amplitude: f32,
    choppiness: f32,
    speed: f32,
    time: f32,
    seed: u32,
) -> Geometry {
    let size = size.max(0.1);
    let mut out = geometry::grid_mesh(Vec2::splat(size), resolution.clamp(1, 256));
    let mut state = seed.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let mut waves = Vec::with_capacity(4);
    for index in 0..4 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let angle = state as f32 / u32::MAX as f32 * std::f32::consts::TAU;
        let wavelength = 3.0 + index as f32 * 1.7;
        let k = std::f32::consts::TAU / wavelength;
        let steepness = choppiness.clamp(0.0, 1.0) / (k * 4.0).max(0.001);
        waves.push((Vec2::new(angle.cos(), angle.sin()), k, steepness));
    }
    let uv: Vec<Vec3> = out
        .positions
        .iter()
        .map(|point| Vec3::new(point.x / size + 0.5, point.z / size + 0.5, 0.0))
        .collect();
    let mut foam = Vec::with_capacity(out.point_count());
    for position in &mut out.positions {
        let base = Vec2::new(position.x, position.z);
        let mut displaced = Vec3::ZERO;
        let mut foam_value = 0.0f32;
        for (index, (direction, k, steepness)) in waves.iter().enumerate() {
            let phase = *k * direction.dot(base) - time * speed * (index as f32 + 1.0);
            let wave = (*steepness * amplitude).min(0.8 / k.max(0.001));
            displaced.x += direction.x * wave * phase.cos() * 0.6;
            displaced.z += direction.y * wave * phase.cos() * 0.6;
            displaced.y += wave * phase.sin();
            foam_value += (wave * *k * phase.sin()).max(0.0);
        }
        position.x += displaced.x;
        position.y = displaced.y;
        position.z += displaced.z;
        foam.push((foam_value * 0.35).clamp(0.0, 1.0));
    }
    let heights: Vec<f32> = out.positions.iter().map(|point| point.y).collect();
    out.attributes.floats.insert("height".to_string(), heights);
    out.attributes.floats.insert("foam".to_string(), foam);
    out.attributes.vectors.insert("uv".to_string(), uv);
    out.compute_normals();
    out.detail_attributes
        .floats
        .insert("ocean_waves".to_string(), vec![waves.len() as f32]);
    out
}

// ---- hair guides ----------------------------------------------------------

fn random_unit(state: &mut u32) -> f32 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *state as f32 / u32::MAX as f32
}

fn sample_surface(geo: &Geometry, count: usize, seed: u32) -> Vec<(Vec3, Vec3)> {
    let mut triangles = Vec::with_capacity(geo.tri_count());
    let mut total = 0.0f32;
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= geo.point_count()) {
            continue;
        }
        let a = geo.positions[tri[0] as usize];
        let b = geo.positions[tri[1] as usize];
        let c = geo.positions[tri[2] as usize];
        let area = (b - a).cross(c - a).length() * 0.5;
        if area <= 1e-8 {
            continue;
        }
        total += area;
        triangles.push((tri[0], tri[1], tri[2], total));
    }
    if triangles.is_empty() || total <= 0.0 {
        return Vec::new();
    }
    let mut state = seed.wrapping_mul(2_654_435_761).max(1);
    let mut roots = Vec::with_capacity(count);
    for _ in 0..count {
        let target = random_unit(&mut state) * total;
        let index = triangles
            .partition_point(|triangle| triangle.3 < target)
            .min(triangles.len() - 1);
        let (a, b, c, _) = triangles[index];
        let mut u = random_unit(&mut state);
        let mut v = random_unit(&mut state);
        if u + v > 1.0 {
            u = 1.0 - u;
            v = 1.0 - v;
        }
        let pa = geo.positions[a as usize];
        let pb = geo.positions[b as usize];
        let pc = geo.positions[c as usize];
        let position = pa + (pb - pa) * u + (pc - pa) * v;
        let normal = (pb - pa).cross(pc - pa).normalize_or(Vec3::Y);
        roots.push((position, normal));
    }
    roots
}

/// Grow ribbon-style hair guides from the input surface. Each guide is a
/// two-sided strip, so the viewport can shade it without a curve primitive.
pub fn hair(
    geo: &Geometry,
    guides: u32,
    segments: u32,
    length: f32,
    clump: f32,
    frizz: f32,
    thickness: f32,
    seed: u32,
) -> Geometry {
    let guides = guides.clamp(1, 2_000) as usize;
    let segments = segments.clamp(2, 64) as usize;
    let roots = sample_surface(geo, guides, seed);
    if roots.is_empty() {
        return Geometry::new();
    }
    let mut out = Geometry::with_capacity(guides * (segments + 1) * 2, guides * segments * 2);
    let mut ids = Vec::with_capacity(guides * (segments + 1) * 2);
    let mut along = Vec::with_capacity(guides * (segments + 1) * 2);
    let mut state = seed.wrapping_add(17);
    for (guide, (root, normal)) in roots.iter().enumerate() {
        let side_base = Vec3::new(normal.z, 0.0, -normal.x).normalize_or(Vec3::X);
        let clump_center = *root + side_base * (random_unit(&mut state) - 0.5) * length * 0.8;
        let mut points = Vec::with_capacity(segments + 1);
        for step in 0..=segments {
            let t = step as f32 / segments as f32;
            let sway = Vec3::new(
                (t * 7.0 + guide as f32).sin(),
                0.0,
                (t * 5.0 + guide as f32 * 0.7).cos(),
            ) * frizz
                * t
                * length;
            let clump_pull = (clump_center - *root) * clump * t * 0.25;
            points.push(*root + *normal * (length * t) + clump_pull + sway);
        }
        for step in 0..=segments {
            let t = step as f32 / segments as f32;
            let tangent = if step == 0 {
                points[1] - points[0]
            } else if step == segments {
                points[segments] - points[segments - 1]
            } else {
                points[step + 1] - points[step - 1]
            }
            .normalize_or(Vec3::Y);
            let side = tangent.cross(*normal).normalize_or(side_base) * thickness.max(0.0001);
            let a = out.add_point(points[step] - side, *normal, Vec3::ONE, 1.0);
            out.add_point(points[step] + side, *normal, Vec3::ONE, 1.0);
            ids.extend_from_slice(&[guide as f32, guide as f32]);
            along.extend_from_slice(&[t, t]);
            if step < segments {
                let next = a + 2;
                out.add_tri(a, a + 1, next);
                out.add_tri(a + 1, next + 1, next);
            }
        }
    }
    out.attributes.floats.insert("hair_id".to_string(), ids);
    out.attributes.floats.insert("hair_u".to_string(), along);
    let uv: Vec<Vec3> = out
        .attributes
        .floats
        .get("hair_u")
        .map(|values| {
            values
                .iter()
                .map(|value| Vec3::new(*value, 0.0, 0.0))
                .collect()
        })
        .unwrap_or_default();
    out.attributes.vectors.insert("uv".to_string(), uv);
    out.compute_normals();
    out.detail_attributes
        .floats
        .insert("hair_guides".to_string(), vec![guides as f32]);
    out
}

// ---- wire solver ----------------------------------------------------------

fn resample_polyline(points: &[Vec3], segments: usize) -> Vec<Vec3> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let mut lengths = Vec::with_capacity(points.len());
    let mut total = 0.0f32;
    lengths.push(0.0);
    for pair in points.windows(2) {
        total += pair[0].distance(pair[1]);
        lengths.push(total);
    }
    if total <= 1e-6 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(segments + 1);
    for step in 0..=segments {
        let target = total * step as f32 / segments as f32;
        let span = lengths
            .partition_point(|length| *length < target)
            .clamp(1, points.len() - 1);
        let t = ((target - lengths[span - 1]) / (lengths[span] - lengths[span - 1]).max(1e-6))
            .clamp(0.0, 1.0);
        out.push(points[span - 1].lerp(points[span], t));
    }
    out
}

/// The state of one verlet cable. The Wire SOP steps it from time zero on
/// every cook; a DOP wire object keeps the same state between frames, so the
/// solver is written once and stepped by whoever owns it.
#[derive(Clone, Debug)]
pub struct WireCable {
    /// Anchor positions, used by the pins and by the plasticity rest lengths.
    pub base: Vec<Vec3>,
    pub points: Vec<Vec3>,
    pub previous: Vec<Vec3>,
    pub rest: Vec<f32>,
    pub pin_start: bool,
    pub pin_end: bool,
}

impl WireCable {
    /// Resample the input polyline to `segments` spans and start at rest.
    pub fn resampled(positions: &[Vec3], segments: usize, pin_start: bool, pin_end: bool) -> Self {
        let base = resample_polyline(positions, segments);
        let rest = base
            .windows(2)
            .map(|pair| pair[0].distance(pair[1]))
            .collect();
        Self {
            points: base.clone(),
            previous: base.clone(),
            base,
            rest,
            pin_start,
            pin_end,
        }
    }

    /// Rebuild a cable from stored arrays, as a DOP state does on resume.
    pub fn restore(
        base: Vec<Vec3>,
        points: Vec<Vec3>,
        previous: Vec<Vec3>,
        rest: Vec<f32>,
        pin_start: bool,
        pin_end: bool,
    ) -> Self {
        let mut out = Self {
            points,
            previous,
            rest,
            base,
            pin_start,
            pin_end,
        };
        let count = out.points.len();
        out.previous.resize(count, Vec3::ZERO);
        out.base.resize(count, Vec3::ZERO);
        if out.rest.len() + 1 < count {
            out.rest.resize(count.saturating_sub(1), 0.0);
        }
        out
    }

    /// One frame of `dt` seconds: gravity, distance constraints, pins,
    /// plasticity and collision with the floor, a sphere and collider points.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        dt: f32,
        gravity: f32,
        stiffness: f32,
        iterations: u32,
        plasticity: f32,
        collider_radius: f32,
        collider_center: Vec3,
        colliders: &[(Vec3, f32)],
    ) {
        if self.points.len() < 2 {
            return;
        }
        let stiffness = stiffness.clamp(0.0, 1.0);
        let plasticity = plasticity.clamp(0.0, 1.0);
        let collider_radius = collider_radius.max(0.0);
        for index in 1..self.points.len().saturating_sub(1) {
            let velocity = (self.points[index] - self.previous[index]) * 0.995;
            self.previous[index] = self.points[index];
            self.points[index] += velocity + Vec3::Y * gravity * dt * dt;
        }
        for _ in 0..iterations.clamp(1, 32) {
            for index in 0..self.points.len() - 1 {
                if index >= self.rest.len() {
                    break;
                }
                let delta = self.points[index + 1] - self.points[index];
                let distance = delta.length().max(1e-6);
                let correction =
                    delta * ((distance - self.rest[index]) / distance) * 0.5 * stiffness;
                if !(index == 0 && self.pin_start) {
                    self.points[index] += correction;
                }
                if !(index + 1 == self.points.len() - 1 && self.pin_end) {
                    self.points[index + 1] -= correction;
                }
                // Plasticity: a stretch past ten percent slowly becomes the
                // new rest length, so the wire keeps part of the deformation.
                if plasticity > 0.0 {
                    let distance = self.points[index].distance(self.points[index + 1]);
                    let stretch = (distance - self.rest[index]) / self.rest[index].max(1e-6);
                    if stretch.abs() > 0.1 {
                        self.rest[index] += (distance - self.rest[index]) * plasticity * 0.05;
                        self.rest[index] = self.rest[index].max(1e-4);
                    }
                }
            }
        }
        if self.pin_start && !self.base.is_empty() {
            self.points[0] = self.base[0];
        }
        if self.pin_end && !self.base.is_empty() {
            let last = self.points.len() - 1;
            self.points[last] = self.base[last.min(self.base.len() - 1)];
        }
        for point in &mut self.points {
            point.y = point.y.max(0.0);
            if collider_radius > 0.0 {
                let offset = *point - collider_center;
                let distance = offset.length();
                if distance < collider_radius && distance > 1e-6 {
                    *point = collider_center + offset / distance * collider_radius;
                } else if distance <= 1e-6 {
                    *point = collider_center + Vec3::Y * collider_radius;
                }
            }
            for (center, radius) in colliders {
                let offset = *point - *center;
                let distance = offset.length();
                if distance < *radius && distance > 1e-6 {
                    *point = *center + offset / distance * *radius;
                } else if distance <= 1e-6 {
                    *point = *center + Vec3::Y * *radius;
                }
            }
        }
    }

    /// Stretch per segment, with a trailing pad so it has one value per point.
    pub fn tension(&self) -> Vec<f32> {
        (0..self.points.len().saturating_sub(1))
            .map(|index| {
                self.points[index].distance(self.points[index + 1])
                    / self.rest.get(index).copied().unwrap_or(1.0).max(1e-6)
                    - 1.0
            })
            .chain(std::iter::once(0.0))
            .collect()
    }
}

/// A verlet cable. The first and last points are pinned by default; the rest
/// fall under gravity and keep their rest length with distance constraints.
#[allow(clippy::too_many_arguments)]
pub fn wire(
    geo: &Geometry,
    time: f32,
    segments: u32,
    gravity: f32,
    stiffness: f32,
    iterations: u32,
    pin_start: bool,
    pin_end: bool,
    elasticity: f32,
    plasticity: f32,
    collider_radius: f32,
    collider_center: Vec3,
    colliders: &[(Vec3, f32)],
) -> Geometry {
    if geo.point_count() < 2 {
        return geo.clone();
    }
    let count = segments.clamp(2, 256) as usize;
    let mut cable = WireCable::resampled(&geo.positions, count, pin_start, pin_end);
    let steps = (time.max(0.0) * 60.0).round().clamp(0.0, 360.0) as usize;
    let stiffness = stiffness.clamp(0.0, 1.0) * elasticity.clamp(0.0, 1.0);
    for _ in 0..steps {
        cable.step(
            1.0 / 60.0,
            gravity,
            stiffness,
            iterations,
            plasticity,
            collider_radius,
            collider_center,
            colliders,
        );
    }
    let points = cable.points.clone();
    let mut out = Geometry::with_capacity(points.len(), 0);
    for position in &points {
        out.add_point(*position, Vec3::Y, Vec3::ONE, 1.0);
    }
    let uv: Vec<Vec3> = (0..points.len())
        .map(|index| Vec3::new(index as f32 / (points.len().max(2) - 1) as f32, 0.0, 0.0))
        .collect();
    out.attributes.vectors.insert("uv".to_string(), uv);
    out.attributes
        .floats
        .insert("wire_tension".to_string(), cable.tension());
    let mut rest_points = cable.rest;
    rest_points.push(0.0);
    out.attributes
        .floats
        .insert("wire_rest".to_string(), rest_points);
    out
}

// ---- Bezier surface -------------------------------------------------------

fn bernstein(t: f32, index: usize) -> f32 {
    let one = 1.0 - t;
    match index {
        0 => one * one * one,
        1 => 3.0 * t * one * one,
        2 => 3.0 * t * t * one,
        _ => t * t * t,
    }
}

/// One bicubic Bezier patch on the XZ plane. The sixteen control points form
/// a smooth height field; `curvature` and `twist` set the two main bends.
pub fn bezier_surface(size: f32, rows: u32, columns: u32, curvature: f32, twist: f32) -> Geometry {
    let rows = rows.clamp(1, 128) as usize;
    let columns = columns.clamp(1, 128) as usize;
    let mut control = [[Vec3::ZERO; 4]; 4];
    for row in 0..4 {
        for column in 0..4 {
            let u = row as f32 / 3.0;
            let v = column as f32 / 3.0;
            control[row][column] = Vec3::new(
                (u - 0.5) * size,
                curvature * (std::f32::consts::PI * u).sin() * (std::f32::consts::PI * v).sin()
                    + twist * (u - 0.5) * (v - 0.5),
                (v - 0.5) * size,
            );
        }
    }
    let mut out = Geometry::with_capacity((rows + 1) * (columns + 1), rows * columns * 2);
    let mut uv = Vec::with_capacity((rows + 1) * (columns + 1));
    for row in 0..=rows {
        for column in 0..=columns {
            let u = row as f32 / rows as f32;
            let v = column as f32 / columns as f32;
            let mut position = Vec3::ZERO;
            for (i, controls) in control.iter().enumerate() {
                for (j, point) in controls.iter().enumerate() {
                    position += *point * bernstein(u, i) * bernstein(v, j);
                }
            }
            out.add_point(position, Vec3::Y, Vec3::ONE, 1.0);
            uv.push(Vec3::new(v, u, 0.0));
        }
    }
    let stride = (columns + 1) as u32;
    for row in 0..rows as u32 {
        for column in 0..columns as u32 {
            let a = row * stride + column;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            out.add_tri(a, c, d);
            out.add_tri(a, d, b);
        }
    }
    out.attributes.vectors.insert("uv".to_string(), uv);
    out.compute_normals();
    out
}

// ---- attribute conversion -------------------------------------------------

#[derive(Clone)]
enum Column {
    Float(Vec<f32>),
    Vector(Vec<Vec3>),
}

impl Column {
    fn len(&self) -> usize {
        match self {
            Column::Float(values) => values.len(),
            Column::Vector(values) => values.len(),
        }
    }
}

fn read_column(geo: &Geometry, name: &str, class: usize) -> Option<Column> {
    let attributes = match class {
        1 => &geo.vertex_attributes,
        2 => &geo.prim_attributes,
        3 => &geo.detail_attributes,
        _ => &geo.attributes,
    };
    if let Some(values) = attributes.floats.get(name) {
        Some(Column::Float(values.clone()))
    } else {
        attributes.vectors.get(name).cloned().map(Column::Vector)
    }
}

fn write_column(geo: &mut Geometry, name: &str, class: usize, column: Column) {
    let attributes = match class {
        1 => &mut geo.vertex_attributes,
        2 => &mut geo.prim_attributes,
        3 => &mut geo.detail_attributes,
        _ => &mut geo.attributes,
    };
    match column {
        Column::Float(values) => {
            attributes.vectors.remove(name);
            attributes.floats.insert(name.to_string(), values);
        }
        Column::Vector(values) => {
            attributes.floats.remove(name);
            attributes.vectors.insert(name.to_string(), values);
        }
    }
}

fn average_column(column: &Column, indices: &[usize]) -> (f32, Vec3) {
    let mut scalar = 0.0;
    let mut vector = Vec3::ZERO;
    let mut count = 0;
    for index in indices {
        match column {
            Column::Float(values) => {
                if let Some(value) = values.get(*index) {
                    scalar += *value;
                    count += 1;
                }
            }
            Column::Vector(values) => {
                if let Some(value) = values.get(*index) {
                    vector += *value;
                    count += 1;
                }
            }
        }
    }
    let divisor = count.max(1) as f32;
    (scalar / divisor, vector / divisor)
}

/// Convert an attribute between point, vertex, primitive and detail classes.
/// A point-to-primitive conversion averages the three corners of each face;
/// a primitive-to-point conversion averages the faces around each point.
pub fn attribute_convert(
    geo: &Geometry,
    name: &str,
    from_class: usize,
    to_class: usize,
    to_name: &str,
    keep: bool,
) -> Geometry {
    let name = name.trim();
    let to_name = if to_name.trim().is_empty() {
        name
    } else {
        to_name.trim()
    };
    let mut out = geo.clone();
    if name.is_empty() || out.is_empty() {
        return out;
    }
    let Some(column) = read_column(geo, name, from_class) else {
        return out;
    };
    if from_class == to_class {
        write_column(&mut out, to_name, to_class, column);
        if !keep && to_name != name {
            out.attributes.remove(name);
            out.vertex_attributes.remove(name);
            out.prim_attributes.remove(name);
            out.detail_attributes.remove(name);
        }
        return out;
    }
    let points = geo.point_count();
    let corners = geo.indices.len();
    let prims = geo.tri_count();
    let source_len = column.len();
    if to_class == 0 {
        let mut values = Vec::with_capacity(points);
        for point in 0..points {
            let indices: Vec<usize> = match from_class {
                1 => (0..corners)
                    .filter(|corner| geo.indices[*corner] as usize == point)
                    .collect(),
                2 => (0..prims)
                    .filter(|face| {
                        geo.indices[face * 3..face * 3 + 3]
                            .iter()
                            .any(|index| *index as usize == point)
                    })
                    .collect(),
                3 => vec![0],
                _ => vec![point],
            };
            values.push(average_column(&column, &indices));
        }
        let target = match &column {
            Column::Float(_) => Column::Float(values.iter().map(|value| value.0).collect()),
            Column::Vector(_) => Column::Vector(values.iter().map(|value| value.1).collect()),
        };
        write_column(&mut out, to_name, 0, target);
    } else if to_class == 1 {
        let mut values = Vec::with_capacity(corners);
        for corner in 0..corners {
            let indices: Vec<usize> = match from_class {
                0 => vec![geo.indices[corner] as usize],
                1 => vec![corner],
                2 => vec![corner / 3],
                _ => vec![0],
            };
            values.push(average_column(&column, &indices));
        }
        let target = match &column {
            Column::Float(_) => Column::Float(values.iter().map(|value| value.0).collect()),
            Column::Vector(_) => Column::Vector(values.iter().map(|value| value.1).collect()),
        };
        write_column(&mut out, to_name, 1, target);
    } else if to_class == 2 {
        let mut values = Vec::with_capacity(prims);
        for face in 0..prims {
            let indices: Vec<usize> = match from_class {
                0 => (0..3)
                    .map(|corner| geo.indices[face * 3 + corner] as usize)
                    .collect(),
                1 => (0..3).map(|corner| face * 3 + corner).collect(),
                2 => vec![face],
                _ => vec![0],
            };
            values.push(average_column(&column, &indices));
        }
        let target = match &column {
            Column::Float(_) => Column::Float(values.iter().map(|value| value.0).collect()),
            Column::Vector(_) => Column::Vector(values.iter().map(|value| value.1).collect()),
        };
        write_column(&mut out, to_name, 2, target);
    } else {
        let indices: Vec<usize> = (0..source_len).collect();
        let (scalar, vector) = average_column(&column, &indices);
        let target = match column {
            Column::Float(_) => Column::Float(vec![scalar]),
            Column::Vector(_) => Column::Vector(vec![vector]),
        };
        write_column(&mut out, to_name, 3, target);
    }
    if !keep {
        match from_class {
            1 => out.vertex_attributes.remove(name),
            2 => out.prim_attributes.remove(name),
            3 => out.detail_attributes.remove(name),
            _ => out.attributes.remove(name),
        }
    }
    out
}

// ---- volume isosurface ----------------------------------------------------

fn volume_density(point: Vec3, samples: &[Vec3], radius: f32) -> f32 {
    let two = 2.0 * radius * radius;
    samples
        .iter()
        .map(|sample| (-(point.distance_squared(*sample)) / two).exp())
        .sum()
}

/// Isosurface of a point-density volume. A marching-tetrahedra walk turns the
/// grid field into triangles; `radius` controls the blob size.
pub fn volume(geo: &Geometry, resolution: u32, radius: f32, threshold: f32) -> Geometry {
    if geo.point_count() == 0 {
        return geo.clone();
    }
    let resolution = resolution.clamp(4, 48) as usize;
    let bounds = geo.bounds();
    let base_size = bounds.size().max(Vec3::splat(0.01));
    let radius = radius.max(base_size.max_element() * 0.01);
    let padding = radius.max(base_size.max_element() * 0.5) * 1.5;
    let size = base_size + Vec3::splat(padding * 2.0);
    let step = size / resolution as f32;
    let origin = bounds.min - Vec3::splat(padding) - step * 0.5;
    let stride = resolution + 1;
    let samples: Vec<Vec3> = geo
        .positions
        .iter()
        .step_by((geo.point_count() / 256).max(1))
        .copied()
        .collect();
    let sample_count = samples.len().max(1);
    let density = |x: usize, y: usize, z: usize| -> f32 {
        volume_density(
            origin + Vec3::new(x as f32, y as f32, z as f32) * step,
            &samples,
            radius,
        ) / sample_count as f32
    };
    let mut field = vec![0.0f32; stride * stride * stride];
    for z in 0..stride {
        for y in 0..stride {
            for x in 0..stride {
                field[(z * stride + y) * stride + x] = density(x, y, z);
            }
        }
    }
    let tets: [[usize; 4]; 6] = [
        [0, 1, 3, 7],
        [0, 1, 5, 7],
        [0, 2, 3, 7],
        [0, 2, 6, 7],
        [0, 4, 5, 7],
        [0, 4, 6, 7],
    ];
    let mut out = Geometry::new();
    for z in 0..resolution {
        for y in 0..resolution {
            for x in 0..resolution {
                let base = [x, y, z];
                let mut vertices = [Vec3::ZERO; 8];
                let mut values = [0.0f32; 8];
                for index in 0..8 {
                    let offset = [index & 1, (index >> 1) & 1, (index >> 2) & 1];
                    let cell = [
                        base[0] + offset[0],
                        base[1] + offset[1],
                        base[2] + offset[2],
                    ];
                    vertices[index] =
                        origin + Vec3::new(cell[0] as f32, cell[1] as f32, cell[2] as f32) * step;
                    values[index] = field[(cell[2] * stride + cell[1]) * stride + cell[0]];
                }
                for tet in tets {
                    let mut crossings = Vec::with_capacity(4);
                    for (a, b) in [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)] {
                        let inside_a = values[tet[a]] >= threshold;
                        let inside_b = values[tet[b]] >= threshold;
                        if inside_a == inside_b {
                            continue;
                        }
                        let denominator = values[tet[b]] - values[tet[a]];
                        let t = if denominator.abs() < 1e-8 {
                            0.5
                        } else {
                            ((threshold - values[tet[a]]) / denominator).clamp(0.0, 1.0)
                        };
                        crossings.push(vertices[tet[a]].lerp(vertices[tet[b]], t));
                    }
                    if crossings.len() == 3 {
                        add_volume_triangle(
                            &mut out,
                            crossings[0],
                            crossings[1],
                            crossings[2],
                            &samples,
                            radius,
                            threshold,
                        );
                    } else if crossings.len() == 4 {
                        // The edge walk visits the quad in the order 0, 1, 3, 2.
                        // Split along 0-3 so the two triangles share an interior
                        // diagonal and meet the neighbouring tets along the quad
                        // boundary.
                        add_volume_triangle(
                            &mut out,
                            crossings[0],
                            crossings[1],
                            crossings[3],
                            &samples,
                            radius,
                            threshold,
                        );
                        add_volume_triangle(
                            &mut out,
                            crossings[0],
                            crossings[3],
                            crossings[2],
                            &samples,
                            radius,
                            threshold,
                        );
                    }
                }
            }
        }
    }
    out.compute_normals();
    out.detail_attributes
        .floats
        .insert("volume_resolution".to_string(), vec![resolution as f32]);
    out
}

fn add_volume_triangle(
    out: &mut Geometry,
    a: Vec3,
    b: Vec3,
    c: Vec3,
    samples: &[Vec3],
    radius: f32,
    threshold: f32,
) {
    let normal = (b - a).cross(c - a);
    if normal.length_squared() < 1e-12 {
        return;
    }
    let center = (a + b + c) / 3.0;
    let probe = center + normal.normalize() * radius.max(0.01) * 0.25;
    let inside = volume_density(probe, samples, radius) / samples.len().max(1) as f32;
    let (a, b, c) = if inside > threshold {
        (a, c, b)
    } else {
        (a, b, c)
    };
    let ia = out.add_point(a, Vec3::Y, Vec3::ONE, 1.0);
    let ib = out.add_point(b, Vec3::Y, Vec3::ONE, 1.0);
    let ic = out.add_point(c, Vec3::Y, Vec3::ONE, 1.0);
    out.add_tri(ia, ib, ic);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_edge_builds_twins_and_boundaries() {
        let grid = geometry::grid_mesh(Vec2::splat(2.0), 2);
        let mesh = HalfEdgeMesh::build(&grid);
        assert_eq!(mesh.face_count, 8);
        assert_eq!(mesh.edges().len(), 16);
        assert_eq!(mesh.boundary_edges().len(), 8);
        assert!(mesh.nonmanifold_edges().is_empty());
        assert!(!mesh.vertex_neighbors(4).is_empty());
        assert!(mesh.half_edges.iter().any(|half| half.twin.is_some()));
        let ring = mesh.edge_ring(mesh.edges()[0]);
        assert!(!ring.is_empty());

        let mut faceted = geometry::box_mesh(Vec3::ONE, 1);
        geometry::faceted(&mut faceted);
        let welded = HalfEdgeMesh::build(&faceted);
        assert!(
            welded.boundary_edges().is_empty(),
            "flat shading made false boundaries"
        );
        assert!(welded.nonmanifold_edges().is_empty());
    }

    #[test]
    fn half_edge_finds_a_nonmanifold_edge() {
        let mut geo = Geometry::new();
        for point in 0..5 {
            geo.add_point(Vec3::new(point as f32, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        }
        geo.add_tri(0, 1, 2);
        geo.add_tri(0, 1, 3);
        geo.add_tri(0, 1, 4);
        let mesh = HalfEdgeMesh::build(&geo);
        assert_eq!(mesh.nonmanifold_edges(), vec![[0, 1]]);
    }

    #[test]
    fn topology_writes_groups_and_counts() {
        let grid = geometry::grid_mesh(Vec2::splat(2.0), 2);
        let out = topology(&grid, "topo", "0-1");
        assert_eq!(out.edge_groups.edges["topo_boundary"].len(), 8);
        assert!(!out.edge_groups.edges["topo_ring"].is_empty());
        assert!(!out.groups.points["topo_neighbors"].is_empty());
        assert!(out.edge_groups.edges["topo_nonmanifold"].is_empty());
        assert_eq!(out.detail_attributes.floats["edge_count"], vec![16.0]);
        assert_eq!(out.detail_attributes.floats["euler"], vec![1.0]);
        assert!(!out.groups.points["topo_boundary"].is_empty());
    }

    #[test]
    fn repair_passes_point_only_geometry_through() {
        let mut points = Geometry::new();
        points.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        points.add_point(Vec3::X, Vec3::Y, Vec3::ONE, 1.0);
        points.add_point(Vec3::Z, Vec3::Y, Vec3::ONE, 1.0);
        let out = repair(&points, 0.001, true, true);
        assert_eq!(out.point_count(), 3);
        assert_eq!(out.positions, points.positions);
    }

    #[test]
    fn repair_removes_duplicates_and_fixes_winding() {
        let mut geo = Geometry::new();
        geo.add_point(Vec3::new(0.0, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        geo.add_point(Vec3::new(1.0, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        geo.add_point(Vec3::new(1.0, 0.0, 1.0), Vec3::Y, Vec3::ONE, 1.0);
        geo.add_point(Vec3::new(0.0, 0.0, 1.0), Vec3::Y, Vec3::ONE, 1.0);
        geo.add_tri(0, 1, 2);
        geo.add_tri(0, 3, 2);
        geo.add_tri(0, 1, 2);
        geo.add_tri(0, 0, 2);
        let out = repair(&geo, 0.0001, false, true);
        assert_eq!(out.tri_count(), 2);
        assert!(out.detail_attributes.floats["repair_removed"][0] >= 2.0);
        let first = (out.positions[out.indices[1] as usize]
            - out.positions[out.indices[0] as usize])
            .cross(out.positions[out.indices[2] as usize] - out.positions[out.indices[0] as usize]);
        let second = (out.positions[out.indices[4] as usize]
            - out.positions[out.indices[3] as usize])
            .cross(out.positions[out.indices[5] as usize] - out.positions[out.indices[3] as usize]);
        assert!(first.dot(second) > 0.0, "repair left opposite windings");
    }

    #[test]
    fn catmull_clark_subdivides_a_cube() {
        let cube = geometry::box_mesh(Vec3::ONE, 1);
        let out = catmull_clark(&cube, 1, "");
        assert!(out.tri_count() > cube.tri_count());
        assert!(
            out.positions
                .iter()
                .all(|point| point.x.is_finite() && point.y.is_finite() && point.z.is_finite())
        );
        assert_eq!(
            out.detail_attributes.floats["subdiv_faces"][0] as usize,
            out.tri_count() / 2
        );

        let mut creased = cube.clone();
        creased
            .edge_groups
            .edges
            .insert("crease".to_string(), vec![[0, 1]]);
        let sharp = catmull_clark(&creased, 1, "crease");
        assert_eq!(sharp.point_count(), out.point_count());
        assert!(
            sharp
                .positions
                .iter()
                .zip(&out.positions)
                .any(|(a, b)| (*a - *b).length() > 1e-5)
        );

        let mut faceted = cube.clone();
        geometry::faceted(&mut faceted);
        faceted
            .edge_groups
            .edges
            .insert("crease".to_string(), vec![[0, 1]]);
        let welded_crease = catmull_clark(&faceted, 1, "crease");
        assert!(welded_crease.tri_count() > 0);
        assert!(
            welded_crease
                .positions
                .iter()
                .all(|point| point.is_finite())
        );
    }

    #[test]
    fn uv_pack_keeps_two_islands_inside_the_unit_square() {
        let mut geo = Geometry::new();
        for (x, z) in [
            (0.0, 0.0),
            (1.0, 0.0),
            (1.0, 1.0),
            (4.0, 0.0),
            (5.0, 0.0),
            (5.0, 1.0),
        ] {
            geo.add_point(Vec3::new(x, 0.0, z), Vec3::Y, Vec3::ONE, 1.0);
        }
        geo.add_tri(0, 1, 2);
        geo.add_tri(3, 4, 5);
        let uv = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(5.0, 0.0, 0.0),
            Vec3::new(5.0, 1.0, 0.0),
        ];
        geo.attributes.vectors.insert("uv".to_string(), uv);
        let out = uv_pack(&geo, "uv", 0.02, 0, 0);
        assert_eq!(out.detail_attributes.floats["island_count"], vec![2.0]);
        for coord in &out.attributes.vectors["uv"] {
            assert!(coord.x >= 0.0 && coord.x <= 2.0);
            assert!(coord.y >= 0.0 && coord.y <= 1.0);
        }
        assert_eq!(&out.attributes.floats["udim"][0..3], &[1001.0; 3]);
        assert_eq!(&out.attributes.floats["udim"][3..6], &[1002.0; 3]);
    }

    #[test]
    fn uv_pack_splits_a_shared_seam_point() {
        let mut geo = Geometry::new();
        for (x, z) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
            geo.add_point(Vec3::new(x, 0.0, z), Vec3::Y, Vec3::ONE, 1.0);
        }
        geo.add_tri(0, 1, 2);
        geo.add_tri(0, 3, 4);
        let uv = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 1.0, 0.0),
        ];
        geo.attributes.vectors.insert("uv".to_string(), uv);
        let out = uv_pack(&geo, "uv", 0.02, 0, 0);
        assert_eq!(out.detail_attributes.floats["island_count"], vec![2.0]);
        assert_eq!(out.point_count(), 6);
        assert_eq!(out.detail_attributes.floats["uv_split_points"], vec![1.0]);
        assert_eq!(out.indices.len(), geo.indices.len());
    }

    #[test]
    fn heightfield_and_erosion_change_the_surface() {
        let field = heightfield(10.0, 16, 2.0, 1.0, 4, 7, false);
        assert_eq!(field.point_count(), 289);
        assert_eq!(field.attributes.floats["height"].len(), 289);
        assert_eq!(field.attributes.vectors["uv"].len(), 289);
        assert!(field.positions.iter().any(|point| point.y.abs() > 0.01));
        let mut peak = field.clone();
        let center = peak
            .positions
            .iter()
            .position(|point| point.x.abs() < 0.01 && point.z.abs() < 0.01)
            .expect("center point");
        peak.positions[center].y = 3.0;
        let before = peak.positions[center].y;
        let volume_before: f32 = peak.positions.iter().map(|point| point.y).sum();
        let eroded = erode(&peak, 8, 0.8, 0.01);
        assert!(eroded.positions[center].y < before);
        let volume_after: f32 = eroded.positions.iter().map(|point| point.y).sum();
        assert!((volume_before - volume_after).abs() < 1e-2);
        assert_eq!(
            eroded.attributes.floats["erosion"].len(),
            peak.point_count()
        );
    }

    #[test]
    fn ocean_hair_wire_bezier_convert_and_volume_run() {
        let ocean = ocean(10.0, 12, 0.4, 0.7, 1.0, 1.5, 3);
        assert!(ocean.tri_count() > 0);
        assert_eq!(ocean.attributes.floats["foam"].len(), ocean.point_count());
        assert!(ocean.positions.iter().any(|point| point.y.abs() > 0.001));
        assert!(ocean.attributes.vectors["uv"][0].x.abs() < 1e-4);
        assert!(ocean.attributes.vectors["uv"][0].y.abs() < 1e-4);

        let cube = geometry::box_mesh(Vec3::ONE, 1);
        let hair = hair(&cube, 4, 4, 0.5, 0.2, 0.05, 0.01, 2);
        assert_eq!(hair.tri_count(), 32);
        assert_eq!(hair.attributes.floats["hair_id"].len(), hair.point_count());

        let mut line = Geometry::new();
        line.add_point(Vec3::new(-1.0, 2.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        line.add_point(Vec3::new(1.0, 2.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        let wire = wire(
            &line,
            1.0,
            8,
            -9.8,
            1.0,
            8,
            true,
            true,
            1.0,
            0.0,
            0.0,
            Vec3::ZERO,
            &[],
        );
        assert_eq!(wire.point_count(), 9);
        assert!(wire.positions[4].y < 2.0);
        assert_eq!(wire.attributes.floats["wire_tension"].len(), 9);
        assert_eq!(
            crate::nodes::def(crate::nodes::NodeKind::Wire).params.len(),
            12
        );

        let collided = crate::sop_labs::wire(
            &line,
            1.5,
            8,
            -9.8,
            1.0,
            8,
            false,
            false,
            1.0,
            0.0,
            0.5,
            Vec3::new(0.0, 1.0, 0.0),
            &[(Vec3::new(0.0, 0.5, 0.0), 0.35)],
        );
        for point in &collided.positions {
            assert!(
                (*point - Vec3::new(0.0, 1.0, 0.0)).length() >= 0.499,
                "wire point inside the sphere: {point:?}"
            );
        }

        let plastic = crate::sop_labs::wire(
            &line,
            2.0,
            8,
            -20.0,
            0.5,
            8,
            true,
            true,
            0.2,
            1.0,
            0.0,
            Vec3::ZERO,
            &[],
        );
        assert!(
            plastic.attributes.floats["wire_rest"]
                .iter()
                .any(|rest| *rest > 0.26),
            "plastic rest lengths never changed: {:?}",
            plastic.attributes.floats["wire_rest"]
        );

        let patch = bezier_surface(4.0, 4, 4, 0.5, 0.1);
        assert_eq!(patch.point_count(), 25);
        assert!(patch.positions.iter().any(|point| point.y.abs() > 0.001));

        let grid = geometry::grid_mesh(Vec2::splat(2.0), 2);
        let mut mask = grid.clone();
        mask.attributes
            .floats
            .insert("mask".to_string(), vec![0.5; mask.point_count()]);
        let prim = attribute_convert(&mask, "mask", 0, 2, "prim_mask", true);
        assert_eq!(
            prim.prim_attributes.floats["prim_mask"].len(),
            prim.tri_count()
        );
        let detail = attribute_convert(&prim, "prim_mask", 2, 3, "total", false);
        assert_eq!(detail.detail_attributes.floats["total"], vec![0.5]);
        assert!(!detail.prim_attributes.floats.contains_key("prim_mask"));

        let volume = volume(&cube, 8, 0.8, 0.1);
        assert!(volume.tri_count() > 0);
        assert!(volume.positions.iter().all(|point| point.is_finite()));
    }
}
