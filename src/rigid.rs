//! Impulse-based rigid body solver for fractured pieces.
//!
//! Every piece gets a mass from its volume, a small isotropic inertia, and
//! contact impulses at its vertices against a ground plane and a sphere.
//! Different pieces collide through bounding spheres. Glue bonds keep
//! neighbouring pieces in one rigid cluster until a contact impulse passes the
//! bond threshold. The solver is deterministic per seed, follows the frame
//! range, and saves and resumes per-frame state files like the cloth and fluid
//! solvers.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::geometry::Geometry;
use crate::nodes::Values;

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

#[allow(dead_code)]
pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

pub fn clear_last_error() {
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
}

fn record_error(message: &str) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
}

/// One glue bond between two neighbouring pieces.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlueBond {
    pub a: u32,
    pub b: u32,
    pub threshold: f32,
    /// Rest distance for a distance-breaking glue constraint; 0 disables it.
    #[serde(default)]
    pub rest_distance: f32,
    /// Break when the pair separates by more than this from rest; 0 disables.
    #[serde(default)]
    pub break_distance: f32,
}

/// Glue payload carried on the Geometry from a Glue node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlueInfo {
    pub break_impulse: f32,
    pub bond_radius: f32,
    pub bonds: Vec<GlueBond>,
}

/// Ground plane payload from a Collision Ground node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundPlane {
    pub height: f32,
    pub friction: f32,
    pub restitution: f32,
}

/// Solver parameters read from the RBD Solve node.
#[derive(Clone, Debug, PartialEq)]
pub struct RbdConfig {
    pub gravity: f32,
    pub ground: f32,
    pub sphere_center: Vec3,
    pub sphere_radius: f32,
    pub restitution: f32,
    pub friction: f32,
    pub damping: f32,
    pub substeps: u32,
    pub fps: f32,
    pub start_frame: i32,
    pub end_frame: i32,
    pub seed: u32,
    /// Constraint geometry passed to the solver next to the glue payload.
    pub constraints: Vec<crate::constraints::Constraint>,
}

impl RbdConfig {
    pub fn from_values(p: &Values) -> Self {
        let start_frame = p.iv(11).max(1);
        Self {
            gravity: p.f(1),
            ground: p.f(2),
            sphere_center: p.v(3),
            sphere_radius: p.f(4).max(0.0),
            restitution: p.f(5).clamp(0.0, 1.0),
            friction: p.f(6).clamp(0.0, 1.0),
            damping: p.f(8).clamp(0.0, 0.99),
            substeps: p.iv(9).clamp(1, 4) as u32,
            fps: p.f(10).clamp(1.0, 240.0),
            start_frame,
            end_frame: p.iv(12).max(start_frame),
            seed: p.iv(13).max(0) as u32,
            constraints: Vec::new(),
        }
    }
}

/// Rigid state of one piece. Cache files store the whole vector.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RbdBody {
    pub piece: u32,
    pub position: Vec3,
    pub rotation: Quat,
    pub linear: Vec3,
    pub angular: Vec3,
}

/// Complete rigid solver state at one frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RbdState {
    pub frame: i32,
    pub bodies: Vec<RbdBody>,
    pub broken: Vec<bool>,
}

/// Result of one cook up to the requested frame.
#[derive(Clone, Debug)]
pub struct RbdCook {
    pub state: RbdState,
    pub resumed_from: Option<i32>,
    pub stepped: i32,
}

/// Static data of one rigid piece read from the input geometry.
#[derive(Clone, Debug)]
pub struct RigidPiece {
    pub id: u32,
    pub indices: Vec<u32>,
    pub center: Vec3,
    pub local: Vec<Vec3>,
    pub collision: Vec<Vec3>,
    pub contact_radius: f32,
    pub mass: f32,
    pub inv_inertia: f32,
}

fn point_key(p: Vec3) -> (i64, i64, i64) {
    (
        (p.x * 4096.0).round() as i64,
        (p.y * 4096.0).round() as i64,
        (p.z * 4096.0).round() as i64,
    )
}

fn hash01(seed: u32, value: u32) -> f32 {
    let mut x = seed ^ value.wrapping_mul(0x9e37_79b9);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297a_2d39);
    x ^= x >> 15;
    (x & 0x00ff_ffff) as f32 / 16_777_216.0
}

fn fallback_stats(geometry: &Geometry) -> (Vec3, f32, f32) {
    let mut volume = 0.0f32;
    let mut centroid_sum = Vec3::ZERO;
    for tri in geometry.indices.chunks_exact(3) {
        let (a, b, c) = (
            geometry
                .positions
                .get(tri[0] as usize)
                .copied()
                .unwrap_or(Vec3::ZERO),
            geometry
                .positions
                .get(tri[1] as usize)
                .copied()
                .unwrap_or(Vec3::ZERO),
            geometry
                .positions
                .get(tri[2] as usize)
                .copied()
                .unwrap_or(Vec3::ZERO),
        );
        let tet = a.dot(b.cross(c)) / 6.0;
        volume += tet;
        centroid_sum += (a + b + c) * 0.25 * tet;
    }
    if volume.abs() > 1e-8 && centroid_sum.is_finite() {
        let center = centroid_sum / volume;
        let radius = geometry
            .positions
            .iter()
            .map(|p| p.distance(center))
            .fold(0.0f32, f32::max)
            .max(1e-3);
        (center, volume.abs(), radius)
    } else {
        let bounds = geometry.bounds();
        let center = bounds.center();
        let radius = bounds.min.max(bounds.max).distance(center).max(1e-3) * 0.0
            + geometry
                .positions
                .iter()
                .map(|p| p.distance(center))
                .fold(0.0f32, f32::max)
                .max(1e-3);
        let volume = (4.0 / 3.0) * std::f32::consts::PI * (radius * 0.62).powi(3);
        (center, volume.max(1e-4), radius)
    }
}

fn extract_pieces(geometry: &Geometry) -> Vec<RigidPiece> {
    let ranges = crate::fracture::piece_ranges(geometry);
    let mut pieces = Vec::new();
    for (id, indices) in ranges {
        if indices.is_empty() {
            continue;
        }
        let mut positions = Vec::with_capacity(indices.len());
        for &index in &indices {
            if let Some(&position) = geometry.positions.get(index as usize) {
                positions.push(position);
            }
        }
        if positions.is_empty() {
            continue;
        }
        let payload = geometry
            .fracture
            .as_ref()
            .and_then(|info| info.pieces.iter().find(|piece| piece.id == id));
        let (center, volume, base_radius) = match payload {
            Some(piece) => (piece.centroid, piece.volume.abs(), piece.radius),
            None => fallback_stats(geometry),
        };
        let local: Vec<Vec3> = positions.iter().map(|p| *p - center).collect();
        let radius = local
            .iter()
            .map(|v| v.length())
            .fold(base_radius, f32::max)
            .max(1e-3);
        let mut collision: Vec<Vec3> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for vertex in &local {
            if seen.insert(point_key(*vertex)) {
                collision.push(*vertex);
            }
        }
        let mass = volume.abs().max(1e-4);
        let inertia = (0.24 * mass * radius * radius).max(1e-5);
        let equivalent = (3.0 * mass / (4.0 * std::f32::consts::PI)).cbrt();
        let contact_radius = (equivalent * 1.2).max(radius * 0.32).max(0.02);
        pieces.push(RigidPiece {
            id,
            indices,
            center,
            local,
            collision,
            contact_radius,
            mass,
            inv_inertia: 1.0 / inertia,
        });
    }
    pieces
}

pub fn initial_state(config: &RbdConfig, pieces: &[RigidPiece], bond_count: usize) -> RbdState {
    let mut bodies = Vec::with_capacity(pieces.len());
    for piece in pieces {
        // A small seeded tumble keeps the seed meaningful without moving the
        // frame 1 rest shape.
        let spin = Vec3::new(
            hash01(config.seed, piece.id.wrapping_mul(3).wrapping_add(1)) - 0.5,
            hash01(config.seed, piece.id.wrapping_mul(3).wrapping_add(2)) - 0.5,
            hash01(config.seed, piece.id.wrapping_mul(3).wrapping_add(3)) - 0.5,
        ) * 0.14;
        bodies.push(RbdBody {
            piece: piece.id,
            position: piece.center,
            rotation: Quat::IDENTITY,
            linear: Vec3::ZERO,
            angular: spin,
        });
    }
    RbdState {
        frame: config.start_frame.max(1),
        bodies,
        broken: vec![false; bond_count],
    }
}

struct WorkCluster {
    members: Vec<(usize, Vec3, Quat)>,
    c: Vec3,
    q: Quat,
    v: Vec3,
    w: Vec3,
    inv_mass: f32,
    inv_inertia: f32,
    impulse: f32,
    correction: Vec3,
    world: Vec<(Vec3, Quat)>,
}

impl WorkCluster {
    fn sync(&mut self) {
        self.world.clear();
        for &(_, r_local, q_rel) in &self.members {
            self.world
                .push((self.c + self.q * r_local, (self.q * q_rel).normalize()));
        }
    }
}

fn build_clusters(
    bodies: &[RbdBody],
    pieces: &[RigidPiece],
    bonds: &[GlueBond],
    broken: &[bool],
) -> (Vec<WorkCluster>, HashMap<u32, usize>) {
    let count = bodies.len().min(pieces.len());
    let mut parent: Vec<usize> = (0..count).collect();
    fn find(parent: &mut [usize], mut index: usize) -> usize {
        while parent[index] != index {
            parent[index] = parent[parent[index]];
            index = parent[index];
        }
        index
    }
    let id_to_index: HashMap<u32, usize> = pieces
        .iter()
        .enumerate()
        .take(count)
        .map(|(index, piece)| (piece.id, index))
        .collect();
    for (bond_index, bond) in bonds.iter().enumerate() {
        if broken.get(bond_index).copied().unwrap_or(false) || bond.threshold <= 0.0 {
            continue;
        }
        let (Some(&a), Some(&b)) = (id_to_index.get(&bond.a), id_to_index.get(&bond.b)) else {
            continue;
        };
        let ra = find(&mut parent, a);
        let rb = find(&mut parent, b);
        if ra != rb {
            parent[rb] = ra;
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..count {
        let root = find(&mut parent, index);
        groups.entry(root).or_default().push(index);
    }
    let mut clusters = Vec::with_capacity(groups.len());
    let mut piece_cluster: HashMap<u32, usize> = HashMap::new();
    for members in groups.values() {
        let first = members[0];
        let q = bodies[first].rotation.normalize();
        let q_inv = q.inverse();
        let mut mass = 0.0f32;
        let mut c = Vec3::ZERO;
        for &index in members {
            let m = pieces[index].mass;
            mass += m;
            c += bodies[index].position * m;
        }
        if mass <= 0.0 {
            continue;
        }
        c /= mass;
        let mut v = Vec3::ZERO;
        let mut w = Vec3::ZERO;
        let mut inertia = 0.0f32;
        let mut data = Vec::with_capacity(members.len());
        for &index in members {
            let m = pieces[index].mass;
            v += bodies[index].linear * m;
            w += bodies[index].angular * m;
            let r_local = q_inv * (bodies[index].position - c);
            let q_rel = (q_inv * bodies[index].rotation).normalize();
            inertia += 1.0 / pieces[index].inv_inertia + m * r_local.length_squared() * 0.35;
            data.push((index, r_local, q_rel));
        }
        v /= mass;
        w /= mass;
        let inertia = inertia.max(mass * 0.0015).max(1e-4);
        let cluster_index = clusters.len();
        for &index in members {
            piece_cluster.insert(pieces[index].id, cluster_index);
        }
        let mut cluster = WorkCluster {
            members: data,
            c,
            q,
            v,
            w,
            inv_mass: 1.0 / mass,
            inv_inertia: 1.0 / inertia,
            impulse: 0.0,
            correction: Vec3::ZERO,
            world: Vec::new(),
        };
        cluster.sync();
        clusters.push(cluster);
    }
    (clusters, piece_cluster)
}

fn apply_impulse(cluster: &mut WorkCluster, r: Vec3, impulse: Vec3) {
    cluster.v += impulse * cluster.inv_mass;
    cluster.w += r.cross(impulse) * cluster.inv_inertia;
}

fn inverse_effective_mass(cluster: &WorkCluster, r: Vec3, normal: Vec3) -> f32 {
    cluster.inv_mass + cluster.inv_inertia * r.cross(normal).length_squared()
}

fn resolve_contact(
    cluster: &mut WorkCluster,
    point: Vec3,
    normal: Vec3,
    restitution: f32,
    friction: f32,
) {
    let r = point - cluster.c;
    let point_velocity = cluster.v + cluster.w.cross(r);
    let vn = point_velocity.dot(normal);
    if vn >= 0.0 {
        return;
    }
    let bounce = if vn < -0.7 { restitution } else { 0.0 };
    let inv = inverse_effective_mass(cluster, r, normal);
    if inv <= 1e-9 {
        return;
    }
    let jn = -(1.0 + bounce) * vn / inv;
    if jn <= 0.0 {
        return;
    }
    apply_impulse(cluster, r, normal * jn);
    cluster.impulse += jn;
    let point_velocity = cluster.v + cluster.w.cross(r);
    let tangential = point_velocity - normal * point_velocity.dot(normal);
    let speed = tangential.length();
    if speed > 1e-5 {
        let tangent = tangential / speed;
        let inv_t = inverse_effective_mass(cluster, r, tangent);
        if inv_t > 1e-9 {
            let jt = (-speed / inv_t).clamp(-friction * jn, friction * jn);
            apply_impulse(cluster, r, tangent * jt);
        }
    }
}

fn step_frame(
    config: &RbdConfig,
    pieces: &[RigidPiece],
    bonds: &[GlueBond],
    constraints: &[crate::constraints::Constraint],
    state: &mut RbdState,
) {
    if state.bodies.is_empty() || pieces.is_empty() {
        state.frame += 1;
        return;
    }
    let substeps = config.substeps.clamp(1, 4) as usize;
    let dt = 1.0 / (config.fps.max(1.0) * substeps as f32);
    let linear_damping = (-config.damping * dt * 2.5).exp();
    let angular_damping = (-config.damping * dt * 4.0).exp();
    let ground = config.ground;
    let friction = config.friction;
    let restitution = config.restitution;
    let sphere_radius = config.sphere_radius;
    let sphere_center = config.sphere_center;

    for _ in 0..substeps {
        let (mut clusters, piece_cluster) =
            build_clusters(&state.bodies, pieces, bonds, &state.broken);
        if clusters.is_empty() {
            break;
        }
        apply_constraint_forces(&mut clusters, pieces, &piece_cluster, constraints, dt);
        // Integrate each cluster as one rigid body.
        for cluster in &mut clusters {
            cluster.v.y += config.gravity * dt;
            cluster.v *= linear_damping;
            cluster.w *= angular_damping;
            cluster.c += cluster.v * dt;
            if cluster.w.length_squared() > 1e-12 {
                cluster.q = (Quat::from_scaled_axis(cluster.w * dt) * cluster.q).normalize();
            }
            cluster.sync();
        }

        // Ground and sphere contacts at every piece vertex.
        for cluster in &mut clusters {
            let mut deepest_ground = 0.0f32;
            let mut deepest_sphere: Option<(Vec3, f32)> = None;
            for member in 0..cluster.members.len() {
                let piece_index = cluster.members[member].0;
                let piece = &pieces[piece_index];
                let (world_position, world_rotation) = cluster.world[member];
                for local in &piece.collision {
                    let point = world_position + world_rotation * *local;
                    if point.y < ground {
                        let depth = ground - point.y;
                        if depth > deepest_ground {
                            deepest_ground = depth;
                        }
                        resolve_contact(cluster, point, Vec3::Y, restitution, friction);
                    }
                    if sphere_radius > 0.0 {
                        let offset = point - sphere_center;
                        let distance = offset.length();
                        if distance < sphere_radius {
                            let normal = if distance > 1e-6 {
                                offset / distance
                            } else {
                                Vec3::Y
                            };
                            let depth = sphere_radius - distance;
                            if deepest_sphere.is_none_or(|(_, best)| depth > best) {
                                deepest_sphere = Some((normal, depth));
                            }
                            let contact = sphere_center + normal * sphere_radius;
                            resolve_contact(cluster, contact, normal, restitution, friction);
                        }
                    }
                }
            }
            if deepest_ground > 0.0 {
                cluster.c.y += deepest_ground;
            }
            if let Some((normal, depth)) = deepest_sphere {
                cluster.c += normal * depth;
            }
            if deepest_ground > 0.0 || deepest_sphere.is_some() {
                cluster.sync();
            }
        }

        // Piece-to-piece sphere contacts between different clusters.
        let cluster_count = clusters.len();
        for a in 0..cluster_count {
            for b in a + 1..cluster_count {
                let (left, right) = clusters.split_at_mut(b);
                let ca = &mut left[a];
                let cb = &mut right[0];
                for ma in 0..ca.members.len() {
                    let piece_a = ca.members[ma].0;
                    let center_a = ca.world[ma].0;
                    let radius_a = pieces[piece_a].contact_radius;
                    for mb in 0..cb.members.len() {
                        let piece_b = cb.members[mb].0;
                        let center_b = cb.world[mb].0;
                        let radius_b = pieces[piece_b].contact_radius;
                        let delta = center_a - center_b;
                        let distance = delta.length();
                        let sum = radius_a + radius_b;
                        if distance >= sum || distance < 1e-6 {
                            continue;
                        }
                        let normal = delta / distance;
                        let penetration = sum - distance;
                        let contact = center_a - normal * (radius_a - penetration * 0.5);
                        let va = ca.v + ca.w.cross(contact - ca.c);
                        let vb = cb.v + cb.w.cross(contact - cb.c);
                        let relative = va - vb;
                        let vn = relative.dot(normal);
                        if vn < 0.0 {
                            let bounce = if vn < -0.8 { restitution } else { 0.0 };
                            let inv_a = inverse_effective_mass(ca, contact - ca.c, normal);
                            let inv_b = inverse_effective_mass(cb, contact - cb.c, normal);
                            let inv = inv_a + inv_b;
                            if inv > 1e-9 {
                                let jn = -(1.0 + bounce) * vn / inv;
                                if jn > 0.0 {
                                    apply_impulse(ca, contact - ca.c, normal * jn);
                                    apply_impulse(cb, contact - cb.c, -normal * jn);
                                    ca.impulse += jn * 0.5;
                                    cb.impulse += jn * 0.5;
                                    let va = ca.v + ca.w.cross(contact - ca.c);
                                    let vb = cb.v + cb.w.cross(contact - cb.c);
                                    let relative = va - vb;
                                    let tangential = relative - normal * relative.dot(normal);
                                    let speed = tangential.length();
                                    if speed > 1e-5 {
                                        let tangent = tangential / speed;
                                        let inv_t =
                                            inverse_effective_mass(ca, contact - ca.c, tangent)
                                                + inverse_effective_mass(
                                                    cb,
                                                    contact - cb.c,
                                                    tangent,
                                                );
                                        if inv_t > 1e-9 {
                                            let jt = (-speed / inv_t)
                                                .clamp(-friction * jn, friction * jn);
                                            apply_impulse(ca, contact - ca.c, tangent * jt);
                                            apply_impulse(cb, contact - cb.c, -tangent * jt);
                                        }
                                    }
                                }
                            }
                        }
                        let weight_a = ca.inv_mass / (ca.inv_mass + cb.inv_mass);
                        let weight_b = 1.0 - weight_a;
                        ca.correction += normal * penetration * weight_a;
                        cb.correction -= normal * penetration * weight_b;
                    }
                }
            }
        }
        for cluster in &mut clusters {
            if cluster.correction.length_squared() > 1e-12 {
                cluster.c += cluster.correction;
                cluster.sync();
            }
        }

        // Glue bonds break when the cluster impulse passes their threshold.
        if !bonds.is_empty() {
            let mut piece_cluster: HashMap<u32, usize> = HashMap::new();
            for (cluster_index, cluster) in clusters.iter().enumerate() {
                for &(piece_index, _, _) in &cluster.members {
                    piece_cluster.insert(pieces[piece_index].id, cluster_index);
                }
            }
            for (bond_index, bond) in bonds.iter().enumerate() {
                if state.broken.get(bond_index).copied().unwrap_or(false) {
                    continue;
                }
                if bond.threshold <= 0.0 {
                    continue;
                }
                let (Some(&ca), Some(&cb)) =
                    (piece_cluster.get(&bond.a), piece_cluster.get(&bond.b))
                else {
                    continue;
                };
                if ca == cb && clusters[ca].impulse > bond.threshold {
                    if let Some(slot) = state.broken.get_mut(bond_index) {
                        *slot = true;
                    }
                }
            }
        }

        // Write cluster motion back to the individual pieces.
        for cluster in &clusters {
            for (member, &(piece_index, r_local, q_rel)) in cluster.members.iter().enumerate() {
                let _ = member;
                let position = cluster.c + cluster.q * r_local;
                let rotation = (cluster.q * q_rel).normalize();
                let linear = cluster.v + cluster.w.cross(position - cluster.c);
                let body = &mut state.bodies[piece_index];
                body.position = position;
                body.rotation = rotation;
                body.linear = linear;
                body.angular = cluster.w;
            }
        }
        apply_constraint_locks(pieces, constraints, &mut state.bodies);
        // Distance-breaking glue constraints break when the pair pulls apart.
        if !bonds.is_empty() {
            let position_of = |id: u32| {
                pieces
                    .iter()
                    .enumerate()
                    .find(|(_, piece)| piece.id == id)
                    .and_then(|(index, _)| state.bodies.get(index))
                    .map(|body| body.position)
            };
            for (bond_index, bond) in bonds.iter().enumerate() {
                if state.broken.get(bond_index).copied().unwrap_or(false)
                    || bond.break_distance <= 0.0
                {
                    continue;
                }
                if let (Some(pa), Some(pb)) = (position_of(bond.a), position_of(bond.b)) {
                    if pa.distance(pb) > bond.rest_distance + bond.break_distance {
                        if let Some(slot) = state.broken.get_mut(bond_index) {
                            *slot = true;
                        }
                    }
                }
            }
        }
    }
    state.frame += 1;
}

fn apply_constraint_forces(
    clusters: &mut [WorkCluster],
    pieces: &[RigidPiece],
    piece_cluster: &HashMap<u32, usize>,
    constraints: &[crate::constraints::Constraint],
    dt: f32,
) {
    for constraint in constraints {
        match constraint.kind {
            crate::constraints::SPRING => {
                if constraint.b < 0 {
                    continue;
                }
                let (Some(&ca), Some(&cb)) = (
                    piece_cluster.get(&constraint.a),
                    piece_cluster.get(&(constraint.b as u32)),
                ) else {
                    continue;
                };
                if ca == cb {
                    continue;
                }
                let delta = clusters[cb].c - clusters[ca].c;
                let distance = delta.length();
                if distance < 1e-5 {
                    continue;
                }
                let direction = delta / distance;
                let stretch = distance - constraint.rest_length;
                let relative = (clusters[cb].v - clusters[ca].v).dot(direction);
                let impulse = (stretch * constraint.stiffness * 90.0
                    + relative * constraint.damping * 12.0)
                    * dt;
                clusters[ca].v += direction * impulse;
                clusters[cb].v -= direction * impulse;
            }
            crate::constraints::SOFT => {
                let Some(&ca) = piece_cluster.get(&constraint.a) else {
                    continue;
                };
                let delta = constraint.target - clusters[ca].c;
                let pull = constraint.stiffness * 45.0;
                let damp = constraint.damping.clamp(0.0, 1.0) * 6.0;
                clusters[ca].v += delta * pull * dt - clusters[ca].v * damp * dt;
            }
            _ => {}
        }
    }
    let _ = pieces;
}

fn apply_constraint_locks(
    pieces: &[RigidPiece],
    constraints: &[crate::constraints::Constraint],
    bodies: &mut [RbdBody],
) {
    let index_of = |id: u32| pieces.iter().position(|piece| piece.id == id);
    for constraint in constraints {
        let Some(index) = index_of(constraint.a) else {
            continue;
        };
        let Some(body) = bodies.get_mut(index) else {
            continue;
        };
        match constraint.kind {
            crate::constraints::PIN => {
                body.position = constraint.target;
                body.linear = Vec3::ZERO;
                body.angular = Vec3::ZERO;
            }
            crate::constraints::HINGE => {
                let axis = constraint.axis.normalize_or(Vec3::Y);
                let q = body.rotation.normalize();
                let sin_half = q.xyz().dot(axis);
                let mut angle = 2.0 * sin_half.atan2(q.w);
                if angle > std::f32::consts::PI {
                    angle -= std::f32::consts::TAU;
                } else if angle < -std::f32::consts::PI {
                    angle += std::f32::consts::TAU;
                }
                let clamped = angle.clamp(constraint.angle_min, constraint.angle_max);
                body.rotation = Quat::from_axis_angle(axis, clamped);
                let spin = body.angular.dot(axis);
                body.angular = axis * spin;
            }
            _ => {}
        }
    }
}

// ---- cache ------------------------------------------------------------------

pub fn state_path(directory: &str, frame: i32) -> std::path::PathBuf {
    Path::new(directory).join(format!("rigid.{frame:04}.rbd"))
}

pub fn save_state(directory: &str, state: &RbdState) -> Result<(), String> {
    if directory.trim().is_empty() {
        return Err("RBD Solve has no cache path; set one or turn Write off".to_string());
    }
    let path = state_path(directory, state.frame);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("RBD Solve could not make {}: {error}", parent.display()))?;
    }
    let text = serde_json::to_string(state)
        .map_err(|error| format!("RBD Solve could not encode frame {}: {error}", state.frame))?;
    std::fs::write(&path, text)
        .map_err(|error| format!("RBD Solve could not write {}: {error}", path.display()))
}

pub fn load_state(directory: &str, frame: i32) -> Result<RbdState, String> {
    let path = state_path(directory, frame);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("RBD Solve could not read {}: {error}", path.display()))?;
    let state: RbdState = serde_json::from_str(&text).map_err(|error| {
        format!(
            "RBD Solve found a damaged cache file {}: {error}",
            path.display()
        )
    })?;
    if state.bodies.len() != state.broken.len().max(state.bodies.len()) {
        return Err(format!(
            "RBD Solve cache file {} has a damaged state",
            path.display()
        ));
    }
    Ok(state)
}

/// The newest saved state at or before `frame`.
pub fn latest_state(directory: &str, frame: i32) -> Option<(i32, RbdState)> {
    for candidate in (1..=frame).rev() {
        if state_path(directory, candidate).exists() {
            if let Ok(state) = load_state(directory, candidate) {
                return Some((candidate, state));
            }
        }
    }
    None
}

/// Simulate the pieces from the start frame to `target` (clamped to the frame
/// range). Resume reads the newest saved state at or before the target; Write
/// saves every stepped frame to the cache directory.
#[allow(clippy::too_many_arguments)]
pub fn cook(
    config: &RbdConfig,
    pieces: &[RigidPiece],
    bonds: &[GlueBond],
    target: f32,
    cache: &str,
    resume: bool,
    write: bool,
) -> Result<RbdCook, String> {
    if (write || resume) && cache.trim().is_empty() {
        return Err(
            "RBD Solve has no cache path; set one, or turn Write and Resume off".to_string(),
        );
    }
    let start = config.start_frame.max(1);
    let end = config.end_frame.max(start);
    let target_frame = (target.round() as i32).clamp(start, end);
    let resumed = if resume {
        latest_state(cache, target_frame)
    } else {
        None
    };
    let (mut state, resumed_from) = match resumed {
        Some((frame, state)) => {
            if state.bodies.len() != pieces.len() || state.broken.len() != bonds.len() {
                let fresh = initial_state(config, pieces, bonds.len());
                (fresh, None)
            } else {
                (state, Some(frame))
            }
        }
        None => (initial_state(config, pieces, bonds.len()), None),
    };
    state.frame = state.frame.clamp(start, target_frame);
    let mut stepped = 0;
    if write && resumed_from.is_none() {
        save_state(cache, &state)?;
    }
    // A resumed state may sit before the start if the cache was made with a
    // different range; step it forward normally.
    while state.frame < target_frame {
        step_frame(config, pieces, bonds, &config.constraints, &mut state);
        stepped += 1;
        if write {
            save_state(cache, &state)?;
        }
    }
    Ok(RbdCook {
        state,
        resumed_from,
        stepped,
    })
}

/// Bake every frame in the solver frame range to the cache directory.
#[allow(dead_code)]
pub fn bake(
    config: &RbdConfig,
    pieces: &[RigidPiece],
    bonds: &[GlueBond],
    directory: &str,
) -> Result<Vec<i32>, String> {
    if directory.trim().is_empty() {
        return Err("RBD Solve bake needs a cache path".to_string());
    }
    let start = config.start_frame.max(1);
    let end = config.end_frame.max(start);
    let mut state = initial_state(config, pieces, bonds.len());
    state.frame = start;
    save_state(directory, &state)?;
    let mut frames = vec![start];
    while state.frame < end {
        step_frame(config, pieces, bonds, &config.constraints, &mut state);
        save_state(directory, &state)?;
        frames.push(state.frame);
    }
    Ok(frames)
}

// ---- nodes ------------------------------------------------------------------

/// Collision Ground node: a ground plane payload plus an optional preview slab.
pub fn ground_geometry(p: &Values) -> Geometry {
    let height = p.f(0);
    let friction = p.f(1).clamp(0.0, 1.0);
    let restitution = p.f(2).clamp(0.0, 1.0);
    let preview = p.bv(3);
    let mut out = Geometry::new();
    out.ground = Some(GroundPlane {
        height,
        friction,
        restitution,
    });
    if preview {
        let slab = crate::geometry::box_mesh(Vec3::new(8.0, 0.08, 8.0), 1).transformed(
            glam::Mat4::from_translation(Vec3::new(0.0, height - 0.04, 0.0)),
            Vec3::new(0.22, 0.24, 0.27),
        );
        out.append(&slab);
    }
    out.detail_attributes
        .floats
        .insert("ground_height".to_string(), vec![height]);
    out.detail_attributes
        .floats
        .insert("ground_friction".to_string(), vec![friction]);
    out.detail_attributes
        .floats
        .insert("ground_restitution".to_string(), vec![restitution]);
    out
}

/// Glue node: bond neighbouring pieces of a fractured input.
pub fn glue_geometry(input: Option<&Geometry>, p: &Values) -> Geometry {
    let Some(geometry) = input else {
        return Geometry::new();
    };
    let break_impulse = p.f(0).max(0.0);
    let bond_radius = p.f(1).clamp(0.001, 100.0);
    let ranges = crate::fracture::piece_ranges(geometry);
    let limit = bond_radius * bond_radius;
    let mut bonds = Vec::new();
    for i in 0..ranges.len() {
        for j in i + 1..ranges.len() {
            let mut touching = false;
            'search: for &a in &ranges[i].1 {
                let Some(&pa) = geometry.positions.get(a as usize) else {
                    continue;
                };
                for &b in &ranges[j].1 {
                    let Some(&pb) = geometry.positions.get(b as usize) else {
                        continue;
                    };
                    if pa.distance_squared(pb) <= limit {
                        touching = true;
                        break 'search;
                    }
                }
            }
            if touching {
                bonds.push(GlueBond {
                    a: ranges[i].0,
                    b: ranges[j].0,
                    threshold: break_impulse,
                    rest_distance: 0.0,
                    break_distance: 0.0,
                });
            }
        }
    }
    let mut out = geometry.clone();
    out.detail_attributes
        .floats
        .insert("glue_bonds".to_string(), vec![bonds.len() as f32]);
    out.detail_attributes
        .floats
        .insert("glue_break_impulse".to_string(), vec![break_impulse]);
    out.glue = Some(GlueInfo {
        break_impulse,
        bond_radius,
        bonds,
    });
    out
}

fn move_geometry(input: &Geometry, pieces: &[RigidPiece], state: &RbdState) -> Geometry {
    let mut out = input.clone();
    for (piece_index, piece) in pieces.iter().enumerate() {
        let Some(body) = state.bodies.get(piece_index) else {
            continue;
        };
        if body.piece != piece.id {
            continue;
        }
        for (k, &index) in piece.indices.iter().enumerate() {
            let Some(slot) = out.positions.get_mut(index as usize) else {
                continue;
            };
            let local = piece.local.get(k).copied().unwrap_or(Vec3::ZERO);
            *slot = body.position + body.rotation * local;
            if let Some(normal_slot) = out.normals.get_mut(index as usize) {
                let original = input
                    .normals
                    .get(index as usize)
                    .copied()
                    .unwrap_or(Vec3::Y);
                *normal_slot = (body.rotation * original).normalize_or(Vec3::Y);
            }
        }
    }
    out
}

/// RBD Solve node evaluation: takes fractured pieces (with an optional glue
/// payload) in slot 0 and an optional Collision Ground geometry in slot 1.
pub fn solve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let Some(geometry) = inputs.first().copied().flatten() else {
        return Geometry::new();
    };
    let pieces = extract_pieces(geometry);
    if pieces.is_empty() {
        return Geometry::new();
    }
    let mut config = RbdConfig::from_values(p);
    if let Some(ground) = inputs
        .get(1)
        .copied()
        .flatten()
        .and_then(|geometry| geometry.ground.as_ref())
    {
        config.ground = ground.height;
        config.friction = ground.friction;
        config.restitution = ground.restitution;
    }
    let mut bonds: Vec<GlueBond> = geometry
        .glue
        .as_ref()
        .map(|glue| glue.bonds.clone())
        .unwrap_or_default();
    let constraints = inputs
        .get(2)
        .copied()
        .flatten()
        .map(crate::constraints::parse)
        .unwrap_or_default();
    for constraint in &constraints {
        if constraint.kind == crate::constraints::GLUE && constraint.b >= 0 {
            bonds.push(GlueBond {
                a: constraint.a,
                b: constraint.b as u32,
                threshold: constraint.break_impulse,
                rest_distance: constraint.rest_length,
                break_distance: constraint.break_distance,
            });
        }
    }
    config.constraints = constraints.clone();
    let cache = p.string(14);
    let resume = p.bv(15);
    let write = p.bv(16);
    match cook(&config, &pieces, &bonds, p.f(0), cache, resume, write) {
        Ok(result) => {
            let mut out = move_geometry(geometry, &pieces, &result.state);
            let broken = result.state.broken.iter().filter(|flag| **flag).count();
            let broken_links: Vec<(u32, u32)> = bonds
                .iter()
                .enumerate()
                .filter(|(index, _)| result.state.broken.get(*index).copied().unwrap_or(false))
                .map(|(_, bond)| (bond.a, bond.b))
                .collect();
            out.attributes.floats.insert(
                "broken".to_string(),
                crate::constraints::broken_points(geometry, &broken_links),
            );
            out.detail_attributes.floats.insert(
                "constraint_broken".to_string(),
                vec![broken_links.len() as f32],
            );
            out.detail_attributes.floats.insert(
                "constraint_count".to_string(),
                vec![constraints.len() as f32],
            );
            out.detail_attributes
                .floats
                .insert("rbd_frame".to_string(), vec![result.state.frame as f32]);
            out.detail_attributes
                .floats
                .insert("rbd_bodies".to_string(), vec![pieces.len() as f32]);
            out.detail_attributes
                .floats
                .insert("rbd_broken".to_string(), vec![broken as f32]);
            out.detail_attributes
                .floats
                .insert("rbd_bonds".to_string(), vec![bonds.len() as f32]);
            out.detail_attributes.floats.insert(
                "rbd_resumed".to_string(),
                vec![
                    result
                        .resumed_from
                        .map(|frame| frame as f32)
                        .unwrap_or(-1.0),
                ],
            );
            out.detail_attributes
                .floats
                .insert("rbd_stepped".to_string(), vec![result.stepped as f32]);
            out
        }
        Err(error) => {
            record_error(&error);
            Geometry::new()
        }
    }
}

/// Test helper: read the rigid state from the last solve through the cache
/// path or re-run the solver directly.
#[cfg(test)]
fn piece_centroids(geometry: &Geometry) -> BTreeMap<u32, Vec3> {
    let mut map = BTreeMap::new();
    for (id, indices) in crate::fracture::piece_ranges(geometry) {
        let mut sum = Vec3::ZERO;
        let mut count = 0usize;
        for index in indices {
            if let Some(&p) = geometry.positions.get(index as usize) {
                sum += p;
                count += 1;
            }
        }
        if count > 0 {
            map.insert(id, sum / count as f32);
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::{NodeKind, Value};

    fn box_scene(size: Vec3, offset_y: f32) -> Geometry {
        let kind = NodeKind::Box;
        let mut values = crate::nodes::defaults(kind);
        values.0[0] = Value::Vec3(size);
        values.0[1] = Value::Int(1);
        let mesh = crate::nodes::evaluate(kind, &[], &values);
        mesh.transformed(
            glam::Mat4::from_translation(Vec3::new(0.0, offset_y, 0.0)),
            Vec3::ONE,
        )
    }

    fn fracture_params(pieces: i32, seed: i32) -> Values {
        let kind = NodeKind::Fracture;
        let mut values = crate::nodes::defaults(kind);
        values.0[0] = Value::Int(pieces);
        values.0[1] = Value::Int(seed);
        values.0[2] = Value::Float(0.3);
        values.0[3] = Value::Float(0.25);
        values.0[7] = Value::Float(0.0);
        values
    }

    fn glued(source: &Geometry, pieces: i32, seed: i32, threshold: f32) -> Geometry {
        let fractured = crate::nodes::evaluate(
            NodeKind::Fracture,
            &[Some(source)],
            &fracture_params(pieces, seed),
        );
        let kind = NodeKind::Glue;
        let mut values = crate::nodes::defaults(kind);
        values.0[0] = Value::Float(threshold);
        values.0[1] = Value::Float(0.18);
        crate::nodes::evaluate(kind, &[Some(&fractured)], &values)
    }

    fn rbd_values(frame: f32, ground: f32, sphere: Vec3, radius: f32, feather: bool) -> Values {
        let kind = NodeKind::RbdSolve;
        let mut values = crate::nodes::defaults(kind);
        values.0[0] = Value::Float(frame);
        values.0[1] = Value::Float(-9.8);
        values.0[2] = Value::Float(ground);
        values.0[3] = Value::Vec3(sphere);
        values.0[4] = Value::Float(radius);
        values.0[5] = Value::Float(0.2);
        values.0[6] = Value::Float(0.45);
        values.0[7] = Value::Bool(false);
        values.0[8] = Value::Float(0.08);
        values.0[9] = Value::Int(3);
        values.0[10] = Value::Float(24.0);
        values.0[11] = Value::Int(1);
        values.0[12] = Value::Int(60);
        values.0[13] = Value::Int(5);
        values.0[14] = Value::Text(if feather {
            "stream_rbd".to_string()
        } else {
            String::new()
        });
        values.0[15] = Value::Bool(false);
        values.0[16] = Value::Bool(false);
        values
    }

    #[test]
    fn glue_bonds_neighbouring_pieces() {
        let source = box_scene(Vec3::new(1.4, 1.4, 1.4), 0.0);
        let fractured =
            crate::nodes::evaluate(NodeKind::Fracture, &[Some(&source)], &fracture_params(8, 4));
        let info = fractured.fracture.as_ref().expect("pieces");
        let kind = NodeKind::Glue;
        let mut values = crate::nodes::defaults(kind);
        values.0[0] = Value::Float(3.0);
        values.0[1] = Value::Float(0.18);
        let result = crate::nodes::evaluate(kind, &[Some(&fractured)], &values);
        let glue = result.glue.as_ref().expect("glue payload");
        assert_eq!(glue.break_impulse, 3.0);
        assert!(!glue.bonds.is_empty(), "neighbouring pieces must bond");
        assert_eq!(
            result.detail_attributes.floats["glue_bonds"][0] as usize,
            glue.bonds.len()
        );
        let mut touched = std::collections::BTreeSet::new();
        for (index, bond) in glue.bonds.iter().enumerate() {
            assert_ne!(bond.a, bond.b);
            assert!(bond.a < bond.b);
            assert!(info.pieces.iter().any(|piece| piece.id == bond.a));
            assert!(info.pieces.iter().any(|piece| piece.id == bond.b));
            for other in &glue.bonds[index + 1..] {
                assert!(other.a != bond.a || other.b != bond.b, "no duplicate bonds");
            }
            touched.insert(bond.a);
            touched.insert(bond.b);
        }
        assert_eq!(
            touched.len(),
            info.pieces.len(),
            "every piece should touch at least one neighbour"
        );
        assert_eq!(crate::nodes::def(NodeKind::Glue).label, "Glue");
    }

    #[test]
    fn collision_ground_carries_a_plane_and_a_preview() {
        let kind = NodeKind::CollisionGround;
        let mut values = crate::nodes::defaults(kind);
        values.0[0] = Value::Float(1.5);
        values.0[1] = Value::Float(0.4);
        values.0[2] = Value::Float(0.25);
        values.0[3] = Value::Bool(true);
        let ground = crate::nodes::evaluate(kind, &[], &values);
        let payload = ground.ground.as_ref().expect("ground payload");
        assert_eq!(payload.height, 1.5);
        assert_eq!(payload.friction, 0.4);
        assert_eq!(payload.restitution, 0.25);
        assert_eq!(ground.tri_count(), 12);
        let bounds = ground.bounds();
        assert!((bounds.max.y - 1.5).abs() < 1e-4);
        assert_eq!(ground.detail_attributes.floats["ground_height"], vec![1.5]);
        values.0[3] = Value::Bool(false);
        let hidden = crate::nodes::evaluate(kind, &[], &values);
        assert_eq!(hidden.point_count(), 0);
        assert!(hidden.ground.is_some());
        assert_eq!(
            crate::nodes::def(NodeKind::CollisionGround).label,
            "Collision Ground"
        );
    }

    #[test]
    fn rbd_pieces_fall_and_rest_on_the_ground() {
        let source = box_scene(Vec3::new(1.4, 1.4, 1.4), 2.0);
        let fractured =
            crate::nodes::evaluate(NodeKind::Fracture, &[Some(&source)], &fracture_params(6, 3));
        let kind = NodeKind::RbdSolve;
        let at_rest = crate::nodes::evaluate(
            kind,
            &[Some(&fractured), None],
            &rbd_values(1.0, 0.0, Vec3::ZERO, 0.0, false),
        );
        for (rest, original) in at_rest.positions.iter().zip(&fractured.positions) {
            assert!(
                rest.distance(*original) < 1e-4,
                "frame 1 is the rest shape: {rest:?} vs {original:?}"
            );
        }
        let settled = crate::nodes::evaluate(
            kind,
            &[Some(&fractured), None],
            &rbd_values(40.0, 0.0, Vec3::ZERO, 0.0, false),
        );
        assert_eq!(settled.point_count(), fractured.point_count());
        assert_eq!(settled.tri_count(), fractured.tri_count());
        assert_eq!(settled.detail_attributes.floats["rbd_frame"], vec![40.0]);
        assert!(settled.normals.iter().all(|normal| normal.is_finite()));
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for point in &settled.positions {
            assert!(point.is_finite());
            assert!(point.y >= -0.03, "piece point below the ground: {point:?}");
            min_y = min_y.min(point.y);
            max_y = max_y.max(point.y);
        }
        assert!(min_y < 0.2, "pieces must reach the ground: {min_y}");
        assert!(max_y < 1.7, "pieces must fall from y = 2: {max_y}");
        assert_eq!(crate::nodes::def(NodeKind::RbdSolve).label, "RBD Solve");
        let repeat = crate::nodes::evaluate(
            kind,
            &[Some(&fractured), None],
            &rbd_values(40.0, 0.0, Vec3::ZERO, 0.0, false),
        );
        assert_eq!(
            settled.positions, repeat.positions,
            "solver is deterministic"
        );
        let mut other_seed = rbd_values(40.0, 0.0, Vec3::ZERO, 0.0, false);
        other_seed.0[13] = Value::Int(19);
        let seeded = crate::nodes::evaluate(kind, &[Some(&fractured), None], &other_seed);
        assert_ne!(
            settled.positions, seeded.positions,
            "seed changes the motion"
        );
    }

    #[test]
    fn rbd_sphere_collider_keeps_pieces_outside() {
        let source = box_scene(Vec3::new(1.2, 1.2, 1.2), 2.0);
        let fractured =
            crate::nodes::evaluate(NodeKind::Fracture, &[Some(&source)], &fracture_params(5, 2));
        let kind = NodeKind::RbdSolve;
        let sphere = Vec3::new(0.0, 0.7, 0.0);
        let radius = 0.7;
        for frame in [10.0, 30.0] {
            let solved = crate::nodes::evaluate(
                kind,
                &[Some(&fractured), None],
                &rbd_values(frame, 0.0, sphere, radius, false),
            );
            let mut touched_sphere = false;
            for point in &solved.positions {
                let distance = (*point - sphere).length();
                assert!(
                    distance >= radius - 0.06,
                    "frame {frame} point entered the sphere: {distance} < {radius}"
                );
                if distance < radius + 0.15 {
                    touched_sphere = true;
                }
                assert!(point.y >= -0.06);
            }
            assert!(
                touched_sphere,
                "pieces must touch the sphere by frame {frame}"
            );
        }
    }

    #[test]
    fn glue_holds_then_breaks_on_impact() {
        let source = box_scene(Vec3::new(1.2, 1.2, 1.2), 1.2);
        let held = glued(&source, 6, 4, 1000.0);
        let fragile = glued(&source, 6, 4, 1.5);
        let kind = NodeKind::RbdSolve;
        let early = rbd_values(3.0, 0.0, Vec3::ZERO, 0.0, false);
        let settled = rbd_values(35.0, 0.0, Vec3::ZERO, 0.0, false);

        let held_early = crate::nodes::evaluate(kind, &[Some(&held), None], &early);
        let held_late = crate::nodes::evaluate(kind, &[Some(&held), None], &settled);
        assert_eq!(
            held_late.detail_attributes.floats["rbd_broken"],
            vec![0.0],
            "a strong glue never breaks"
        );
        // A rigid cluster keeps all relative offsets on the way down.
        let c0 = piece_centroids(&held);
        let c1 = piece_centroids(&held_early);
        let c2 = piece_centroids(&held_late);
        for (a, b) in [(0u32, 1u32), (0, 2), (1, 2)] {
            if let (Some(a0), Some(b0), Some(a1), Some(b1), Some(a2), Some(b2)) = (
                c0.get(&a),
                c0.get(&b),
                c1.get(&a),
                c1.get(&b),
                c2.get(&a),
                c2.get(&b),
            ) {
                assert!(((*a1 - *b1).length() - (*a0 - *b0).length()).abs() < 0.01);
                assert!(((*a2 - *b2).length() - (*a0 - *b0).length()).abs() < 0.02);
            }
        }

        let fragile_early = crate::nodes::evaluate(kind, &[Some(&fragile), None], &early);
        assert_eq!(
            fragile_early.detail_attributes.floats["rbd_broken"],
            vec![0.0],
            "glue holds before the impact"
        );
        let scattered = crate::nodes::evaluate(kind, &[Some(&fragile), None], &settled);
        let broken = scattered.detail_attributes.floats["rbd_broken"][0];
        assert!(broken > 0.0, "the impact must break the glue: {broken}");
        assert!(
            scattered.detail_attributes.floats["rbd_bonds"][0] >= broken,
            "broken bonds are a subset of all bonds"
        );
        let before = piece_centroids(&fragile);
        let after = piece_centroids(&scattered);
        let ids: Vec<u32> = before.keys().copied().collect();
        let mut max_change = 0.0f32;
        for i in 0..ids.len() {
            for j in i + 1..ids.len() {
                if let (Some(a0), Some(b0), Some(a1), Some(b1)) = (
                    before.get(&ids[i]),
                    before.get(&ids[j]),
                    after.get(&ids[i]),
                    after.get(&ids[j]),
                ) {
                    let change = ((*a1 - *b1).length() - (*a0 - *b0).length()).abs();
                    max_change = max_change.max(change);
                }
            }
        }
        assert!(
            max_change > 0.05,
            "broken pieces must move relative to each other: {max_change}"
        );
        for point in &scattered.positions {
            assert!(point.y >= -0.05, "pieces fall through the floor: {point:?}");
        }
    }

    #[test]
    fn rbd_cache_bakes_and_resumes_to_the_same_state() {
        let source = box_scene(Vec3::new(1.2, 1.2, 1.2), 1.6);
        let fractured =
            crate::nodes::evaluate(NodeKind::Fracture, &[Some(&source)], &fracture_params(5, 2));
        let pieces = extract_pieces(&fractured);
        assert!(!pieces.is_empty());
        let bonds: Vec<GlueBond> = Vec::new();
        let config = RbdConfig::from_values(&rbd_values(1.0, 0.0, Vec3::ZERO, 0.0, false));
        let directory =
            std::env::temp_dir().join(format!("stream_rbd_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let directory_text = directory.to_string_lossy().to_string();
        let frames = bake(&config, &pieces, &bonds, &directory_text).expect("bake");
        assert!(frames.len() > 2);
        for &frame in &frames[..3] {
            assert!(state_path(&directory_text, frame).exists());
        }
        let full =
            cook(&config, &pieces, &bonds, 4.0, &directory_text, false, false).expect("full cook");
        let resumed = cook(&config, &pieces, &bonds, 4.0, &directory_text, true, false)
            .expect("resumed cook");
        assert_eq!(resumed.resumed_from, Some(4));
        assert_eq!(resumed.stepped, 0);
        assert_eq!(resumed.state, full.state);
        let step_directory =
            std::env::temp_dir().join(format!("stream_rbd_step_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&step_directory);
        let step_text = step_directory.to_string_lossy().to_string();
        let wrote =
            cook(&config, &pieces, &bonds, 4.0, &step_text, false, true).expect("write to 4");
        assert_eq!(wrote.state.frame, 4);
        assert!(state_path(&step_text, 4).exists());
        let longer =
            cook(&config, &pieces, &bonds, 8.0, &step_text, true, true).expect("resume and write");
        assert_eq!(longer.resumed_from, Some(4));
        assert_eq!(longer.stepped, 4);
        assert!(state_path(&step_text, 8).exists());
        let full_eight =
            cook(&config, &pieces, &bonds, 8.0, &step_text, false, false).expect("full to 8");
        assert_eq!(longer.state, full_eight.state);
        let _ = std::fs::remove_dir_all(&directory);
        let _ = std::fs::remove_dir_all(&step_directory);
    }

    #[test]
    fn a_scene_file_parses_and_evaluates_the_fracture_and_rbd_nodes() {
        let text = r#"{
            "app": "stream",
            "version": 2,
            "nodes": [
                {"title": "box", "kind": "Box", "params": [
                    {"Vec3": [1.2, 1.2, 1.2]}, {"Int": 1}
                ], "pos": [0.0, 0.0]},
                {"title": "move", "kind": "Transform", "params": [
                    {"Vec3": [0.0, 1.5, 0.0]}, {"Vec3": [0.0, 0.0, 0.0]},
                    {"Vec3": [1.0, 1.0, 1.0]}, {"Float": 1.0}
                ], "pos": [200.0, 0.0]},
                {"title": "fracture", "kind": "Fracture", "params": [
                    {"Int": 6}, {"Int": 3}, {"Float": 0.3}, {"Float": 0.25},
                    {"Vec3": [0.0, 0.0, 0.0]}, {"Float": 0.8}, {"Float": 0.0},
                    {"Float": 0.0}, {"Bool": true}
                ], "pos": [400.0, 0.0]},
                {"title": "glue", "kind": "Glue", "params": [
                    {"Float": 2.0}, {"Float": 0.18}
                ], "pos": [600.0, 0.0]},
                {"title": "ground", "kind": "CollisionGround", "params": [
                    {"Float": 0.0}, {"Float": 0.45}, {"Float": 0.2}, {"Bool": false}
                ], "pos": [600.0, 180.0]},
                {"title": "solve", "kind": "RbdSolve", "params": [
                    {"Float": 10.0}, {"Float": -9.8}, {"Float": 0.0},
                    {"Vec3": [0.0, 0.0, 0.0]}, {"Float": 0.0},
                    {"Float": 0.2}, {"Float": 0.45}, {"Bool": false},
                    {"Float": 0.08}, {"Int": 3}, {"Float": 24.0},
                    {"Int": 1}, {"Int": 40}, {"Int": 5},
                    {"Text": ""}, {"Bool": false}, {"Bool": false}
                ], "pos": [820.0, 0.0]}
            ],
            "edges": [
                {"from": 0, "to": 1, "slot": 0},
                {"from": 1, "to": 2, "slot": 0},
                {"from": 2, "to": 3, "slot": 0},
                {"from": 3, "to": 5, "slot": 0},
                {"from": 4, "to": 5, "slot": 1}
            ],
            "display": 5
        }"#;
        let (mut graph, _) = crate::graph::Graph::from_scene_json(text).expect("scene parses");
        graph.set_frame(10.0);
        let solved = graph.evaluate().expect("evaluate");
        assert_eq!(solved.detail_attributes.floats["rbd_frame"], vec![10.0]);
        assert_eq!(
            solved.detail_attributes.floats["rbd_bodies"][0] as usize > 0,
            true
        );
        let mut fresh = crate::graph::Graph::from_scene_json(text)
            .expect("parses again")
            .0;
        fresh.set_frame(10.0);
        let repeat = fresh.evaluate().expect("repeat");
        assert_eq!(solved.positions, repeat.positions);
        graph.set_frame(25.0);
        let later = graph.evaluate().expect("later");
        assert_ne!(solved.positions, later.positions);
    }

    fn constraint_network_on(
        input: &Geometry,
        kind: u8,
        group: &str,
        max_distance: f32,
        impulse: f32,
    ) -> Geometry {
        let kind_node = NodeKind::ConstraintNetwork;
        let mut values = crate::nodes::defaults(kind_node);
        values.0[crate::constraints::P_TYPE] = Value::Enum(kind as usize);
        values.0[crate::constraints::P_GROUP] = Value::Text(group.to_string());
        values.0[crate::constraints::P_MAX_DISTANCE] = Value::Float(max_distance);
        values.0[crate::constraints::P_BREAK_IMPULSE] = Value::Float(impulse);
        values.0[crate::constraints::P_BREAK_DISTANCE] = Value::Float(0.0);
        crate::nodes::evaluate(kind_node, &[Some(input)], &values)
    }

    #[test]
    fn glued_rbd_pair_holds_under_small_impulse_and_breaks_above_threshold() {
        let source = box_scene(Vec3::new(1.2, 1.2, 1.2), 1.8);
        let fractured =
            crate::nodes::evaluate(NodeKind::Fracture, &[Some(&source)], &fracture_params(2, 4));
        let ranges = crate::fracture::piece_ranges(&fractured);
        assert!(ranges.len() >= 2, "need two rigid pieces");
        let strong = constraint_network_on(&fractured, crate::constraints::GLUE, "", 10.0, 1000.0);
        let weak = constraint_network_on(&fractured, crate::constraints::GLUE, "", 10.0, 0.25);
        let parsed = crate::constraints::parse(&strong);
        assert!(
            !parsed.is_empty(),
            "the constraint network must emit a glue pair"
        );
        let kind = NodeKind::RbdSolve;
        let early = rbd_values(3.0, 0.0, Vec3::ZERO, 0.0, false);
        let late = rbd_values(35.0, 0.0, Vec3::ZERO, 0.0, false);
        let held_early =
            crate::nodes::evaluate(kind, &[Some(&fractured), None, Some(&strong)], &early);
        assert_eq!(held_early.detail_attributes.floats["rbd_broken"], vec![0.0]);
        let held = crate::nodes::evaluate(kind, &[Some(&fractured), None, Some(&strong)], &late);
        assert_eq!(
            held.detail_attributes.floats["rbd_broken"],
            vec![0.0],
            "strong glue holds"
        );
        let before = piece_centroids(&fractured);
        let after = piece_centroids(&held);
        let ids: Vec<u32> = before.keys().copied().collect();
        let preserved = ids.iter().enumerate().all(|(i, &a)| {
            ids[i + 1..].iter().all(|&b| {
                let d0 = before[&a].distance(before[&b]);
                let d1 = after[&a].distance(after[&b]);
                (d1 - d0).abs() < 0.12
            })
        });
        assert!(preserved, "strong glue keeps the pair together");

        let weak_early =
            crate::nodes::evaluate(kind, &[Some(&fractured), None, Some(&weak)], &early);
        assert_eq!(weak_early.detail_attributes.floats["rbd_broken"], vec![0.0]);
        let scattered = crate::nodes::evaluate(kind, &[Some(&fractured), None, Some(&weak)], &late);
        assert!(
            scattered.detail_attributes.floats["rbd_broken"][0] >= 1.0,
            "weak glue breaks above its threshold"
        );
        let broken_points = scattered.attributes.floats["broken"]
            .iter()
            .filter(|v| **v >= 0.5)
            .count();
        assert!(broken_points > 0, "broken attribute is written back");
    }

    #[test]
    fn hinge_limits_rotation_to_its_angle_range() {
        let source = box_scene(Vec3::new(1.0, 1.0, 1.0), 2.0);
        let fractured =
            crate::nodes::evaluate(NodeKind::Fracture, &[Some(&source)], &fracture_params(4, 2));
        let pieces = extract_pieces(&fractured);
        assert!(!pieces.is_empty());
        let config = RbdConfig::from_values(&rbd_values(1.0, 0.0, Vec3::ZERO, 0.0, false));
        let mut state = initial_state(&config, &pieces, 0);
        state.bodies[0].angular = Vec3::new(0.0, 9.0, 0.0);
        let axis = Vec3::Y;
        let max = 12.0f32.to_radians();
        let constraints = vec![crate::constraints::Constraint {
            kind: crate::constraints::HINGE,
            a: pieces[0].id,
            b: -1,
            target: pieces[0].center,
            rest_length: 0.0,
            stiffness: 0.0,
            damping: 0.0,
            break_impulse: 0.0,
            break_distance: 0.0,
            angle_min: -max,
            angle_max: max,
            axis,
            falloff: 0.0,
        }];
        for _ in 0..24 {
            step_frame(&config, &pieces, &[], &constraints, &mut state);
        }
        let q = state.bodies[0].rotation.normalize();
        let angle = 2.0 * q.xyz().dot(axis).atan2(q.w);
        assert!(
            angle >= -max - 1e-4 && angle <= max + 1e-4,
            "hinge rotation {angle} outside -{max}..{max}"
        );
        assert!(
            angle >= max * 0.85,
            "the hinge should rotate up to its upper limit: {angle} vs {max}"
        );
    }

    #[test]
    fn spring_returns_to_its_rest_length() {
        let source = box_scene(Vec3::new(1.4, 0.8, 0.8), 0.0);
        let fractured =
            crate::nodes::evaluate(NodeKind::Fracture, &[Some(&source)], &fracture_params(2, 4));
        let mut pieces = extract_pieces(&fractured);
        assert!(pieces.len() >= 2);
        for piece in &mut pieces {
            piece.contact_radius = 0.005;
        }
        let ids: Vec<u32> = pieces.iter().map(|piece| piece.id).collect();
        let initial = pieces[0].center.distance(pieces[1].center);
        let rest = initial * 0.55;
        let mut config = RbdConfig::from_values(&rbd_values(1.0, 0.0, Vec3::ZERO, 0.0, false));
        config.gravity = 0.0;
        config.seed = 0;
        config.start_frame = 1;
        config.end_frame = 80;
        config.constraints = vec![crate::constraints::Constraint {
            kind: crate::constraints::SPRING,
            a: ids[0],
            b: ids[1] as i32,
            target: (pieces[0].center + pieces[1].center) * 0.5,
            rest_length: rest,
            stiffness: 1.4,
            damping: 0.9,
            break_impulse: 0.0,
            break_distance: 0.0,
            angle_min: 0.0,
            angle_max: 0.0,
            axis: Vec3::Y,
            falloff: 0.0,
        }];
        let cooked = cook(&config, &pieces, &[], 70.0, "", false, false).expect("spring cook");
        let a = cooked
            .state
            .bodies
            .iter()
            .find(|body| body.piece == ids[0])
            .unwrap();
        let b = cooked
            .state
            .bodies
            .iter()
            .find(|body| body.piece == ids[1])
            .unwrap();
        let settled = a.position.distance(b.position);
        assert!(
            settled > initial * 0.4 && settled < initial * 0.85,
            "spring should settle near rest {rest}, started {initial}, settled {settled}"
        );
        assert!(
            (settled - rest).abs() < 0.12,
            "spring should return to rest {rest}: {settled}"
        );
    }
}
