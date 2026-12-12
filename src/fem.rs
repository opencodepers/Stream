//! A FEM network: a tetrahedral body with its own state, an ordered chain of
//! FEM nodes, per-frame state files that resume, and a bridge to SOPs.
//!
//! The network is one SOP node with two inputs. Input 0 is the surface to
//! simulate (or a volume to fill with tetrahedra) and input 1 supplies static
//! colliders. The chain runs in a fixed order every frame: Tetrahedralize, Pin,
//! Gravity, Elastic, Integrate, Collide. The whole state of a frame is one JSON
//! file, so a later cook reads it back and continues from there.
//!
//! A body keeps its rest pose, its current pose, the node velocities, the
//! lumped masses and the tetrahedra, plus the display surface and the
//! barycentric embedding that ties the surface to the tetrahedra. That is the
//! whole physics state, so a resumed cook needs nothing from the input.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glam::{Mat3, Vec3};
use serde::{Deserialize, Serialize};

use crate::dop::{Collider, colliders_from_geometry};
use crate::geometry::Geometry;
use crate::nodes::{Value, Values};

thread_local! {
    static LAST_STATE: RefCell<Option<FemState>> = const { RefCell::new(None) };
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The state of the most recent FEM cook, for the FEM Network pane.
pub fn last_state() -> Option<FemState> {
    LAST_STATE.with(|state| state.borrow().clone())
}

pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

pub fn clear_last_error() {
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
}

fn record_error(message: &str) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
}

// ---- the body -----------------------------------------------------------------

/// One tetrahedral body. The physics state is the rest pose, the current pose,
/// the velocities, the lumped masses and the tetrahedra. The display surface
/// and its embedding travel with the body, so the state is complete.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TetBody {
    pub id: u32,
    pub name: String,
    pub rest: Vec<Vec3>,
    pub positions: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
    pub masses: Vec<f32>,
    pub tets: Vec<[u32; 4]>,
    pub pinned: Vec<bool>,
    /// The surface the body deforms, in rest pose.
    pub surface: Geometry,
    /// For each surface point, the tetrahedron that holds it and its four
    /// barycentric weights.
    pub embed_tet: Vec<u32>,
    pub embed_weights: Vec<[f32; 4]>,
    /// Shortest rest edge, which sets the stable time step.
    pub min_edge: f32,
    pub volume: f32,
    /// Total mass of the body.
    pub mass: f32,
}

impl TetBody {
    pub fn node_count(&self) -> usize {
        self.rest.len()
    }

    pub fn tet_count(&self) -> usize {
        self.tets.len()
    }

    pub fn pinned_count(&self) -> usize {
        self.pinned.iter().filter(|pinned| **pinned).count()
    }

    /// Mean node speed, for the pane and the tests.
    pub fn mean_speed(&self) -> f32 {
        if self.velocities.is_empty() {
            return 0.0;
        }
        self.velocities
            .iter()
            .map(|velocity| velocity.length())
            .sum::<f32>()
            / self.velocities.len() as f32
    }

    /// The largest distance any node is from its rest position.
    pub fn max_displacement(&self) -> f32 {
        self.positions
            .iter()
            .zip(&self.rest)
            .map(|(position, rest)| position.distance(*rest))
            .fold(0.0, f32::max)
    }

    /// The current pose of the display surface, from the embedding.
    pub fn surface_positions(&self) -> Vec<Vec3> {
        self.surface
            .positions
            .iter()
            .enumerate()
            .map(|(index, _)| {
                let tet = self.embed_tet.get(index).copied().unwrap_or(0) as usize;
                let weights = self.embed_weights.get(index).copied().unwrap_or([0.25; 4]);
                let nodes = self.tets.get(tet).copied().unwrap_or([0, 0, 0, 0]);
                let mut position = Vec3::ZERO;
                for (slot, node) in nodes.iter().enumerate() {
                    let current = self
                        .positions
                        .get(*node as usize)
                        .copied()
                        .unwrap_or(Vec3::ZERO);
                    position += current * weights[slot];
                }
                position
            })
            .collect()
    }

    /// Inverse rest shape matrix and rest volume of every tetrahedron.
    fn rest_shape(&self) -> (Vec<Mat3>, Vec<f32>) {
        let mut inverses = Vec::with_capacity(self.tets.len());
        let mut volumes = Vec::with_capacity(self.tets.len());
        for tet in &self.tets {
            let p0 = self.rest[tet[0] as usize];
            let edges = Mat3::from_cols(
                self.rest[tet[1] as usize] - p0,
                self.rest[tet[2] as usize] - p0,
                self.rest[tet[3] as usize] - p0,
            );
            let determinant = edges.determinant();
            inverses.push(edges.try_inverse().unwrap_or(Mat3::IDENTITY));
            volumes.push(determinant.abs() / 6.0);
        }
        (inverses, volumes)
    }

    /// Add the internal elastic force to the velocities for one substep, then
    /// damp the whole body. Linear (small strain) elasticity.
    fn elastic_velocity(
        &mut self,
        inverses: &[Mat3],
        volumes: &[f32],
        settings: &ElasticSettings,
        dt: f32,
    ) {
        let mu = settings.mu;
        let lambda = mu * 2.0;
        let mut force = vec![Vec3::ZERO; self.positions.len()];
        for (index, tet) in self.tets.iter().enumerate() {
            let [n0, n1, n2, n3] = *tet;
            let p0 = self.positions[n0 as usize];
            let deformation = Mat3::from_cols(
                self.positions[n1 as usize] - p0,
                self.positions[n2 as usize] - p0,
                self.positions[n3 as usize] - p0,
            ) * inverses[index];
            let strain = (deformation + deformation.transpose() - Mat3::IDENTITY * 2.0) * 0.5;
            let trace = strain.col(0).x + strain.col(1).y + strain.col(2).z;
            let stress = strain * (2.0 * mu) + Mat3::IDENTITY * (lambda * trace);
            let gradients = inverses[index].transpose();
            let g1 = gradients.col(0);
            let g2 = gradients.col(1);
            let g3 = gradients.col(2);
            let g0 = -(g1 + g2 + g3);
            let scale = -volumes[index];
            force[n0 as usize] += (stress * g0) * scale;
            force[n1 as usize] += (stress * g1) * scale;
            force[n2 as usize] += (stress * g2) * scale;
            force[n3 as usize] += (stress * g3) * scale;
        }
        let damp = (1.0 - settings.damping * 0.5).clamp(0.0, 1.0);
        for index in 0..self.positions.len() {
            if self.pinned[index] {
                self.velocities[index] = Vec3::ZERO;
                continue;
            }
            let mass = self.masses[index].max(1e-6);
            let step = force[index] / mass * dt;
            if step.is_finite() {
                self.velocities[index] += step;
            }
            self.velocities[index] *= damp;
        }
    }

    /// Hold the pinned nodes at their rest position.
    fn apply_pins(&mut self) {
        for index in 0..self.positions.len() {
            if self.pinned[index] {
                self.positions[index] = self.rest[index];
                self.velocities[index] = Vec3::ZERO;
            }
        }
    }

    /// Keep the nodes above the floor and outside the colliders.
    fn collide(&mut self, settings: &CollideSettings, colliders: &[Collider]) {
        let restitution = settings.restitution;
        let friction = settings.friction;
        for index in 0..self.positions.len() {
            if self.pinned[index] {
                continue;
            }
            let mut position = self.positions[index];
            let mut velocity = self.velocities[index];
            let mut touched = false;
            if position.y < settings.floor {
                position.y = settings.floor;
                if velocity.y < 0.0 {
                    velocity.y = -velocity.y * restitution;
                    if velocity.y.abs() < 0.05 {
                        velocity.y = 0.0;
                    }
                }
                velocity.x *= 1.0 - friction;
                velocity.z *= 1.0 - friction;
                touched = true;
            }
            for collider in colliders {
                let (new_position, new_velocity, hit) =
                    collider.resolve(position, velocity, 0.0, restitution, friction);
                if hit {
                    position = new_position;
                    velocity = new_velocity;
                    touched = true;
                }
            }
            if touched && velocity.length() < 0.05 {
                velocity = Vec3::ZERO;
            }
            self.positions[index] = position;
            self.velocities[index] = velocity;
        }
    }
}

/// The whole simulation state of one frame.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FemState {
    pub frame: i32,
    pub next_id: u32,
    /// Substeps the last frame used, from the stable time step.
    pub substeps: u32,
    pub bodies: Vec<TetBody>,
}

impl FemState {
    pub fn empty() -> Self {
        Self {
            frame: 0,
            next_id: 1,
            substeps: 1,
            bodies: Vec::new(),
        }
    }

    pub fn tet_count(&self) -> usize {
        self.bodies.iter().map(TetBody::tet_count).sum()
    }

    pub fn node_count(&self) -> usize {
        self.bodies.iter().map(TetBody::node_count).sum()
    }

    pub fn pinned_count(&self) -> usize {
        self.bodies.iter().map(TetBody::pinned_count).sum()
    }
}

// ---- tetrahedral mesh ---------------------------------------------------------

/// A tetrahedral mesh of a surface: the grid nodes at rest, the tetrahedra,
/// and the embedding of every surface point.
#[derive(Clone, Debug, Default)]
pub struct TetMesh {
    pub rest: Vec<Vec3>,
    pub tets: Vec<[u32; 4]>,
    pub embed_tet: Vec<u32>,
    pub embed_weights: Vec<[f32; 4]>,
    pub min_edge: f32,
    pub volume: f32,
}

/// Does a ray along +X from `point` cross this surface an odd number of times?
/// The triangles are projected onto the YZ plane, which is the usual ray cast
/// test for a closed surface.
fn point_inside(geometry: &Geometry, point: Vec3) -> bool {
    let mut crossings = 0;
    for triangle in geometry.indices.chunks_exact(3) {
        let a = geometry.positions[triangle[0] as usize];
        let b = geometry.positions[triangle[1] as usize];
        let c = geometry.positions[triangle[2] as usize];
        let v0 = glam::Vec2::new(b.y - a.y, b.z - a.z);
        let v1 = glam::Vec2::new(c.y - a.y, c.z - a.z);
        let v2 = glam::Vec2::new(point.y - a.y, point.z - a.z);
        let determinant = v0.x * v1.y - v1.x * v0.y;
        if determinant.abs() < 1e-12 {
            continue;
        }
        let u = (v2.x * v1.y - v1.x * v2.y) / determinant;
        let v = (v0.x * v2.y - v2.x * v0.y) / determinant;
        if u < 0.0 || v < 0.0 || u + v > 1.0 {
            continue;
        }
        let x = a.x + u * (b.x - a.x) + v * (c.x - a.x);
        if x > point.x {
            crossings += 1;
        }
    }
    crossings % 2 == 1
}

/// The six tetrahedra of one cell, around the 0-7 diagonal.
const CELL_TETS: [[usize; 4]; 6] = [
    [0, 1, 3, 7],
    [0, 3, 2, 7],
    [0, 2, 6, 7],
    [0, 6, 4, 7],
    [0, 4, 5, 7],
    [0, 5, 1, 7],
];

/// Turn a closed surface into a tetrahedral mesh. The surface is filled on a
/// grid of `resolution` cells per axis; a cell is filled when its centre is
/// inside the surface, or when it holds a surface point, so the surface always
/// stays inside the mesh. A surface with no triangles fills the whole box.
pub fn tetrahedralize(surface: &Geometry, resolution: u32) -> TetMesh {
    let n = resolution.clamp(1, 12) as usize;
    let bounds = surface.bounds();
    let (low, high) = if bounds.is_valid() {
        (bounds.min, bounds.max)
    } else {
        (Vec3::splat(-0.5), Vec3::splat(0.5))
    };
    let raw = (high - low).max(Vec3::splat(1e-3));
    // The grid spans the bounds on their longest axis, so no part of the
    // surface lies outside it and a box fills exactly its own volume.
    let span = raw.max_element().max(1e-3);
    let cell = (span / n as f32).max(1e-4);
    let centre = (low + high) * 0.5;
    let origin = centre - Vec3::splat(cell * n as f32 * 0.5);
    let stride = n + 1;

    let closed = surface.tri_count() > 0;
    let mut filled = vec![false; n * n * n];
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let centre =
                    origin + Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5) * cell;
                // Nudge the probe off the cell faces so a ray never grazes an
                // edge of an axis aligned surface.
                let probe = centre + Vec3::splat(cell * 1.3e-3);
                filled[(z * n + y) * n + x] = !closed || point_inside(surface, probe);
            }
        }
    }
    for point in &surface.positions {
        let local = (*point - origin) / cell;
        let pick = |value: f32| (value.floor().max(0.0) as usize).min(n - 1);
        let (x, y, z) = (pick(local.x), pick(local.y), pick(local.z));
        filled[(z * n + y) * n + x] = true;
    }

    let mut corner = vec![u32::MAX; stride * stride * stride];
    let mut rest: Vec<Vec3> = Vec::new();
    let mut tets: Vec<[u32; 4]> = Vec::new();
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                if !filled[(z * n + y) * n + x] {
                    continue;
                }
                let mut corners = [0u32; 8];
                for slot in 0..8 {
                    let dx = slot & 1;
                    let dy = (slot >> 1) & 1;
                    let dz = (slot >> 2) & 1;
                    let key = (z + dz) * stride * stride + (y + dy) * stride + (x + dx);
                    if corner[key] == u32::MAX {
                        corner[key] = rest.len() as u32;
                        rest.push(
                            origin
                                + Vec3::new((x + dx) as f32, (y + dy) as f32, (z + dz) as f32)
                                    * cell,
                        );
                    }
                    corners[slot] = corner[key];
                }
                for pattern in CELL_TETS {
                    let mut nodes = [
                        corners[pattern[0]],
                        corners[pattern[1]],
                        corners[pattern[2]],
                        corners[pattern[3]],
                    ];
                    let p0 = rest[nodes[0] as usize];
                    let edges = Mat3::from_cols(
                        rest[nodes[1] as usize] - p0,
                        rest[nodes[2] as usize] - p0,
                        rest[nodes[3] as usize] - p0,
                    );
                    let determinant = edges.determinant();
                    if determinant.abs() < 1e-12 {
                        continue;
                    }
                    if determinant < 0.0 {
                        nodes.swap(1, 2);
                    }
                    tets.push(nodes);
                }
            }
        }
    }

    let mut volume = 0.0f32;
    for tet in &tets {
        let p0 = rest[tet[0] as usize];
        let edges = Mat3::from_cols(
            rest[tet[1] as usize] - p0,
            rest[tet[2] as usize] - p0,
            rest[tet[3] as usize] - p0,
        );
        volume += edges.determinant().abs() / 6.0;
    }

    let mut min_edge = f32::MAX;
    for tet in &tets {
        for pair in [[0usize, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]] {
            let distance = rest[tet[pair[0]] as usize].distance(rest[tet[pair[1]] as usize]);
            if distance > 1e-6 {
                min_edge = min_edge.min(distance);
            }
        }
    }
    if !min_edge.is_finite() {
        min_edge = cell;
    }

    // The embedding: for each surface point, the tetrahedron that holds it and
    // the barycentric weights. A point outside every tetrahedron takes the
    // tetrahedron it is nearest to, with its weights clamped.
    let mut inverses = Vec::with_capacity(tets.len());
    for tet in &tets {
        let p0 = rest[tet[0] as usize];
        let edges = Mat3::from_cols(
            rest[tet[1] as usize] - p0,
            rest[tet[2] as usize] - p0,
            rest[tet[3] as usize] - p0,
        );
        inverses.push(edges.try_inverse().unwrap_or(Mat3::IDENTITY));
    }
    let mut embed_tet = Vec::with_capacity(surface.positions.len());
    let mut embed_weights = Vec::with_capacity(surface.positions.len());
    for point in &surface.positions {
        let mut best = (0u32, [0.25f32; 4], f32::NEG_INFINITY);
        for (index, tet) in tets.iter().enumerate() {
            let local = inverses[index] * (*point - rest[tet[0] as usize]);
            let weights = [1.0 - local.x - local.y - local.z, local.x, local.y, local.z];
            let score = weights.iter().copied().fold(f32::INFINITY, f32::min);
            if score > best.2 {
                best = (index as u32, weights, score);
            }
            if score >= -1e-4 {
                break;
            }
        }
        let mut weights = best.1;
        for weight in &mut weights {
            *weight = weight.max(0.0);
        }
        let total: f32 = weights.iter().sum();
        if total > 1e-6 {
            for weight in &mut weights {
                *weight /= total;
            }
        } else {
            weights = [0.25; 4];
        }
        embed_tet.push(best.0);
        embed_weights.push(weights);
    }

    TetMesh {
        rest,
        tets,
        embed_tet,
        embed_weights,
        min_edge,
        volume,
    }
}

// ---- chain nodes --------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceMode {
    /// Use the input surface; make a box when there is no input.
    Surface,
    /// Ignore the input and make a box of the given size.
    Box,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TetSettings {
    pub resolution: u32,
    pub source: SourceMode,
    pub size: f32,
    pub mass: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PinSettings {
    pub group: String,
    pub radius: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ElasticSettings {
    /// Shear modulus. The bulk part (`lambda`) is twice this.
    pub mu: f32,
    pub damping: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CollideSettings {
    pub floor: f32,
    pub restitution: f32,
    pub friction: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IntegrateSettings {
    pub max_substeps: u32,
}

/// One node in the chain. The chain runs in this order every frame.
#[derive(Clone, Debug, PartialEq)]
pub enum FemNode {
    Tetrahedralize(TetSettings),
    Pin(PinSettings),
    Gravity(Vec3),
    Elastic(ElasticSettings),
    Integrate(IntegrateSettings),
    Collide(CollideSettings),
}

impl FemNode {
    pub fn name(&self) -> &'static str {
        match self {
            FemNode::Tetrahedralize(_) => "Tetrahedralize",
            FemNode::Pin(_) => "Pin",
            FemNode::Gravity(_) => "Gravity",
            FemNode::Elastic(_) => "Elastic",
            FemNode::Integrate(_) => "Integrate",
            FemNode::Collide(_) => "Collide",
        }
    }

    pub fn tag(&self) -> &'static str {
        match self {
            FemNode::Tetrahedralize(_) => "Tetrahedralize",
            FemNode::Pin(_) => "Pin",
            FemNode::Gravity(_) => "Gravity",
            FemNode::Elastic(_) => "Elastic",
            FemNode::Integrate(_) => "Integrate",
            FemNode::Collide(_) => "Collide",
        }
    }

    /// The node parameters this FEM node owns, in sheet order.
    pub fn params(&self) -> &'static [usize] {
        match self {
            FemNode::Tetrahedralize(_) => &TET_PARAMS,
            FemNode::Pin(_) => &PIN_PARAMS,
            FemNode::Gravity(_) => &GRAVITY_PARAMS,
            FemNode::Elastic(_) => &ELASTIC_PARAMS,
            FemNode::Integrate(_) => &INTEGRATE_PARAMS,
            FemNode::Collide(_) => &COLLIDE_PARAMS,
        }
    }
}

// Parameter indices of the FEM Network node, in sheet order.
pub const P_NAME: usize = 0;
pub const P_FPS: usize = 1;
pub const P_TET_ON: usize = 2;
pub const P_RESOLUTION: usize = 3;
pub const P_SOURCE: usize = 4;
pub const P_SIZE: usize = 5;
pub const P_MASS: usize = 6;
pub const P_PIN_ON: usize = 7;
pub const P_PIN_GROUP: usize = 8;
pub const P_PIN_RADIUS: usize = 9;
pub const P_GRAVITY_ON: usize = 10;
pub const P_GRAVITY: usize = 11;
pub const P_ELASTIC_ON: usize = 12;
pub const P_STIFFNESS: usize = 13;
pub const P_DAMPING: usize = 14;
pub const P_INTEGRATE_ON: usize = 15;
pub const P_SUBSTEPS: usize = 16;
pub const P_COLLIDE_ON: usize = 17;
pub const P_FLOOR: usize = 18;
pub const P_RESTITUTION: usize = 19;
pub const P_FRICTION: usize = 20;
pub const P_CACHE: usize = 21;
pub const P_RESUME: usize = 22;
pub const P_WRITE: usize = 23;
pub const P_FRAME: usize = 24;

pub const TET_PARAMS: [usize; 5] = [P_TET_ON, P_RESOLUTION, P_SOURCE, P_SIZE, P_MASS];
pub const PIN_PARAMS: [usize; 3] = [P_PIN_ON, P_PIN_GROUP, P_PIN_RADIUS];
pub const GRAVITY_PARAMS: [usize; 2] = [P_GRAVITY_ON, P_GRAVITY];
pub const ELASTIC_PARAMS: [usize; 3] = [P_ELASTIC_ON, P_STIFFNESS, P_DAMPING];
pub const INTEGRATE_PARAMS: [usize; 2] = [P_INTEGRATE_ON, P_SUBSTEPS];
pub const COLLIDE_PARAMS: [usize; 4] = [P_COLLIDE_ON, P_FLOOR, P_RESTITUTION, P_FRICTION];

// ---- the network --------------------------------------------------------------

/// One FEM network: the settings, the chain and the cache.
#[derive(Clone, Debug)]
pub struct Network {
    pub name: String,
    pub fps: f32,
    pub cache: String,
    pub resume: bool,
    pub write: bool,
    pub nodes: Vec<FemNode>,
    pub colliders: Vec<Collider>,
}

fn vector(values: &Values, index: usize) -> Vec3 {
    match values.0.get(index) {
        Some(Value::Vec3(value)) | Some(Value::Color(value)) => *value,
        _ => Vec3::ZERO,
    }
}

impl Network {
    pub fn from_values(values: &Values) -> Self {
        let mut nodes = Vec::new();
        if values.bv(P_TET_ON) {
            nodes.push(FemNode::Tetrahedralize(TetSettings {
                resolution: values.iv(P_RESOLUTION).clamp(1, 12) as u32,
                source: if values.iv(P_SOURCE) == 1 {
                    SourceMode::Box
                } else {
                    SourceMode::Surface
                },
                size: values.f(P_SIZE).clamp(0.05, 50.0),
                mass: values.f(P_MASS).clamp(1e-3, 1e4),
            }));
        }
        if values.bv(P_PIN_ON) {
            nodes.push(FemNode::Pin(PinSettings {
                group: values.string(P_PIN_GROUP).to_string(),
                radius: values.f(P_PIN_RADIUS).max(0.0),
            }));
        }
        if values.bv(P_GRAVITY_ON) {
            nodes.push(FemNode::Gravity(vector(values, P_GRAVITY)));
        }
        if values.bv(P_ELASTIC_ON) {
            nodes.push(FemNode::Elastic(ElasticSettings {
                mu: values.f(P_STIFFNESS).clamp(0.0, 1.0e5),
                damping: values.f(P_DAMPING).clamp(0.0, 1.0),
            }));
        }
        if values.bv(P_INTEGRATE_ON) {
            nodes.push(FemNode::Integrate(IntegrateSettings {
                max_substeps: values.iv(P_SUBSTEPS).clamp(1, 512) as u32,
            }));
        }
        if values.bv(P_COLLIDE_ON) {
            nodes.push(FemNode::Collide(CollideSettings {
                floor: values.f(P_FLOOR),
                restitution: values.f(P_RESTITUTION).clamp(0.0, 0.95),
                friction: values.f(P_FRICTION).clamp(0.0, 1.0),
            }));
        }
        Self {
            name: values.string(P_NAME).to_string(),
            fps: values.f(P_FPS).clamp(1.0, 240.0),
            cache: values.string(P_CACHE).to_string(),
            resume: values.bv(P_RESUME),
            write: values.bv(P_WRITE),
            nodes,
            colliders: Vec::new(),
        }
    }

    pub fn solver(&self, name: &'static str) -> Option<&FemNode> {
        self.nodes.iter().find(|node| node.tag() == name)
    }

    pub fn tet_settings(&self) -> Option<&TetSettings> {
        match self.solver("Tetrahedralize") {
            Some(FemNode::Tetrahedralize(settings)) => Some(settings),
            _ => None,
        }
    }

    pub fn elastic_settings(&self) -> Option<&ElasticSettings> {
        match self.solver("Elastic") {
            Some(FemNode::Elastic(settings)) => Some(settings),
            _ => None,
        }
    }

    pub fn elastic_mu(&self) -> f32 {
        self.elastic_settings()
            .map(|settings| settings.mu)
            .unwrap_or(0.0)
    }

    pub fn gravity(&self) -> Vec3 {
        match self.solver("Gravity") {
            Some(FemNode::Gravity(force)) => *force,
            _ => Vec3::ZERO,
        }
    }

    pub fn pin_settings(&self) -> Option<&PinSettings> {
        match self.solver("Pin") {
            Some(FemNode::Pin(settings)) => Some(settings),
            _ => None,
        }
    }

    pub fn collide_settings(&self) -> Option<&CollideSettings> {
        match self.solver("Collide") {
            Some(FemNode::Collide(settings)) => Some(settings),
            _ => None,
        }
    }

    pub fn max_substeps(&self) -> u32 {
        match self.solver("Integrate") {
            Some(FemNode::Integrate(settings)) => settings.max_substeps,
            _ => 1,
        }
    }

    pub fn dt(&self) -> f32 {
        1.0 / self.fps.max(1.0)
    }

    /// The stable time step of a body, from its shortest rest edge and the wave
    /// speed `sqrt((lambda + 2 mu) / rho)`. The frame divides into substeps of
    /// at most half of that step, which keeps the explicit update stable.
    pub fn stable_substeps(&self, body: &TetBody) -> u32 {
        let max = self.max_substeps().max(1);
        if self.elastic_settings().is_none() {
            return 1;
        }
        let mu = self.elastic_mu();
        let lambda = mu * 2.0;
        let density = (body.mass / body.volume.max(1e-6)).max(1e-6);
        let speed = ((lambda + 2.0 * mu) / density).sqrt().max(1e-3);
        let critical = body.min_edge.max(1e-4) / speed;
        if !critical.is_finite() || critical <= 0.0 {
            return 1;
        }
        ((self.dt() / (0.5 * critical)).ceil() as u32).clamp(1, max)
    }

    /// The starting state: one body per input surface.
    pub fn initial_state(&self, surface: &Geometry) -> FemState {
        let mut state = FemState::empty();
        if surface.point_count() == 0 {
            return state;
        }
        let body = self.new_body(format!("{}1", self.name), surface.clone());
        state.bodies.push(body);
        state.next_id = 2;
        state
    }

    /// Build one body: the tetrahedral mesh, the masses and the pinned nodes.
    pub fn new_body(&self, name: String, input: Geometry) -> TetBody {
        let settings = self.tet_settings().cloned().unwrap_or(TetSettings {
            resolution: 4,
            source: SourceMode::Surface,
            size: 1.0,
            mass: 1.0,
        });
        let surface = match settings.source {
            SourceMode::Box => crate::geometry::box_mesh(
                Vec3::splat(settings.size),
                settings.resolution.clamp(1, 12),
            ),
            SourceMode::Surface => {
                if input.point_count() == 0 {
                    crate::geometry::box_mesh(
                        Vec3::splat(settings.size),
                        settings.resolution.clamp(1, 12),
                    )
                } else {
                    input
                }
            }
        };
        let mesh = tetrahedralize(&surface, settings.resolution);
        let volume = mesh.volume.max(1e-6);
        let density = settings.mass / volume;
        let mut masses = vec![0.0f32; mesh.rest.len()];
        for tet in &mesh.tets {
            let p0 = mesh.rest[tet[0] as usize];
            let edges = Mat3::from_cols(
                mesh.rest[tet[1] as usize] - p0,
                mesh.rest[tet[2] as usize] - p0,
                mesh.rest[tet[3] as usize] - p0,
            );
            let share = edges.determinant().abs() / 6.0 * density / 4.0;
            for node in tet {
                masses[*node as usize] += share;
            }
        }
        for mass in &mut masses {
            *mass = mass.max(1e-6);
        }
        let pinned = self.pinned_nodes(&surface, &mesh.rest);
        TetBody {
            id: 0,
            name,
            rest: mesh.rest.clone(),
            positions: mesh.rest.clone(),
            velocities: vec![Vec3::ZERO; mesh.rest.len()],
            masses,
            tets: mesh.tets,
            pinned,
            surface,
            embed_tet: mesh.embed_tet,
            embed_weights: mesh.embed_weights,
            min_edge: mesh.min_edge,
            volume,
            mass: settings.mass,
        }
    }

    /// A node is pinned when its rest position is within `radius` of a point in
    /// the named point group. When the radius reaches no node, the nearest node
    /// to each group point is pinned instead.
    fn pinned_nodes(&self, surface: &Geometry, rest: &[Vec3]) -> Vec<bool> {
        let mut pinned = vec![false; rest.len()];
        let Some(settings) = self.pin_settings() else {
            return pinned;
        };
        let name = settings.group.trim();
        if name.is_empty() {
            return pinned;
        }
        let targets: Vec<Vec3> = surface
            .groups
            .points
            .get(name)
            .map(|members| {
                members
                    .iter()
                    .filter_map(|index| surface.positions.get(*index as usize).copied())
                    .collect()
            })
            .unwrap_or_default();
        if targets.is_empty() {
            return pinned;
        }
        let reach = settings.radius.max(0.0);
        let limit = reach * reach + 1e-9;
        for (index, node) in rest.iter().enumerate() {
            if targets
                .iter()
                .any(|target| target.distance_squared(*node) <= limit)
            {
                pinned[index] = true;
            }
        }
        if !pinned.iter().any(|value| *value) {
            for target in &targets {
                let mut best = 0usize;
                let mut best_distance = f32::MAX;
                for (index, node) in rest.iter().enumerate() {
                    let distance = node.distance_squared(*target);
                    if distance < best_distance {
                        best_distance = distance;
                        best = index;
                    }
                }
                if let Some(slot) = pinned.get_mut(best) {
                    *slot = true;
                }
            }
        }
        pinned
    }

    /// Advance the state by one frame. The chain order is Tetrahedralize, Pin,
    /// Gravity, Elastic, Integrate, Collide; each step runs once per substep.
    pub fn step(&self, state: &mut FemState, frame: i32, colliders: &[Collider]) {
        let gravity = self.gravity();
        let elastic = self.elastic_settings().cloned();
        let collide = self.collide_settings().cloned();
        for body in &mut state.bodies {
            let substeps = self.stable_substeps(body);
            let dt = self.dt() / substeps as f32;
            let (inverses, volumes) = body.rest_shape();
            for _ in 0..substeps {
                if gravity.length_squared() > 0.0 {
                    for (velocity, mass) in body.velocities.iter_mut().zip(&body.masses) {
                        if *mass > 0.0 {
                            *velocity += gravity * dt;
                        }
                    }
                }
                if let Some(elastic) = &elastic {
                    body.elastic_velocity(&inverses, &volumes, elastic, dt);
                }
                for (position, velocity) in body.positions.iter_mut().zip(body.velocities.iter()) {
                    *position += *velocity * dt;
                }
                body.apply_pins();
                if let Some(collide) = &collide {
                    body.collide(collide, colliders);
                }
            }
            state.substeps = substeps;
        }
        state.frame = frame;
    }
}

// ---- cache --------------------------------------------------------------------

pub fn state_path(directory: &str, frame: i32) -> PathBuf {
    Path::new(directory).join(format!("fem.{frame:04}.fem"))
}

pub fn save_state(directory: &str, state: &FemState) -> Result<(), String> {
    let path = state_path(directory, state.frame);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("FEM Network could not make {}: {error}", parent.display()))?;
    }
    let text = serde_json::to_string(state).map_err(|error| {
        format!(
            "FEM Network could not encode frame {}: {error}",
            state.frame
        )
    })?;
    std::fs::write(&path, text)
        .map_err(|error| format!("FEM Network could not write {}: {error}", path.display()))
}

pub fn load_state(directory: &str, frame: i32) -> Result<FemState, String> {
    let path = state_path(directory, frame);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("FEM Network could not read {}: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| {
        format!(
            "FEM Network found a damaged state file {}: {error}",
            path.display()
        )
    })
}

/// The newest saved state at or before `frame`.
pub fn latest_state(directory: &str, frame: i32) -> Option<(i32, FemState)> {
    for candidate in (1..=frame).rev() {
        if state_path(directory, candidate).exists() {
            return load_state(directory, candidate)
                .ok()
                .map(|state| (candidate, state));
        }
    }
    None
}

// ---- cook ---------------------------------------------------------------------

/// What one cook did: the final state and how it got there.
#[derive(Clone, Debug)]
pub struct Cook {
    pub state: FemState,
    /// The frame the cook resumed from, when it read a state file.
    pub resumed_from: Option<i32>,
    /// Frames stepped during this cook.
    pub stepped: i32,
}

/// Simulate up to `target`, resuming from the newest saved state when asked.
pub fn cook(
    network: &Network,
    surface: &Geometry,
    colliders: &[Collider],
    target: i32,
) -> Result<Cook, String> {
    let target = target.max(1);
    if (network.write || network.resume) && network.cache.trim().is_empty() {
        return Err(
            "FEM Network has no cache path; set one, or turn Write and Resume off".to_string(),
        );
    }
    let resumed = if network.resume {
        latest_state(&network.cache, target)
    } else {
        None
    };
    let (mut state, resumed_from) = match resumed {
        Some((frame, state)) => (state, Some(frame)),
        None => (network.initial_state(surface), None),
    };
    let mut stepped = 0;
    if network.write && resumed_from.is_none() {
        save_state(&network.cache, &state)?;
    }
    while state.frame < target {
        let frame = state.frame + 1;
        network.step(&mut state, frame, colliders);
        state.frame = frame;
        stepped += 1;
        if network.write {
            save_state(&network.cache, &state)?;
        }
    }
    Ok(Cook {
        state,
        resumed_from,
        stepped,
    })
}

/// The SOP output: every body's deformed surface, with one normal per vertex,
/// `fem_id`, `fem_pin`, `fem_speed` and `v` on every point.
pub fn state_to_geometry(state: &FemState) -> Geometry {
    let mut out = Geometry::with_capacity(0, 0);
    let mut floats: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    let mut vectors: BTreeMap<String, Vec<Vec3>> = BTreeMap::new();

    for body in &state.bodies {
        let deformed = body.surface_positions();
        let start = out.positions.len() as u32;
        let points = body.surface.point_count();
        for (index, position) in deformed.iter().enumerate() {
            let normal = body.surface.normals.get(index).copied().unwrap_or(Vec3::Y);
            let color = body.surface.colors.get(index).copied().unwrap_or(Vec3::ONE);
            let scale = body.surface.pscale.get(index).copied().unwrap_or(1.0);
            out.add_point(*position, normal, color, scale);
        }
        for triangle in body.surface.indices.chunks_exact(3) {
            out.add_tri(
                start + triangle[0],
                start + triangle[1],
                start + triangle[2],
            );
        }
        for (name, values) in &body.surface.attributes.floats {
            let column = floats.entry(name.clone()).or_default();
            for index in 0..points {
                column.push(values.get(index).copied().unwrap_or(0.0));
            }
        }
        for (name, values) in &body.surface.attributes.vectors {
            let column = vectors.entry(name.clone()).or_default();
            for index in 0..points {
                column.push(values.get(index).copied().unwrap_or(Vec3::ZERO));
            }
        }
        for index in 0..points {
            let tet = body.embed_tet.get(index).copied().unwrap_or(0) as usize;
            let weights = body.embed_weights.get(index).copied().unwrap_or([0.25; 4]);
            let nodes = body.tets.get(tet).copied().unwrap_or([0, 0, 0, 0]);
            let mut velocity = Vec3::ZERO;
            let mut pinned = false;
            for (slot, node) in nodes.iter().enumerate() {
                velocity += body
                    .velocities
                    .get(*node as usize)
                    .copied()
                    .unwrap_or(Vec3::ZERO)
                    * weights[slot];
                pinned |= body.pinned.get(*node as usize).copied().unwrap_or(false);
            }
            floats
                .entry("fem_id".to_string())
                .or_default()
                .push(body.id as f32);
            floats
                .entry("fem_pin".to_string())
                .or_default()
                .push(if pinned { 1.0 } else { 0.0 });
            floats
                .entry("fem_speed".to_string())
                .or_default()
                .push(velocity.length());
            vectors.entry("v".to_string()).or_default().push(velocity);
        }
    }

    let count = out.positions.len();
    for (name, mut column) in floats {
        column.resize(count, 0.0);
        out.attributes.floats.insert(name, column);
    }
    for (name, mut column) in vectors {
        if column.len() < count {
            column.resize(count, Vec3::ZERO);
        }
        out.attributes.vectors.insert(name, column);
    }
    out.compute_normals();
    out.detail_attributes
        .floats
        .insert("fem_frame".to_string(), vec![state.frame as f32]);
    out.detail_attributes
        .floats
        .insert("fem_bodies".to_string(), vec![state.bodies.len() as f32]);
    out.detail_attributes
        .floats
        .insert("fem_tets".to_string(), vec![state.tet_count() as f32]);
    out.detail_attributes
        .floats
        .insert("fem_nodes".to_string(), vec![state.node_count() as f32]);
    out.detail_attributes
        .floats
        .insert("fem_pinned".to_string(), vec![state.pinned_count() as f32]);
    out.detail_attributes
        .floats
        .insert("fem_substeps".to_string(), vec![state.substeps as f32]);
    out
}

/// The node entry point: input 0 is the surface, input 1 the colliders, and
/// the state goes into the thread-local slot for the FEM pane.
pub fn evaluate(inputs: &[Option<&Geometry>], values: &Values) -> Geometry {
    let mut network = Network::from_values(values);
    network.colliders = colliders_from_geometry(inputs.get(1).and_then(|input| *input));
    let empty = Geometry::new();
    let surface = inputs.first().and_then(|input| *input).unwrap_or(&empty);
    let target = values.iv(P_FRAME).max(1);
    match cook(&network, surface, &network.colliders, target) {
        Ok(cook) => {
            LAST_STATE.with(|state| *state.borrow_mut() = Some(cook.state.clone()));
            clear_last_error();
            let mut geometry = state_to_geometry(&cook.state);
            geometry.detail_attributes.floats.insert(
                "fem_resumed".to_string(),
                vec![cook.resumed_from.map(|frame| frame as f32).unwrap_or(-1.0)],
            );
            geometry
        }
        Err(error) => {
            record_error(&error);
            Geometry::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::Value;

    fn known_values() -> Values {
        let mut list = vec![Value::Float(0.0); P_FRAME + 1];
        list[P_NAME] = Value::Text("fem".to_string());
        list[P_FPS] = Value::Float(24.0);
        list[P_TET_ON] = Value::Bool(true);
        list[P_RESOLUTION] = Value::Int(4);
        list[P_SOURCE] = Value::Int(0);
        list[P_SIZE] = Value::Float(1.0);
        list[P_MASS] = Value::Float(1.0);
        list[P_PIN_ON] = Value::Bool(false);
        list[P_PIN_GROUP] = Value::Text("pin".to_string());
        list[P_PIN_RADIUS] = Value::Float(0.2);
        list[P_GRAVITY_ON] = Value::Bool(true);
        list[P_GRAVITY] = Value::Vec3(Vec3::new(0.0, -9.8, 0.0));
        list[P_ELASTIC_ON] = Value::Bool(true);
        list[P_STIFFNESS] = Value::Float(100.0);
        list[P_DAMPING] = Value::Float(0.05);
        list[P_INTEGRATE_ON] = Value::Bool(true);
        list[P_SUBSTEPS] = Value::Int(64);
        list[P_COLLIDE_ON] = Value::Bool(true);
        list[P_FLOOR] = Value::Float(0.0);
        list[P_RESTITUTION] = Value::Float(0.1);
        list[P_FRICTION] = Value::Float(0.5);
        list[P_CACHE] = Value::Text(String::new());
        list[P_RESUME] = Value::Bool(false);
        list[P_WRITE] = Value::Bool(false);
        list[P_FRAME] = Value::Int(1);
        Values(list)
    }

    fn network() -> Network {
        Network::from_values(&known_values())
    }

    /// A one unit box with its top slab in a point group called `pin`.
    fn pinned_box() -> Geometry {
        let mut geometry = crate::geometry::box_mesh(Vec3::splat(1.0), 3);
        let members: Vec<u32> = geometry
            .positions
            .iter()
            .enumerate()
            .filter(|(_, position)| position.y > 0.49)
            .map(|(index, _)| index as u32)
            .collect();
        geometry.groups.points.insert("pin".to_string(), members);
        geometry
    }

    #[test]
    fn a_box_makes_tetrahedra_with_mass_and_volume() {
        let surface = crate::geometry::box_mesh(Vec3::splat(1.0), 3);
        let mesh = tetrahedralize(&surface, 4);
        assert!(!mesh.tets.is_empty(), "the box has tetrahedra");
        assert!(mesh.rest.len() > mesh.tets.len() / 6);
        assert!(
            (mesh.volume - 1.0).abs() < 0.25,
            "a one unit box is about one unit of volume, got {}",
            mesh.volume
        );
        assert!(
            mesh.min_edge > 0.0 && mesh.min_edge < 1.0,
            "{}",
            mesh.min_edge
        );
        let body = network().new_body("fem1".to_string(), surface);
        assert_eq!(body.masses.len(), body.node_count());
        let total: f32 = body.masses.iter().sum();
        assert!(
            (total - 1.0).abs() < 0.05,
            "the lumped masses add up to one, got {total}"
        );
    }

    #[test]
    fn a_sphere_fills_inside_its_skin() {
        let surface = crate::geometry::sphere_mesh(0.5, 8);
        let mesh = tetrahedralize(&surface, 5);
        assert!(!mesh.tets.is_empty(), "the sphere has tetrahedra");
        let bounds = surface.bounds();
        assert!(
            mesh.rest.iter().all(|node| {
                node.x >= bounds.min.x - 1e-3
                    && node.y >= bounds.min.y - 1e-3
                    && node.z >= bounds.min.z - 1e-3
                    && node.x <= bounds.max.x + 1e-3
                    && node.y <= bounds.max.y + 1e-3
                    && node.z <= bounds.max.z + 1e-3
            }),
            "every node stays inside the bounds of the sphere"
        );
        let inner = mesh.rest.iter().filter(|node| node.length() < 0.25).count();
        assert!(inner > 0, "the mesh fills the centre of the sphere");
        assert!(
            mesh.volume > 0.5 && mesh.volume <= 1.0,
            "a radius half sphere at resolution five measures {}",
            mesh.volume
        );
        // A finer lattice hugs the sphere better, so its volume shrinks.
        let coarse = tetrahedralize(&surface, 3).volume;
        let fine = tetrahedralize(&surface, 8).volume;
        assert!(
            fine < coarse,
            "a finer mesh is closer to the sphere, {fine} against {coarse}"
        );
    }

    #[test]
    fn every_surface_point_has_barycentric_weights() {
        let surface = crate::geometry::sphere_mesh(0.6, 6);
        let mesh = tetrahedralize(&surface, 4);
        assert_eq!(mesh.embed_tet.len(), surface.point_count());
        for weights in &mesh.embed_weights {
            let total: f32 = weights.iter().sum();
            assert!((total - 1.0).abs() < 1e-3, "weights add up, got {total}");
            assert!(
                weights.iter().all(|weight| *weight >= 0.0),
                "no negative weight"
            );
        }
        let body = network().new_body("fem1".to_string(), surface.clone());
        let moved = body.surface_positions();
        assert_eq!(moved.len(), surface.point_count());
        for (place, rest) in moved.iter().zip(&surface.positions) {
            assert!(
                place.distance(*rest) < 1e-3,
                "the rest pose puts the surface back where it was"
            );
        }
    }

    #[test]
    fn a_soft_body_falls_and_settles_on_the_floor() {
        let mut surface = crate::geometry::box_mesh(Vec3::splat(1.0), 3);
        for position in &mut surface.positions {
            position.y += 1.5;
        }
        let cook = cook(&network(), &surface, &[], 96).expect("cook");
        let body = &cook.state.bodies[0];
        let lowest = body
            .positions
            .iter()
            .map(|position| position.y)
            .fold(f32::MAX, f32::min);
        let highest = body
            .positions
            .iter()
            .map(|position| position.y)
            .fold(f32::MIN, f32::max);
        assert!(lowest >= -1e-3, "nothing sinks through the floor: {lowest}");
        assert!(
            highest < 3.0 && highest > 0.4,
            "the body settles on the floor, top at {highest}"
        );
        assert!(
            body.mean_speed() < 0.5,
            "the body comes to rest, mean speed {}",
            body.mean_speed()
        );
        assert!(
            body.positions.iter().all(|position| position.is_finite()),
            "every node stays finite"
        );
    }

    #[test]
    fn a_pinned_body_stays_put() {
        let mut values = known_values();
        values.0[P_PIN_ON] = Value::Bool(true);
        let mut network = Network::from_values(&values);
        network.colliders.clear();
        let surface = pinned_box();
        let cook = cook(&network, &surface, &[], 48).expect("cook");
        let body = &cook.state.bodies[0];
        assert!(body.pinned_count() > 0, "the group pinned some nodes");
        for (index, pinned) in body.pinned.iter().enumerate() {
            if *pinned {
                assert_eq!(
                    body.positions[index], body.rest[index],
                    "node {index} moved"
                );
                assert_eq!(body.velocities[index], Vec3::ZERO, "node {index} moved");
            }
        }
        let highest = body
            .positions
            .iter()
            .map(|position| position.y)
            .fold(f32::MIN, f32::max);
        assert!(
            highest > 0.4,
            "the body hangs from its pins, top at {highest}"
        );
    }

    #[test]
    fn a_resumed_cook_matches_a_fresh_one_bit_for_bit() {
        let surface = pinned_box();
        let fresh = cook(&network(), &surface, &[], 40).expect("fresh");
        let mut writer = network();
        writer.cache = std::env::temp_dir()
            .join(format!("stream-fem-resume-{}", std::process::id()))
            .to_string_lossy()
            .to_string();
        let _ = std::fs::remove_dir_all(&writer.cache);
        writer.write = true;
        cook(&writer, &surface, &[], 20).expect("first half");
        let mut reader = network();
        reader.cache = writer.cache.clone();
        reader.resume = true;
        let resumed = cook(&reader, &surface, &[], 40).expect("resume");
        assert_eq!(resumed.resumed_from, Some(20));
        assert_eq!(resumed.stepped, 20);
        let fresh_text = serde_json::to_string(&fresh.state).expect("fresh json");
        let resumed_text = serde_json::to_string(&resumed.state).expect("resumed json");
        assert_eq!(fresh_text, resumed_text, "the resumed state differs");
        let _ = std::fs::remove_dir_all(&writer.cache);
    }

    #[test]
    fn a_stiffer_body_needs_more_substeps() {
        let mut values = known_values();
        values.0[P_STIFFNESS] = Value::Float(10.0);
        let soft = Network::from_values(&values);
        values.0[P_STIFFNESS] = Value::Float(1000.0);
        let stiff = Network::from_values(&values);
        let body = soft.new_body("fem1".to_string(), pinned_box());
        let soft_steps = soft.stable_substeps(&body);
        let stiff_steps = stiff.stable_substeps(&body);
        assert!(
            stiff_steps > soft_steps,
            "stiff {stiff_steps} must exceed soft {soft_steps}"
        );
    }

    #[test]
    fn a_very_stiff_body_stays_finite() {
        let mut values = known_values();
        values.0[P_STIFFNESS] = Value::Float(5000.0);
        let network = Network::from_values(&values);
        let cook = cook(&network, &pinned_box(), &[], 24).expect("cook");
        let body = &cook.state.bodies[0];
        assert!(
            body.positions.iter().all(|position| position.is_finite()),
            "a stiff body stays finite"
        );
        assert!(
            body.max_displacement() < 10.0,
            "a stiff body does not fly apart, displaced {}",
            body.max_displacement()
        );
    }

    #[test]
    fn a_collider_pushes_the_body_out() {
        let mut values = known_values();
        values.0[P_PIN_ON] = Value::Bool(false);
        let network = Network::from_values(&values);
        let mut surface = crate::geometry::box_mesh(Vec3::splat(0.6), 3);
        for position in &mut surface.positions {
            position.y += 1.0;
        }
        let collider = Collider {
            center: Vec3::new(0.0, 0.5, 0.0),
            radius: 0.0,
            extent: Some(Vec3::new(1.0, 0.25, 1.0)),
        };
        let cook = cook(&network, &surface, &[collider], 48).expect("cook");
        let body = &cook.state.bodies[0];
        let trapped: Vec<Vec3> = body
            .positions
            .iter()
            .copied()
            .filter(|position| {
                let offset = (*position - collider.center).abs();
                offset.x < 1.0 - 1e-3 && offset.y < 0.25 - 1e-3 && offset.z < 1.0 - 1e-3
            })
            .collect();
        assert!(
            trapped.is_empty(),
            "no node rests inside the box collider, {} inside, first at {:?}",
            trapped.len(),
            trapped.first()
        );
    }

    #[test]
    fn the_sop_bridge_writes_a_normal_for_every_vertex() {
        let surface = crate::geometry::box_mesh(Vec3::splat(1.0), 3);
        let cook = cook(&network(), &surface, &[], 2).expect("cook");
        let geometry = state_to_geometry(&cook.state);
        assert_eq!(geometry.point_count(), surface.point_count());
        assert_eq!(geometry.tri_count(), surface.tri_count());
        assert_eq!(geometry.normals.len(), geometry.point_count());
        for name in ["fem_id", "fem_pin", "fem_speed"] {
            assert_eq!(
                geometry.attributes.floats[name].len(),
                geometry.point_count()
            );
        }
        assert_eq!(
            geometry.attributes.vectors["v"].len(),
            geometry.point_count()
        );
        assert_eq!(
            geometry.detail_attributes.floats["fem_tets"][0],
            cook.state.tet_count() as f32
        );
        assert!(
            geometry
                .positions
                .iter()
                .all(|position| position.is_finite())
        );
    }

    #[test]
    fn the_cache_writes_one_file_per_frame() {
        let mut writer = network();
        let directory = std::env::temp_dir()
            .join(format!("stream-fem-cache-{}", std::process::id()))
            .to_string_lossy()
            .to_string();
        let _ = std::fs::remove_dir_all(&directory);
        writer.cache = directory.clone();
        writer.write = true;
        let cook = cook(&writer, &pinned_box(), &[], 5).expect("cook");
        assert_eq!(cook.stepped, 5);
        let files = std::fs::read_dir(&directory)
            .map(|entries| entries.filter_map(|entry| entry.ok()).count())
            .unwrap_or(0);
        assert_eq!(files, 6, "frame 0 and five frames are on disk");
        assert!(state_path(&directory, 3).exists());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_missing_group_pins_nothing_and_still_cooks() {
        let mut values = known_values();
        values.0[P_PIN_ON] = Value::Bool(true);
        values.0[P_PIN_GROUP] = Value::Text("nothing".to_string());
        let network = Network::from_values(&values);
        let cook = cook(
            &network,
            &crate::geometry::box_mesh(Vec3::splat(1.0), 2),
            &[],
            3,
        )
        .expect("cook");
        assert_eq!(cook.state.bodies[0].pinned_count(), 0);
    }
}
