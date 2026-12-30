//! A DOP network: solver objects with their own state, an ordered chain of
//! microsolvers, per-frame state files that resume, and a bridge to SOPs.
//!
//! The network is one SOP node with two inputs. Input 0 supplies the objects
//! and input 1 supplies static colliders. Objects keep a transform, a mass, a
//! velocity and a lifetime; a chain of microsolvers acts on them in a fixed
//! order every frame. The whole state of a frame is written to one JSON file,
//! so a later cook reads it back and continues from there.
//!
//! `crate::sim::RippleField` and `crate::sop_labs::WireCable` are the same
//! solvers the Ripple and Wire SOPs use; here they are stepped one frame at a
//! time and their state lives in the object geometry.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use glam::{EulerRot, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::geometry::Geometry;
use crate::nodes::{Value, Values};
use crate::sim::RippleField;
use crate::sop_labs::WireCable;
use crate::vex::{self, RunMode};

thread_local! {
    static LAST_STATE: RefCell<Option<DopState>> = const { RefCell::new(None) };
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static LAST_VEX_ERROR: RefCell<Option<(i32, String)>> = const { RefCell::new(None) };
}

/// The state of the most recent DOP cook, for the DOP Network pane.
pub fn last_state() -> Option<DopState> {
    LAST_STATE.with(|state| state.borrow().clone())
}

pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

pub fn clear_last_error() {
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
}

/// The last VEX microsolver error, with the step it happened on.
pub fn last_vex_error() -> Option<(i32, String)> {
    LAST_VEX_ERROR.with(|error| error.borrow().clone())
}

fn clear_vex_error() {
    LAST_VEX_ERROR.with(|error| *error.borrow_mut() = None);
}

fn record_vex_error(step: i32, message: &str) {
    LAST_VEX_ERROR.with(|slot| *slot.borrow_mut() = Some((step, message.to_string())));
}

fn record_error(message: &str) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
}

// ---- objects and state --------------------------------------------------------

/// What a solver object is. The kind decides which microsolvers act on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ObjectKind {
    Rigid,
    Wire,
    Ripple,
    Static,
}

impl ObjectKind {
    pub fn label(self) -> &'static str {
        match self {
            ObjectKind::Rigid => "Rigid",
            ObjectKind::Wire => "Wire",
            ObjectKind::Ripple => "Ripple",
            ObjectKind::Static => "Static",
        }
    }

    pub fn from_index(index: usize) -> Self {
        match index {
            1 => ObjectKind::Wire,
            2 => ObjectKind::Ripple,
            3 => ObjectKind::Static,
            _ => ObjectKind::Rigid,
        }
    }
}

/// One solver object. The geometry is local to `position` and `rotation`; a
/// wire or ripple object simulates in world space and keeps both at zero.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DopObject {
    pub id: u32,
    pub name: String,
    pub kind: ObjectKind,
    pub position: Vec3,
    pub rotation: Vec3,
    pub velocity: Vec3,
    pub angular_velocity: Vec3,
    /// Extra force for the rigid body solver, cleared when it is applied.
    #[serde(default)]
    pub force: Vec3,
    pub mass: f32,
    /// Seconds left before the object is removed; `None` never expires.
    pub lifetime: Option<f32>,
    pub radius: f32,
    pub geometry: Geometry,
}

impl DopObject {
    /// Apply the object transform to one local point.
    pub fn to_world(&self, point: Vec3) -> Vec3 {
        self.rotation_matrix() * point + self.position
    }

    pub fn rotation_matrix(&self) -> Quat {
        Quat::from_euler(
            EulerRot::XYZ,
            self.rotation.x,
            self.rotation.y,
            self.rotation.z,
        )
    }
}

/// The whole simulation state of one frame.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DopState {
    pub frame: i32,
    pub next_id: u32,
    pub objects: Vec<DopObject>,
}

impl DopState {
    pub fn empty() -> Self {
        Self {
            frame: 0,
            next_id: 1,
            objects: Vec::new(),
        }
    }
}

// ---- microsolvers -------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct SpawnSettings {
    pub frame: i32,
    pub count: u32,
    pub position: Vec3,
    pub radius: f32,
    pub mass: f32,
    pub velocity: Vec3,
    pub lifetime: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindSettings {
    pub force: Vec3,
    pub drag: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RippleSettings {
    pub resolution: i32,
    pub size: f32,
    pub speed: f32,
    pub damping: f32,
    pub amplitude: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WireSettings {
    pub segments: u32,
    pub stiffness: f32,
    pub elasticity: f32,
    pub plasticity: f32,
    pub iterations: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RigidSettings {
    pub restitution: f32,
    pub friction: f32,
    pub floor: f32,
    pub iterations: u32,
}

/// What a VEX microsolver runs over. DOP objects hold points and primitives;
/// there are no volume fields yet, so a volume run reports an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VexDomain {
    Points,
    Primitives,
    Volumes,
}

impl VexDomain {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => VexDomain::Primitives,
            2 => VexDomain::Volumes,
            _ => VexDomain::Points,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VexDomain::Points => "Points",
            VexDomain::Primitives => "Primitives",
            VexDomain::Volumes => "Volumes",
        }
    }
}

/// Which objects a DOP microsolver acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DopGroup {
    All,
    Rigid,
    Wire,
    Ripple,
    Static,
}

impl DopGroup {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => DopGroup::Rigid,
            2 => DopGroup::Wire,
            3 => DopGroup::Ripple,
            4 => DopGroup::Static,
            _ => DopGroup::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DopGroup::All => "All",
            DopGroup::Rigid => "Rigid",
            DopGroup::Wire => "Wire",
            DopGroup::Ripple => "Ripple",
            DopGroup::Static => "Static",
        }
    }

    pub fn accepts(self, kind: ObjectKind) -> bool {
        match self {
            DopGroup::All => true,
            DopGroup::Rigid => kind == ObjectKind::Rigid,
            DopGroup::Wire => kind == ObjectKind::Wire,
            DopGroup::Ripple => kind == ObjectKind::Ripple,
            DopGroup::Static => kind == ObjectKind::Static,
        }
    }
}

/// A VEX microsolver: runs one snippet each step over the selected objects.
#[derive(Clone, Debug, PartialEq)]
pub struct VexSettings {
    pub code: String,
    pub run_over: VexDomain,
    pub group: DopGroup,
}

/// One step in the chain. The chain runs in the order the solvers are listed,
/// and the DOP pane shows the same order.
#[derive(Clone, Debug, PartialEq)]
pub enum MicroSolver {
    Spawn(SpawnSettings),
    Gravity(Vec3),
    Wind(WindSettings),
    Ripple(RippleSettings),
    Wire(WireSettings),
    Rigid(RigidSettings),
    Vex(VexSettings),
    Lifetime(f32),
}

impl MicroSolver {
    pub fn name(&self) -> &'static str {
        match self {
            MicroSolver::Spawn(_) => "Spawn",
            MicroSolver::Gravity(_) => "Gravity",
            MicroSolver::Wind(_) => "Wind",
            MicroSolver::Ripple(_) => "Ripple",
            MicroSolver::Wire(_) => "Wire",
            MicroSolver::Rigid(_) => "Rigid Body",
            MicroSolver::Vex(_) => "VEX Microsolver",
            MicroSolver::Lifetime(_) => "Lifetime",
        }
    }

    /// The stable lookup name. It differs from `name()` only where the pane
    /// shows a friendlier label.
    pub fn tag(&self) -> &'static str {
        match self {
            MicroSolver::Spawn(_) => "Spawn",
            MicroSolver::Gravity(_) => "Gravity",
            MicroSolver::Wind(_) => "Wind",
            MicroSolver::Ripple(_) => "Ripple",
            MicroSolver::Wire(_) => "Wire",
            MicroSolver::Rigid(_) => "Rigid",
            MicroSolver::Vex(_) => "Vex",
            MicroSolver::Lifetime(_) => "Lifetime",
        }
    }

    /// The node parameters this microsolver owns, in sheet order.
    pub fn params(&self) -> &'static [usize] {
        match self {
            MicroSolver::Spawn(_) => &SPAWN_PARAMS,
            MicroSolver::Gravity(_) => &GRAVITY_PARAMS,
            MicroSolver::Wind(_) => &WIND_PARAMS,
            MicroSolver::Ripple(_) => &RIPPLE_PARAMS,
            MicroSolver::Wire(_) => &WIRE_PARAMS,
            MicroSolver::Rigid(_) => &RIGID_PARAMS,
            MicroSolver::Vex(_) => &VEX_PARAMS,
            MicroSolver::Lifetime(_) => &LIFETIME_PARAMS,
        }
    }
}

// Parameter indices of the DOP Network node. The order is the sheet order and
// the order the pane groups them in.
pub const P_OBJECTS: usize = 1;
pub const P_MASS: usize = 2;
pub const P_LIFETIME: usize = 3;
pub const P_RADIUS: usize = 4;
pub const P_FPS: usize = 5;
pub const P_GRAVITY_ON: usize = 6;
pub const P_GRAVITY: usize = 7;
pub const P_WIND_ON: usize = 8;
pub const P_WIND: usize = 9;
pub const P_DRAG: usize = 10;
pub const P_RIPPLE_ON: usize = 11;
pub const P_RIPPLE_SPEED: usize = 12;
pub const P_RIPPLE_DAMPING: usize = 13;
pub const P_RIPPLE_AMPLITUDE: usize = 14;
pub const P_RIPPLE_RESOLUTION: usize = 15;
pub const P_RIPPLE_SIZE: usize = 16;
pub const P_WIRE_ON: usize = 17;
pub const P_WIRE_SEGMENTS: usize = 18;
pub const P_WIRE_STIFFNESS: usize = 19;
pub const P_WIRE_ELASTICITY: usize = 20;
pub const P_WIRE_PLASTICITY: usize = 21;
pub const P_WIRE_ITERATIONS: usize = 22;
pub const P_RIGID_ON: usize = 23;
pub const P_RESTITUTION: usize = 24;
pub const P_FRICTION: usize = 25;
pub const P_FLOOR: usize = 26;
pub const P_ITERATIONS: usize = 27;
pub const P_SPAWN_ON: usize = 28;
pub const P_SPAWN_FRAME: usize = 29;
pub const P_SPAWN_COUNT: usize = 30;
pub const P_SPAWN_POSITION: usize = 31;
pub const P_SPAWN_RADIUS: usize = 32;
pub const P_SPAWN_MASS: usize = 33;
pub const P_SPAWN_LIFETIME: usize = 34;
pub const P_LIFETIME_ON: usize = 35;
pub const P_LIFETIME_RATE: usize = 36;
pub const P_CACHE: usize = 37;
pub const P_RESUME: usize = 38;
pub const P_WRITE: usize = 39;
pub const P_FRAME: usize = 40;
pub const P_VEX_ON: usize = 41;
pub const P_VEX_CODE: usize = 42;
pub const P_VEX_RUN: usize = 43;
pub const P_VEX_GROUP: usize = 44;

pub const VEX_PARAMS: [usize; 4] = [P_VEX_ON, P_VEX_CODE, P_VEX_RUN, P_VEX_GROUP];
pub const GRAVITY_PARAMS: [usize; 2] = [P_GRAVITY_ON, P_GRAVITY];
pub const WIND_PARAMS: [usize; 3] = [P_WIND_ON, P_WIND, P_DRAG];
pub const RIPPLE_PARAMS: [usize; 6] = [
    P_RIPPLE_ON,
    P_RIPPLE_SPEED,
    P_RIPPLE_DAMPING,
    P_RIPPLE_AMPLITUDE,
    P_RIPPLE_RESOLUTION,
    P_RIPPLE_SIZE,
];
pub const WIRE_PARAMS: [usize; 6] = [
    P_WIRE_ON,
    P_WIRE_SEGMENTS,
    P_WIRE_STIFFNESS,
    P_WIRE_ELASTICITY,
    P_WIRE_PLASTICITY,
    P_WIRE_ITERATIONS,
];
pub const RIGID_PARAMS: [usize; 5] = [P_RIGID_ON, P_RESTITUTION, P_FRICTION, P_FLOOR, P_ITERATIONS];
pub const SPAWN_PARAMS: [usize; 7] = [
    P_SPAWN_ON,
    P_SPAWN_FRAME,
    P_SPAWN_COUNT,
    P_SPAWN_POSITION,
    P_SPAWN_RADIUS,
    P_SPAWN_MASS,
    P_SPAWN_LIFETIME,
];
pub const LIFETIME_PARAMS: [usize; 2] = [P_LIFETIME_ON, P_LIFETIME_RATE];

/// The point and primitive attributes a VEX microsolver injects from the solver
/// state. They are read by the snippet and copied back to the object after it.
const VEX_STATE_ATTRS: [&str; 6] = ["v", "force", "w", "orient", "mass", "dop_id"];

// ---- collisions ---------------------------------------------------------------

/// A static collider: a sphere, or a box when it has an extent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Collider {
    pub center: Vec3,
    pub radius: f32,
    /// Half extents of a box collider; `None` is a sphere.
    pub extent: Option<Vec3>,
}

impl Collider {
    /// Push a sphere out of the collider and reflect its velocity.
    pub fn resolve(
        &self,
        position: Vec3,
        velocity: Vec3,
        radius: f32,
        restitution: f32,
        friction: f32,
    ) -> (Vec3, Vec3, bool) {
        match self.extent {
            Some(extent) => {
                let half = Vec3::new(
                    extent.x.abs().max(1e-4),
                    extent.y.abs().max(1e-4),
                    extent.z.abs().max(1e-4),
                );
                let offset = position - self.center;
                let closest = Vec3::new(
                    offset.x.clamp(-half.x, half.x),
                    offset.y.clamp(-half.y, half.y),
                    offset.z.clamp(-half.z, half.z),
                );
                let delta = offset - closest;
                let distance = delta.length();
                // A point exactly on the surface, or a point inside a box with
                // no radius of its own, still needs the surface push below.
                if distance > radius {
                    return (position, velocity, false);
                }
                if distance <= 1e-6 {
                    // Deep inside the box: leave through the nearest face, so
                    // the body never stays inside a thick collider.
                    let gaps = half - Vec3::new(offset.x.abs(), offset.y.abs(), offset.z.abs());
                    let axis = if gaps.x <= gaps.y && gaps.x <= gaps.z {
                        0
                    } else if gaps.y <= gaps.z {
                        1
                    } else {
                        2
                    };
                    let sign = if offset[axis] < 0.0 { -1.0 } else { 1.0 };
                    let mut normal = Vec3::ZERO;
                    normal[axis] = sign;
                    let mut surface = self.center + offset;
                    surface[axis] = sign * (half[axis] + radius);
                    return (
                        surface,
                        bounce_away(velocity, normal, restitution, friction),
                        true,
                    );
                }
                let normal = delta / distance;
                let surface = self.center + closest + normal * radius;
                (
                    surface,
                    bounce_away(velocity, normal, restitution, friction),
                    true,
                )
            }
            None => {
                let direct = self.center.distance(position);
                if direct < 1e-6 {
                    return (self.center + Vec3::Y * self.radius, velocity, true);
                }
                let normal = (position - self.center) / direct;
                if direct >= self.radius + radius {
                    return (position, velocity, false);
                }
                let surface = self.center + normal * (self.radius + radius);
                (
                    surface,
                    bounce_away(velocity, normal, restitution, friction),
                    true,
                )
            }
        }
    }
}

/// Reflect the inward part of a velocity and damp the tangential part.
fn bounce_away(velocity: Vec3, normal: Vec3, restitution: f32, friction: f32) -> Vec3 {
    let inward = velocity.dot(normal);
    let mut out = velocity;
    if inward < 0.0 {
        out -= normal * (inward * (1.0 + restitution));
        let tangent = out - normal * out.dot(normal);
        out -= tangent * friction.clamp(0.0, 1.0);
    }
    out
}

/// Read the collider points of input 1. A point is a sphere with `radius` or
/// `pscale` (0.25 by default), or a box when it carries an `extent` vector.
pub fn colliders_from_geometry(geometry: Option<&Geometry>) -> Vec<Collider> {
    let Some(geometry) = geometry else {
        return Vec::new();
    };
    geometry
        .positions
        .iter()
        .enumerate()
        .map(|(index, position)| {
            let radius = geometry
                .attributes
                .floats
                .get("radius")
                .and_then(|values| values.get(index))
                .copied()
                .or_else(|| geometry.pscale.get(index).copied())
                .unwrap_or(0.25);
            let extent = geometry
                .attributes
                .vectors
                .get("extent")
                .and_then(|values| values.get(index))
                .copied()
                .filter(|extent| extent.length_squared() > 1e-8);
            Collider {
                center: *position,
                radius,
                extent,
            }
        })
        .collect()
}

// ---- the network --------------------------------------------------------------

/// One DOP network: the object settings, the microsolver chain and the cache.
#[derive(Clone, Debug)]
pub struct Network {
    pub name: String,
    pub kind: ObjectKind,
    pub mass: f32,
    pub lifetime: Option<f32>,
    pub radius: f32,
    pub fps: f32,
    pub cache: String,
    pub resume: bool,
    pub write: bool,
    pub solvers: Vec<MicroSolver>,
    pub colliders: Vec<Collider>,
}

fn vector(values: &Values, index: usize) -> Vec3 {
    match values.0.get(index) {
        Some(Value::Vec3(value)) | Some(Value::Color(value)) => *value,
        _ => Vec3::ZERO,
    }
}

fn optional_seconds(value: f32) -> Option<f32> {
    (value > 0.0).then_some(value)
}

impl Network {
    pub fn from_values(values: &Values) -> Self {
        let mut solvers = Vec::new();
        if values.bv(P_SPAWN_ON) {
            solvers.push(MicroSolver::Spawn(SpawnSettings {
                frame: values.iv(P_SPAWN_FRAME).max(1),
                count: values.iv(P_SPAWN_COUNT).clamp(1, 64) as u32,
                position: vector(values, P_SPAWN_POSITION),
                radius: values.f(P_SPAWN_RADIUS).max(0.01),
                mass: values.f(P_SPAWN_MASS).max(0.001),
                velocity: Vec3::ZERO,
                lifetime: optional_seconds(values.f(P_SPAWN_LIFETIME)),
            }));
        }
        if values.bv(P_GRAVITY_ON) {
            solvers.push(MicroSolver::Gravity(vector(values, P_GRAVITY)));
        }
        if values.bv(P_WIND_ON) {
            solvers.push(MicroSolver::Wind(WindSettings {
                force: vector(values, P_WIND),
                drag: values.f(P_DRAG).max(0.0),
            }));
        }
        if values.bv(P_RIPPLE_ON) {
            solvers.push(MicroSolver::Ripple(RippleSettings {
                resolution: values.iv(P_RIPPLE_RESOLUTION).clamp(16, 256),
                size: values.f(P_RIPPLE_SIZE).clamp(0.5, 20.0),
                speed: values.f(P_RIPPLE_SPEED).clamp(0.1, 30.0),
                damping: values.f(P_RIPPLE_DAMPING).clamp(0.8, 1.0),
                amplitude: values.f(P_RIPPLE_AMPLITUDE).clamp(0.0, 10.0),
            }));
        }
        if values.bv(P_WIRE_ON) {
            solvers.push(MicroSolver::Wire(WireSettings {
                segments: values.iv(P_WIRE_SEGMENTS).clamp(2, 256) as u32,
                stiffness: values.f(P_WIRE_STIFFNESS).clamp(0.0, 1.0),
                elasticity: values.f(P_WIRE_ELASTICITY).clamp(0.0, 1.0),
                plasticity: values.f(P_WIRE_PLASTICITY).clamp(0.0, 1.0),
                iterations: values.iv(P_WIRE_ITERATIONS).clamp(1, 32) as u32,
            }));
        }
        if values.bv(P_RIGID_ON) {
            solvers.push(MicroSolver::Rigid(RigidSettings {
                restitution: values.f(P_RESTITUTION).clamp(0.0, 0.95),
                friction: values.f(P_FRICTION).clamp(0.0, 1.0),
                floor: values.f(P_FLOOR),
                iterations: values.iv(P_ITERATIONS).clamp(1, 32) as u32,
            }));
        }
        if values.bv(P_VEX_ON) {
            solvers.push(MicroSolver::Vex(VexSettings {
                code: values.string(P_VEX_CODE).to_string(),
                run_over: VexDomain::from_index(values.iv(P_VEX_RUN).max(0) as usize),
                group: DopGroup::from_index(values.iv(P_VEX_GROUP).max(0) as usize),
            }));
        }
        if values.bv(P_LIFETIME_ON) {
            solvers.push(MicroSolver::Lifetime(values.f(P_LIFETIME_RATE).max(0.0)));
        }
        Self {
            name: values.string(0).to_string(),
            kind: ObjectKind::from_index(values.iv(P_OBJECTS).max(0) as usize),
            mass: values.f(P_MASS).max(0.001),
            lifetime: optional_seconds(values.f(P_LIFETIME)),
            radius: values.f(P_RADIUS).max(0.0),
            fps: values.f(P_FPS).clamp(1.0, 240.0),
            cache: values.string(P_CACHE).to_string(),
            resume: values.bv(P_RESUME),
            write: values.bv(P_WRITE),
            solvers,
            colliders: Vec::new(),
        }
    }

    pub fn solver(&self, name: &'static str) -> Option<&MicroSolver> {
        self.solvers.iter().find(|solver| solver.tag() == name)
    }

    pub fn gravity(&self) -> Vec3 {
        match self.solver("Gravity") {
            Some(MicroSolver::Gravity(force)) => *force,
            _ => Vec3::ZERO,
        }
    }

    pub fn dt(&self) -> f32 {
        1.0 / self.fps.max(1.0)
    }

    /// Build the starting state: one object per input geometry, plus none.
    pub fn initial_state(&self, objects: &[Geometry]) -> DopState {
        let mut state = DopState::empty();
        for (index, geometry) in objects.iter().enumerate() {
            if geometry.point_count() == 0 {
                continue;
            }
            let name = format!("{}{}", self.name, index + 1);
            let mut object = self.new_object(name, geometry.clone());
            object.id = state.next_id;
            state.next_id += 1;
            state.objects.push(object);
        }
        state
    }

    fn new_object(&self, name: String, geometry: Geometry) -> DopObject {
        match self.kind {
            ObjectKind::Rigid | ObjectKind::Static => {
                let mut local = geometry;
                let centroid = if local.positions.is_empty() {
                    Vec3::ZERO
                } else {
                    local.positions.iter().copied().sum::<Vec3>() / local.positions.len() as f32
                };
                for position in &mut local.positions {
                    *position -= centroid;
                }
                let radius = if self.radius > 0.0 {
                    self.radius
                } else {
                    local
                        .positions
                        .iter()
                        .map(|position| position.length())
                        .fold(0.05, f32::max)
                };
                DopObject {
                    id: 0,
                    name,
                    kind: self.kind,
                    position: centroid,
                    rotation: Vec3::ZERO,
                    velocity: Vec3::ZERO,
                    angular_velocity: Vec3::ZERO,
                    force: Vec3::ZERO,
                    mass: if self.kind == ObjectKind::Static {
                        0.0
                    } else {
                        self.mass
                    },
                    lifetime: self.lifetime,
                    radius,
                    geometry: local,
                }
            }
            ObjectKind::Wire => {
                let settings = match self.solver("Wire") {
                    Some(MicroSolver::Wire(settings)) => settings.clone(),
                    _ => WireSettings {
                        segments: 16,
                        stiffness: 0.8,
                        elasticity: 0.8,
                        plasticity: 0.0,
                        iterations: 8,
                    },
                };
                let cable = WireCable::resampled(
                    &geometry.positions,
                    settings.segments as usize,
                    true,
                    true,
                );
                DopObject {
                    id: 0,
                    name,
                    kind: ObjectKind::Wire,
                    position: Vec3::ZERO,
                    rotation: Vec3::ZERO,
                    velocity: Vec3::ZERO,
                    angular_velocity: Vec3::ZERO,
                    force: Vec3::ZERO,
                    mass: self.mass,
                    lifetime: self.lifetime,
                    radius: 0.0,
                    geometry: wire_geometry(&cable),
                }
            }
            ObjectKind::Ripple => {
                let settings = match self.solver("Ripple") {
                    Some(MicroSolver::Ripple(settings)) => settings.clone(),
                    _ => RippleSettings {
                        resolution: 64,
                        size: 4.0,
                        speed: 4.0,
                        damping: 0.985,
                        amplitude: 1.0,
                    },
                };
                let field = RippleField::new(
                    settings.resolution as usize,
                    settings.size,
                    settings.speed,
                    settings.damping,
                    0.25,
                    settings.amplitude,
                );
                DopObject {
                    id: 0,
                    name,
                    kind: ObjectKind::Ripple,
                    position: Vec3::ZERO,
                    rotation: Vec3::ZERO,
                    velocity: Vec3::ZERO,
                    angular_velocity: Vec3::ZERO,
                    force: Vec3::ZERO,
                    mass: self.mass,
                    lifetime: self.lifetime,
                    radius: 0.0,
                    geometry: ripple_geometry(&field),
                }
            }
        }
    }

    /// Advance the state by one frame. The chain order is creation, forces,
    /// the object solvers, then lifetime, and each solver only acts on the
    /// object kinds it owns.
    pub fn step(&self, state: &mut DopState, frame: i32, sources: &[Vec2]) {
        let dt = self.dt();
        for solver in &self.solvers {
            if let MicroSolver::Spawn(spawn) = solver {
                if frame == spawn.frame {
                    for index in 0..spawn.count {
                        let angle = index as f32 / spawn.count as f32 * std::f32::consts::TAU;
                        let offset = Vec3::new(angle.cos(), 0.0, angle.sin()) * spawn.radius * 0.75;
                        let mut object = self.new_object(
                            format!("{}_spawn{}", self.name, index + 1),
                            ball(spawn.radius),
                        );
                        object.id = state.next_id;
                        state.next_id += 1;
                        object.position = spawn.position + offset;
                        object.velocity = spawn.velocity;
                        object.mass = spawn.mass;
                        object.lifetime = spawn.lifetime;
                        state.objects.push(object);
                    }
                }
            }
        }
        self.apply_forces(state, dt);
        self.step_ripple(state, dt, sources);
        self.step_wire(state, dt);
        self.step_rigid(state, dt, frame);
        self.step_vex(state, frame);
        self.apply_lifetime(state, dt);
        state.frame = frame;
    }

    fn apply_forces(&self, state: &mut DopState, dt: f32) {
        let gravity = self.gravity();
        let wind = match self.solver("Wind") {
            Some(MicroSolver::Wind(settings)) => Some(settings.clone()),
            _ => None,
        };
        if gravity.length_squared() == 0.0 && wind.is_none() {
            return;
        }
        for object in &mut state.objects {
            if object.kind != ObjectKind::Rigid || object.mass <= 0.0 {
                continue;
            }
            if let Some(wind) = &wind {
                object.velocity += wind.force * dt;
                if wind.drag > 0.0 {
                    object.velocity *= (1.0 - wind.drag * dt).clamp(0.0, 1.0);
                }
            }
            object.velocity += gravity * dt;
        }
    }

    fn step_ripple(&self, state: &mut DopState, dt: f32, sources: &[Vec2]) {
        let settings = match self.solver("Ripple") {
            Some(MicroSolver::Ripple(settings)) => settings.clone(),
            _ => return,
        };
        for object in &mut state.objects {
            if object.kind != ObjectKind::Ripple {
                continue;
            }
            let resolution = object
                .geometry
                .detail_attributes
                .floats
                .get("dop_resolution")
                .and_then(|values| values.first())
                .copied()
                .unwrap_or(settings.resolution as f32) as usize;
            let size = object
                .geometry
                .detail_attributes
                .floats
                .get("dop_size")
                .and_then(|values| values.first())
                .copied()
                .unwrap_or(settings.size);
            let height = object
                .geometry
                .attributes
                .floats
                .get("ripple")
                .cloned()
                .unwrap_or_default();
            let velocity = object
                .geometry
                .attributes
                .floats
                .get("wave_velocity")
                .cloned()
                .unwrap_or_default();
            let mut field = RippleField::new(
                resolution,
                size,
                settings.speed,
                settings.damping,
                0.25,
                settings.amplitude,
            );
            field.restore(&height, &velocity);
            field.advance(dt, sources);
            object.geometry = ripple_geometry(&field);
        }
    }

    fn step_wire(&self, state: &mut DopState, dt: f32) {
        let settings = match self.solver("Wire") {
            Some(MicroSolver::Wire(settings)) => settings.clone(),
            _ => return,
        };
        let gravity = self.gravity().y;
        let colliders: Vec<(Vec3, f32)> = self
            .colliders
            .iter()
            .filter(|collider| collider.extent.is_none())
            .map(|collider| (collider.center, collider.radius.max(0.01)))
            .collect();
        for object in &mut state.objects {
            if object.kind != ObjectKind::Wire {
                continue;
            }
            let previous = object
                .geometry
                .attributes
                .vectors
                .get("dop_prev")
                .cloned()
                .unwrap_or_default();
            let base = object
                .geometry
                .attributes
                .vectors
                .get("dop_base")
                .cloned()
                .unwrap_or_else(|| object.geometry.positions.clone());
            let mut rest = object
                .geometry
                .attributes
                .floats
                .get("wire_rest")
                .cloned()
                .unwrap_or_default();
            if rest.len() > 1 {
                rest.pop();
            }
            let mut cable = WireCable::restore(
                base,
                object.geometry.positions.clone(),
                previous,
                rest,
                true,
                true,
            );
            cable.step(
                dt,
                gravity,
                settings.stiffness * settings.elasticity,
                settings.iterations,
                settings.plasticity,
                0.0,
                Vec3::ZERO,
                &colliders,
            );
            object.geometry = wire_geometry(&cable);
        }
    }

    fn step_rigid(&self, state: &mut DopState, dt: f32, _frame: i32) {
        let settings = match self.solver("Rigid") {
            Some(MicroSolver::Rigid(settings)) => settings.clone(),
            _ => return,
        };
        let restitution = settings.restitution;
        let friction = settings.friction;
        // A rebound slower than two gravity steps can never leave the floor
        // again, so the body rests instead of jittering on it forever.
        let resting_speed = (2.0 * self.gravity().length() * dt).max(0.05);
        for object in &mut state.objects {
            if object.kind != ObjectKind::Rigid || object.mass <= 0.0 {
                continue;
            }
            if object.force.length_squared() > 0.0 {
                object.velocity += object.force / object.mass.max(1e-6) * dt;
                object.force = Vec3::ZERO;
            }
            object.position += object.velocity * dt;
            object.rotation += object.angular_velocity * dt;
            let mut touching = false;
            if object.position.y - object.radius < settings.floor {
                object.position.y = settings.floor + object.radius;
                if object.velocity.y < 0.0 {
                    object.velocity.y = if -object.velocity.y < resting_speed {
                        0.0
                    } else {
                        -object.velocity.y * restitution
                    };
                }
                object.velocity.x *= 1.0 - friction;
                object.velocity.z *= 1.0 - friction;
                // Rolling: a contact turns sliding into spin.
                object.angular_velocity =
                    Vec3::new(object.velocity.z, 0.0, -object.velocity.x) / object.radius.max(1e-4);
                touching = true;
            }
            for collider in &self.colliders {
                let (position, velocity, hit) = collider.resolve(
                    object.position,
                    object.velocity,
                    object.radius,
                    restitution,
                    friction,
                );
                if hit {
                    object.position = position;
                    object.velocity = velocity;
                    touching = true;
                }
            }
            if touching && object.velocity.length() < 0.08 {
                object.velocity = Vec3::ZERO;
                object.angular_velocity = Vec3::ZERO;
            }
        }
        self.resolve_pairs(state, restitution);
    }

    /// Sphere against sphere between rigid objects, split by mass.
    fn resolve_pairs(&self, state: &mut DopState, restitution: f32) {
        let mut bodies: Vec<(usize, Vec3, Vec3, f32, f32)> = state
            .objects
            .iter()
            .enumerate()
            .filter(|(_, object)| object.kind == ObjectKind::Rigid && object.mass > 0.0)
            .map(|(index, object)| {
                (
                    index,
                    object.position,
                    object.velocity,
                    object.mass,
                    object.radius,
                )
            })
            .collect();
        for first in 0..bodies.len() {
            for second in (first + 1)..bodies.len() {
                let (_, first_position, first_velocity, first_mass, first_radius) = bodies[first];
                let (_, second_position, second_velocity, second_mass, second_radius) =
                    bodies[second];
                let delta = second_position - first_position;
                let distance = delta.length();
                let minimum = first_radius + second_radius;
                if distance >= minimum || distance < 1e-6 {
                    continue;
                }
                let normal = delta / distance;
                let overlap = minimum - distance;
                let total = first_mass + second_mass;
                let first_share = second_mass / total;
                let second_share = first_mass / total;
                let mut new_first = first_position - normal * overlap * first_share;
                let mut new_second = second_position + normal * overlap * second_share;
                let mut new_first_velocity = first_velocity;
                let mut new_second_velocity = second_velocity;
                let relative = second_velocity - first_velocity;
                let along = relative.dot(normal);
                if along < 0.0 {
                    let impulse =
                        -(1.0 + restitution) * along / (1.0 / first_mass + 1.0 / second_mass);
                    new_first_velocity -= normal * impulse / first_mass;
                    new_second_velocity += normal * impulse / second_mass;
                }
                new_first.y = new_first.y.max(first_radius);
                new_second.y = new_second.y.max(second_radius);
                bodies[first] = (
                    bodies[first].0,
                    new_first,
                    new_first_velocity,
                    first_mass,
                    first_radius,
                );
                bodies[second] = (
                    bodies[second].0,
                    new_second,
                    new_second_velocity,
                    second_mass,
                    second_radius,
                );
            }
        }
        for (index, position, velocity, _, _) in bodies {
            if let Some(object) = state.objects.get_mut(index) {
                object.position = position;
                object.velocity = velocity;
            }
        }
    }

    /// Run the VEX microsolver once for this step. The snippet runs over every
    /// object accepted by the group filter, in chain order. All edits go to a
    /// copy of the state and are kept only when every object succeeds, so a
    /// compile or runtime error leaves the simulation unchanged.
    fn step_vex(&self, state: &mut DopState, frame: i32) {
        let settings = match self.solver("Vex") {
            Some(MicroSolver::Vex(settings)) => settings.clone(),
            _ => return,
        };
        if settings.code.trim().is_empty() {
            return;
        }
        let volumes = matches!(settings.run_over, VexDomain::Volumes);
        if volumes
            && !state.objects.iter().any(|object| {
                settings.group.accepts(object.kind) && !object.geometry.volumes.is_empty()
            })
            && state
                .objects
                .iter()
                .any(|object| settings.group.accepts(object.kind))
        {
            record_vex_error(frame, "no volume data on the selected objects");
            return;
        }
        let mode = match settings.run_over {
            VexDomain::Points => RunMode::Points,
            VexDomain::Primitives => RunMode::Primitives,
            VexDomain::Volumes => RunMode::Points,
        };
        let mut candidate = state.clone();
        for object in &mut candidate.objects {
            if !settings.group.accepts(object.kind) {
                continue;
            }
            let result = if volumes {
                run_object_volume_vex(object, &settings.code, frame)
            } else {
                run_object_vex(object, &settings.code, mode, frame)
            };
            if let Err(error) = result {
                record_vex_error(frame, &error);
                return;
            }
        }
        *state = candidate;
    }

    fn apply_lifetime(&self, state: &mut DopState, dt: f32) {
        let rate = match self.solver("Lifetime") {
            Some(MicroSolver::Lifetime(rate)) => *rate,
            _ => 0.0,
        };
        if rate > 0.0 {
            for object in &mut state.objects {
                if let Some(lifetime) = object.lifetime.as_mut() {
                    *lifetime -= dt * rate;
                }
            }
        }
        state.objects.retain(|object| match object.lifetime {
            Some(lifetime) => lifetime > 0.0,
            None => true,
        });
    }
}

// ---- VEX microsolver ----------------------------------------------------------

fn point_field_names(geometry: &Geometry) -> Vec<String> {
    geometry
        .attributes
        .floats
        .keys()
        .chain(geometry.attributes.vectors.keys())
        .filter(|name| !VEX_STATE_ATTRS.contains(&name.as_str()))
        .cloned()
        .collect()
}

fn average_vec3(values: Option<&Vec<Vec3>>, len: usize) -> Option<Vec3> {
    let values = values?;
    let mut sum = Vec3::ZERO;
    let mut count = 0usize;
    for value in values.iter().take(len) {
        if value.is_finite() {
            sum += *value;
            count += 1;
        }
    }
    (count > 0).then(|| sum / count as f32)
}

fn average_float(values: Option<&Vec<f32>>, len: usize) -> Option<f32> {
    let values = values?;
    let mut sum = 0.0f32;
    let mut count = 0usize;
    for value in values.iter().take(len) {
        if value.is_finite() {
            sum += *value;
            count += 1;
        }
    }
    (count > 0).then(|| sum / count as f32)
}

/// Build the geometry a VEX microsolver runs over. Rigid and static geometry is
/// moved to world space, and the solver state is added as attributes: `v`,
/// `force`, `w`, `orient`, `mass` and `dop_id`. Field attributes the object
/// already has, such as `ripple`, `wave_velocity`, `wire_tension` and
/// `dop_prev`, stay in place. In a primitive run they are copied to the
/// primitive class so the snippet can read them there too.
fn object_vex_geometry(object: &DopObject, mode: RunMode) -> (Geometry, Vec<String>) {
    let mut geometry = object.geometry.clone();
    let rigid = matches!(object.kind, ObjectKind::Rigid | ObjectKind::Static);
    if rigid {
        let rotation = object.rotation_matrix();
        for position in &mut geometry.positions {
            *position = rotation * *position + object.position;
        }
        for normal in &mut geometry.normals {
            *normal = rotation * *normal;
        }
    }
    match mode {
        RunMode::Points => {
            let count = geometry.positions.len();
            geometry
                .attributes
                .vectors
                .insert("v".to_string(), vec![object.velocity; count]);
            geometry
                .attributes
                .vectors
                .insert("force".to_string(), vec![object.force; count]);
            geometry
                .attributes
                .vectors
                .insert("w".to_string(), vec![object.angular_velocity; count]);
            geometry
                .attributes
                .vectors
                .insert("orient".to_string(), vec![object.rotation; count]);
            geometry
                .attributes
                .floats
                .insert("mass".to_string(), vec![object.mass; count]);
            geometry
                .attributes
                .floats
                .insert("dop_id".to_string(), vec![object.id as f32; count]);
            (geometry, Vec::new())
        }
        RunMode::Primitives => {
            let count = geometry.tri_count();
            let fields = point_field_names(&geometry);
            for name in &fields {
                if let Some(values) = geometry.attributes.floats.get(name) {
                    let mut column = vec![0.0f32; count];
                    for (tri, slot) in column.iter_mut().enumerate() {
                        let point = geometry.indices.get(tri * 3).copied().unwrap_or(0) as usize;
                        *slot = values.get(point).copied().unwrap_or(0.0);
                    }
                    geometry.prim_attributes.floats.insert(name.clone(), column);
                } else if let Some(values) = geometry.attributes.vectors.get(name) {
                    let mut column = vec![Vec3::ZERO; count];
                    for (tri, slot) in column.iter_mut().enumerate() {
                        let point = geometry.indices.get(tri * 3).copied().unwrap_or(0) as usize;
                        *slot = values.get(point).copied().unwrap_or(Vec3::ZERO);
                    }
                    geometry
                        .prim_attributes
                        .vectors
                        .insert(name.clone(), column);
                }
            }
            geometry
                .prim_attributes
                .vectors
                .insert("v".to_string(), vec![object.velocity; count]);
            geometry
                .prim_attributes
                .vectors
                .insert("force".to_string(), vec![object.force; count]);
            geometry
                .prim_attributes
                .vectors
                .insert("w".to_string(), vec![object.angular_velocity; count]);
            geometry
                .prim_attributes
                .vectors
                .insert("orient".to_string(), vec![object.rotation; count]);
            geometry
                .prim_attributes
                .floats
                .insert("mass".to_string(), vec![object.mass; count]);
            geometry
                .prim_attributes
                .floats
                .insert("dop_id".to_string(), vec![object.id as f32; count]);
            (geometry, fields)
        }
        _ => (geometry, Vec::new()),
    }
}

/// Run a VEX snippet over every voxel of one object's volumes and copy the
/// edited fields back. Objects without volumes are left unchanged.
fn run_object_volume_vex(object: &mut DopObject, code: &str, frame: i32) -> Result<(), String> {
    if object.geometry.volumes.is_empty() {
        return Ok(());
    }
    vex::set_frame(frame as f32);
    vex::set_node_name("DOP VEX Microsolver");
    let result = vex::run_volumes(code, &object.geometry).map_err(|error| error.to_string())?;
    if result.volumes != object.geometry.volumes {
        object.geometry.volumes = result.volumes;
    }
    Ok(())
}

/// Run the snippet on one object and copy the result back. A VEX error is
/// returned before anything in `object` is changed.
fn run_object_vex(
    object: &mut DopObject,
    code: &str,
    mode: RunMode,
    frame: i32,
) -> Result<(), String> {
    let (geometry, fields) = object_vex_geometry(object, mode);
    vex::set_frame(frame as f32);
    vex::set_node_name("DOP VEX Microsolver");
    let result = vex::run_mode(code, &geometry, mode).map_err(|error| error.to_string())?;
    let rigid = matches!(object.kind, ObjectKind::Rigid | ObjectKind::Static);
    let rotation = object.rotation_matrix();
    let inverse = rotation.conjugate();
    match mode {
        RunMode::Points => {
            let count = object.geometry.point_count().min(result.positions.len());
            if result.positions != geometry.positions {
                if rigid {
                    let mut centre = Vec3::ZERO;
                    let mut used = 0usize;
                    for world in result.positions.iter().take(object.geometry.point_count()) {
                        if world.is_finite() {
                            centre += *world;
                            used += 1;
                        }
                    }
                    if used > 0 {
                        centre /= used as f32;
                        object.position = centre;
                    }
                    for index in 0..count {
                        let world = result.positions[index];
                        if world.is_finite() {
                            object.geometry.positions[index] = inverse * (world - object.position);
                        }
                    }
                } else {
                    for index in 0..count {
                        let world = result.positions[index];
                        if world.is_finite() {
                            object.geometry.positions[index] = world;
                        }
                    }
                }
            }
            if result.normals != geometry.normals {
                for index in 0..count {
                    if let Some(normal) =
                        result.normals.get(index).copied().filter(|n| n.is_finite())
                    {
                        if let Some(slot) = object.geometry.normals.get_mut(index) {
                            *slot = if rigid { inverse * normal } else { normal };
                        }
                    }
                }
            }
            for index in 0..count {
                if let Some(color) = result.colors.get(index).copied().filter(|c| c.is_finite()) {
                    if let Some(slot) = object.geometry.colors.get_mut(index) {
                        *slot = color;
                    }
                }
                if let Some(scale) = result.pscale.get(index).copied().filter(|s| s.is_finite()) {
                    if let Some(slot) = object.geometry.pscale.get_mut(index) {
                        *slot = scale;
                    }
                }
            }
            if let Some(velocity) = average_vec3(result.attributes.vectors.get("v"), count) {
                object.velocity = velocity;
            }
            if let Some(force) = average_vec3(result.attributes.vectors.get("force"), count) {
                object.force = force;
            }
            if let Some(angular) = average_vec3(result.attributes.vectors.get("w"), count) {
                object.angular_velocity = angular;
            }
            if let Some(orient) = average_vec3(result.attributes.vectors.get("orient"), count) {
                object.rotation = orient;
            }
            if let Some(mass) = average_float(result.attributes.floats.get("mass"), count) {
                object.mass = mass.max(0.0);
            }
            let mut attributes = result.attributes;
            for name in VEX_STATE_ATTRS {
                attributes.floats.remove(name);
                attributes.vectors.remove(name);
                attributes.arrays.remove(name);
                attributes.vector_arrays.remove(name);
            }
            object.geometry.attributes = attributes;
            object.geometry.prim_attributes = result.prim_attributes;
            object.geometry.detail_attributes = result.detail_attributes;
        }
        RunMode::Primitives => {
            let count = object.geometry.tri_count().min(result.tri_count());
            if let Some(velocity) = average_vec3(result.prim_attributes.vectors.get("v"), count) {
                object.velocity = velocity;
            }
            if let Some(force) = average_vec3(result.prim_attributes.vectors.get("force"), count) {
                object.force = force;
            }
            if let Some(angular) = average_vec3(result.prim_attributes.vectors.get("w"), count) {
                object.angular_velocity = angular;
            }
            if let Some(orient) = average_vec3(result.prim_attributes.vectors.get("orient"), count)
            {
                object.rotation = orient;
            }
            if let Some(mass) = average_float(result.prim_attributes.floats.get("mass"), count) {
                object.mass = mass.max(0.0);
            }
            let mut prim = result.prim_attributes;
            for name in VEX_STATE_ATTRS {
                prim.floats.remove(name);
                prim.vectors.remove(name);
                prim.arrays.remove(name);
                prim.vector_arrays.remove(name);
            }
            let point_count = object.geometry.point_count();
            for name in fields {
                if let Some(values) = prim.floats.remove(&name) {
                    let mut column = object
                        .geometry
                        .attributes
                        .floats
                        .get(&name)
                        .cloned()
                        .unwrap_or_else(|| vec![0.0; point_count]);
                    column.resize(point_count, 0.0);
                    for tri in 0..count.min(values.len()) {
                        if let Some(point) = object.geometry.indices.get(tri * 3) {
                            if let Some(slot) = column.get_mut(*point as usize) {
                                if values[tri].is_finite() {
                                    *slot = values[tri];
                                }
                            }
                        }
                    }
                    object.geometry.attributes.floats.insert(name, column);
                } else if let Some(values) = prim.vectors.remove(&name) {
                    let mut column = object
                        .geometry
                        .attributes
                        .vectors
                        .get(&name)
                        .cloned()
                        .unwrap_or_else(|| vec![Vec3::ZERO; point_count]);
                    column.resize(point_count, Vec3::ZERO);
                    for tri in 0..count.min(values.len()) {
                        if let Some(point) = object.geometry.indices.get(tri * 3) {
                            if let Some(slot) = column.get_mut(*point as usize) {
                                if values[tri].is_finite() {
                                    *slot = values[tri];
                                }
                            }
                        }
                    }
                    object.geometry.attributes.vectors.insert(name, column);
                }
            }
            object.geometry.prim_attributes = prim;
            object.geometry.detail_attributes = result.detail_attributes;
        }
        _ => {}
    }
    Ok(())
}

// ---- geometry helpers ---------------------------------------------------------

fn ripple_geometry(field: &RippleField) -> Geometry {
    let mut geometry = field.geometry();
    geometry
        .detail_attributes
        .floats
        .insert("dop_resolution".to_string(), vec![field.resolution as f32]);
    geometry
        .detail_attributes
        .floats
        .insert("dop_size".to_string(), vec![field.size]);
    geometry
}

fn wire_geometry(cable: &WireCable) -> Geometry {
    let mut geometry = Geometry::with_capacity(cable.points.len(), 0);
    for position in &cable.points {
        geometry.add_point(*position, Vec3::Y, Vec3::ONE, 1.0);
    }
    let uv: Vec<Vec3> = (0..cable.points.len())
        .map(|index| {
            Vec3::new(
                index as f32 / (cable.points.len().max(2) - 1) as f32,
                0.0,
                0.0,
            )
        })
        .collect();
    geometry.attributes.vectors.insert("uv".to_string(), uv);
    geometry
        .attributes
        .vectors
        .insert("dop_prev".to_string(), cable.previous.clone());
    geometry
        .attributes
        .vectors
        .insert("dop_base".to_string(), cable.base.clone());
    let mut rest = cable.rest.clone();
    rest.push(0.0);
    geometry
        .attributes
        .floats
        .insert("wire_rest".to_string(), rest);
    geometry
        .attributes
        .floats
        .insert("wire_tension".to_string(), cable.tension());
    geometry
}

/// A small triangle sphere, used by the Spawn microsolver and by tests.
pub fn ball(radius: f32) -> Geometry {
    let rings = 8;
    let segments = 12;
    let mut geometry = Geometry::with_capacity(rings * segments, rings * segments * 2);
    for ring in 0..rings {
        let v = (ring as f32 + 0.5) / rings as f32;
        let phi = v * std::f32::consts::PI;
        for segment in 0..segments {
            let u = segment as f32 / segments as f32;
            let theta = u * std::f32::consts::TAU;
            let position =
                Vec3::new(phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin()) * radius;
            geometry.add_point(position, position.normalize_or(Vec3::Y), Vec3::ONE, 1.0);
        }
    }
    for ring in 0..rings - 1 {
        for segment in 0..segments {
            let a = (ring * segments + segment) as u32;
            let b = (ring * segments + (segment + 1) % segments) as u32;
            let c = a + segments as u32;
            let d = b + segments as u32;
            geometry.add_tri(a, b, d);
            geometry.add_tri(a, d, c);
        }
    }
    geometry
}

// ---- cache --------------------------------------------------------------------

pub fn state_path(directory: &str, frame: i32) -> PathBuf {
    Path::new(directory).join(format!("dop.{frame:04}.dop"))
}

pub fn save_state(directory: &str, state: &DopState) -> Result<(), String> {
    let path = state_path(directory, state.frame);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("DOP Network could not make {}: {error}", parent.display()))?;
    }
    let text = serde_json::to_string(state).map_err(|error| {
        format!(
            "DOP Network could not encode frame {}: {error}",
            state.frame
        )
    })?;
    std::fs::write(&path, text)
        .map_err(|error| format!("DOP Network could not write {}: {error}", path.display()))
}

pub fn load_state(directory: &str, frame: i32) -> Result<DopState, String> {
    let path = state_path(directory, frame);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("DOP Network could not read {}: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| {
        format!(
            "DOP Network found a damaged state file {}: {error}",
            path.display()
        )
    })
}

/// The newest saved state at or before `frame`.
pub fn latest_state(directory: &str, frame: i32) -> Option<(i32, DopState)> {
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
    pub state: DopState,
    /// The frame the cook resumed from, when it read a state file.
    pub resumed_from: Option<i32>,
    /// Frames stepped during this cook.
    pub stepped: i32,
}

/// Simulate up to `target`, resuming from the newest saved state when requested.
pub fn cook(
    network: &Network,
    objects: &[Geometry],
    sources: &[Vec2],
    target: i32,
) -> Result<Cook, String> {
    let target = target.max(1);
    clear_vex_error();
    if (network.write || network.resume) && network.cache.trim().is_empty() {
        return Err(
            "DOP Network has no cache path; set one, or turn Write and Resume off".to_string(),
        );
    }
    let resumed = if network.resume {
        latest_state(&network.cache, target)
    } else {
        None
    };
    let (mut state, resumed_from) = match resumed {
        Some((frame, state)) => (state, Some(frame)),
        None => (network.initial_state(objects), None),
    };
    let mut stepped = 0;
    if network.write && resumed_from.is_none() {
        save_state(&network.cache, &state)?;
    }
    while state.frame < target {
        let frame = state.frame + 1;
        network.step(&mut state, frame, sources);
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

/// The SOP output: every object's geometry in world space, with `dop_id`,
/// `dop_mass` and `dop_lifetime` on every point and on every primitive.
pub fn state_to_geometry(state: &DopState) -> Geometry {
    let mut out = Geometry::with_capacity(0, 0);
    let mut floats: std::collections::BTreeMap<String, Vec<f32>> =
        std::collections::BTreeMap::new();
    let mut vectors: std::collections::BTreeMap<String, Vec<Vec3>> =
        std::collections::BTreeMap::new();
    let mut prim_ids: Vec<f32> = Vec::new();

    for object in &state.objects {
        let rotation = object.rotation_matrix();
        let start = out.positions.len() as u32;
        let points = object.geometry.point_count();
        for index in 0..points {
            let world = object.to_world(object.geometry.positions[index]);
            let normal = object
                .geometry
                .normals
                .get(index)
                .copied()
                .map(|normal| rotation * normal)
                .unwrap_or(Vec3::Y);
            let color = object
                .geometry
                .colors
                .get(index)
                .copied()
                .unwrap_or(Vec3::ONE);
            let scale = object.geometry.pscale.get(index).copied().unwrap_or(1.0);
            out.add_point(world, normal, color, scale);
        }
        for triangle in object.geometry.indices.chunks_exact(3) {
            out.add_tri(
                start + triangle[0],
                start + triangle[1],
                start + triangle[2],
            );
            prim_ids.push(object.id as f32);
        }
        for (name, values) in &object.geometry.attributes.floats {
            let column = floats.entry(name.clone()).or_default();
            for index in 0..points {
                column.push(values.get(index).copied().unwrap_or(0.0));
            }
        }
        for (name, values) in &object.geometry.attributes.vectors {
            let column = vectors.entry(name.clone()).or_default();
            for index in 0..points {
                column.push(values.get(index).copied().unwrap_or(Vec3::ZERO));
            }
        }
        let ids = floats.entry("dop_id".to_string()).or_default();
        ids.resize(ids.len() + points, object.id as f32);
        let mass = floats.entry("dop_mass".to_string()).or_default();
        mass.resize(mass.len() + points, object.mass);
        let life = floats.entry("dop_lifetime".to_string()).or_default();
        life.resize(
            life.len() + points,
            match object.lifetime {
                Some(seconds) => seconds.max(0.0),
                None => -1.0,
            },
        );
        let velocity = floats.entry("dop_speed".to_string()).or_default();
        velocity.resize(velocity.len() + points, object.velocity.length());
        if !object.geometry.volumes.is_empty() {
            out.volumes.extend(object.geometry.volumes.clone());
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
    out.prim_attributes
        .floats
        .insert("dop_id".to_string(), prim_ids);
    out.detail_attributes
        .floats
        .insert("dop_frame".to_string(), vec![state.frame as f32]);
    out.detail_attributes
        .floats
        .insert("dop_objects".to_string(), vec![state.objects.len() as f32]);
    out
}

/// The node entry point: inputs 0 and 1, the frame parameter, and the state
/// kept in the thread-local slot for the DOP pane.
pub fn evaluate(inputs: &[Option<&Geometry>], values: &Values) -> Geometry {
    let network = Network::from_values(values);
    let mut network = network;
    network.colliders = colliders_from_geometry(inputs.get(1).and_then(|input| *input));
    let empty = Geometry::new();
    let object_input = inputs.first().and_then(|input| *input).unwrap_or(&empty);
    let objects = vec![object_input.clone()];
    let sources: Vec<Vec2> = if object_input.positions.is_empty() {
        vec![Vec2::ZERO]
    } else {
        object_input
            .positions
            .iter()
            .map(|position| Vec2::new(position.x, position.z))
            .collect()
    };
    let target = values.iv(P_FRAME).max(1);
    match cook(&network, &objects, &sources, target) {
        Ok(cook) => {
            LAST_STATE.with(|state| *state.borrow_mut() = Some(cook.state.clone()));
            clear_last_error();
            if let Some((step, message)) = last_vex_error() {
                record_error(&format!("VEX Microsolver, step {step}: {message}"));
            }
            let mut geometry = state_to_geometry(&cook.state);
            geometry.detail_attributes.floats.insert(
                "dop_resumed".to_string(),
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

    fn falling_network() -> Network {
        let mut network = Network::from_values(&Values(vec![
            Value::Text("sim".to_string()),
            Value::Int(0),
            Value::Float(1.0),
            Value::Float(0.0),
            Value::Float(0.5),
            Value::Float(24.0),
            Value::Bool(true),
            Value::Vec3(Vec3::new(0.0, -9.8, 0.0)),
            Value::Bool(false),
            Value::Vec3(Vec3::ZERO),
            Value::Float(0.0),
            Value::Bool(false),
            Value::Float(4.0),
            Value::Float(0.985),
            Value::Float(1.0),
            Value::Int(64),
            Value::Float(4.0),
            Value::Bool(false),
            Value::Int(16),
            Value::Float(0.8),
            Value::Float(0.8),
            Value::Float(0.0),
            Value::Int(8),
            Value::Bool(true),
            Value::Float(0.2),
            Value::Float(0.6),
            Value::Float(0.0),
            Value::Int(4),
            Value::Bool(false),
            Value::Int(5),
            Value::Int(1),
            Value::Vec3(Vec3::new(0.0, 4.0, 0.0)),
            Value::Float(0.3),
            Value::Float(1.0),
            Value::Float(0.0),
            Value::Bool(false),
            Value::Float(1.0),
            Value::Text(String::new()),
            Value::Bool(false),
            Value::Bool(false),
            Value::Int(40),
        ]));
        network.colliders.clear();
        network
    }

    fn falling_ball() -> Geometry {
        let mut geometry = ball(0.5);
        for position in &mut geometry.positions {
            *position += Vec3::new(0.0, 4.0, 0.0);
        }
        geometry
    }

    #[test]
    fn a_body_falls_and_settles_on_the_floor() {
        let network = falling_network();
        let cook = cook(&network, &[falling_ball()], &[], 80).expect("cook");
        let object = &cook.state.objects[0];
        assert!(
            (object.position.y - 0.5).abs() < 0.05,
            "the body rests one radius above the floor, y = {}",
            object.position.y
        );
        assert!(object.velocity.length() < 1e-3, "{}", object.velocity);
    }

    #[test]
    fn a_resumed_cook_matches_a_fresh_one_bit_for_bit() {
        let network = falling_network();
        let fresh = cook(&network, &[falling_ball()], &[], 40).expect("fresh");
        let mut writer = falling_network();
        writer.cache = std::env::temp_dir()
            .join(format!("stream-dop-resume-{}", std::process::id()))
            .to_string_lossy()
            .to_string();
        let _ = std::fs::remove_dir_all(&writer.cache);
        writer.write = true;
        cook(&writer, &[falling_ball()], &[], 20).expect("first half");
        let mut reader = falling_network();
        reader.cache = writer.cache.clone();
        reader.resume = true;
        let resumed = cook(&reader, &[falling_ball()], &[], 40).expect("resume");
        assert_eq!(resumed.resumed_from, Some(20));
        assert_eq!(resumed.stepped, 20);
        let fresh_text = serde_json::to_string(&fresh.state).expect("fresh json");
        let resumed_text = serde_json::to_string(&resumed.state).expect("resumed json");
        assert_eq!(fresh_text, resumed_text, "the resumed state differs");
        let _ = std::fs::remove_dir_all(&writer.cache);
    }

    #[test]
    fn a_sphere_collider_deflects_the_body() {
        let mut network = falling_network();
        network.colliders = vec![Collider {
            center: Vec3::new(0.0, 2.0, 0.0),
            radius: 0.4,
            extent: None,
        }];
        let cook = cook(&network, &[falling_ball()], &[], 60).expect("cook");
        let object = &cook.state.objects[0];
        let gap = object.position.distance(Vec3::new(0.0, 2.0, 0.0));
        assert!(
            gap >= 0.4 + object.radius - 1e-3,
            "the body must stay outside the sphere, gap {gap}"
        );
    }

    #[test]
    fn a_box_collider_stops_the_body() {
        let mut network = falling_network();
        network.colliders = vec![Collider {
            center: Vec3::new(0.0, 2.0, 0.0),
            radius: 0.0,
            extent: Some(Vec3::new(2.0, 0.25, 2.0)),
        }];
        let cook = cook(&network, &[falling_ball()], &[], 60).expect("cook");
        let object = &cook.state.objects[0];
        assert!(
            object.position.y >= 2.25 + object.radius - 1e-3,
            "the body rests on the box, y = {}",
            object.position.y
        );
    }

    #[test]
    fn lifetime_removes_the_object() {
        let mut network = falling_network();
        network.lifetime = Some(0.5);
        network.solvers.push(MicroSolver::Lifetime(1.0));
        let plains = 24.0;
        network.fps = plains;
        let cook = cook(&network, &[falling_ball()], &[], 30).expect("cook");
        assert!(
            cook.state.objects.is_empty(),
            "the object should expire, {} left",
            cook.state.objects.len()
        );
    }

    #[test]
    fn spawn_creates_objects_during_the_sim() {
        let mut network = falling_network();
        network.solvers.insert(
            0,
            MicroSolver::Spawn(SpawnSettings {
                frame: 12,
                count: 3,
                position: Vec3::new(1.0, 3.0, 0.0),
                radius: 0.25,
                mass: 1.0,
                velocity: Vec3::ZERO,
                lifetime: None,
            }),
        );
        let before = cook(&network, &[falling_ball()], &[], 11).expect("before");
        assert_eq!(before.state.objects.len(), 1);
        let after = cook(&network, &[falling_ball()], &[], 12).expect("after");
        assert_eq!(after.state.objects.len(), 4);
    }

    #[test]
    fn the_bridge_carries_id_mass_and_lifetime() {
        let network = falling_network();
        let cook = cook(&network, &[falling_ball()], &[], 5).expect("cook");
        let geometry = state_to_geometry(&cook.state);
        assert_eq!(
            geometry.attributes.floats["dop_id"].len(),
            geometry.point_count()
        );
        assert_eq!(
            geometry.prim_attributes.floats["dop_id"].len(),
            geometry.tri_count()
        );
        assert_eq!(geometry.attributes.floats["dop_mass"][0], 1.0);
        assert_eq!(geometry.detail_attributes.floats["dop_objects"][0], 1.0);
    }

    #[test]
    fn collider_points_become_spheres_and_boxes() {
        use std::collections::BTreeMap;
        let mut geometry = Geometry::new();
        geometry.add_point(Vec3::new(0.0, 2.0, 0.0), Vec3::Y, Vec3::ONE, 0.4);
        geometry.add_point(Vec3::new(3.0, 0.5, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        geometry
            .attributes
            .floats
            .insert("radius".to_string(), vec![0.75, 0.0]);
        let mut extents: BTreeMap<String, Vec<Vec3>> = BTreeMap::new();
        extents.insert(
            "extent".to_string(),
            vec![Vec3::ZERO, Vec3::new(1.5, 0.5, 1.0)],
        );
        geometry.attributes.vectors = extents;
        let colliders = colliders_from_geometry(Some(&geometry));
        assert_eq!(colliders.len(), 2);
        assert_eq!(colliders[0].radius, 0.75, "radius wins over pscale");
        assert_eq!(colliders[0].extent, None);
        assert_eq!(colliders[1].radius, 0.0);
        assert_eq!(colliders[1].extent, Some(Vec3::new(1.5, 0.5, 1.0)));
        let plain = Geometry::new();
        assert!(colliders_from_geometry(Some(&plain)).is_empty());
        assert!(colliders_from_geometry(None).is_empty());
    }

    #[test]
    fn a_damaged_state_file_names_the_file() {
        let directory = std::env::temp_dir()
            .join(format!("stream-dop-damaged-{}", std::process::id()))
            .to_string_lossy()
            .to_string();
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("directory");
        std::fs::write(state_path(&directory, 4), "{\"frame\":").expect("write");
        let error = load_state(&directory, 4).expect_err("damaged file");
        assert!(error.contains("dop.0004.dop"), "{error}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    fn vex_network(code: &str) -> Network {
        let mut network = falling_network();
        network.solvers.push(MicroSolver::Vex(VexSettings {
            code: code.to_string(),
            run_over: VexDomain::Points,
            group: DopGroup::All,
        }));
        network
    }

    #[test]
    fn a_vex_microsolver_changes_the_next_step_and_the_final_state() {
        let baseline = falling_network();
        let scripted = vex_network("@force += {12.0, 0.0, 0.0};");
        let base_one = cook(&baseline, &[falling_ball()], &[], 1).expect("base 1");
        let vex_one = cook(&scripted, &[falling_ball()], &[], 1).expect("vex 1");
        assert_eq!(
            base_one.state.objects[0].position, vex_one.state.objects[0].position,
            "a force written on step 1 must act on step 2"
        );
        let vex_two = cook(&scripted, &[falling_ball()], &[], 2).expect("vex 2");
        assert!(
            vex_two.state.objects[0].position.x > vex_one.state.objects[0].position.x + 1e-3,
            "the force must move the body on the next step, x = {}",
            vex_two.state.objects[0].position.x
        );
        let base_end = cook(&baseline, &[falling_ball()], &[], 12).expect("base end");
        let vex_end = cook(&scripted, &[falling_ball()], &[], 12).expect("vex end");
        let gap = base_end.state.objects[0]
            .position
            .distance(vex_end.state.objects[0].position);
        assert!(gap > 0.1, "the two simulations must end apart, gap = {gap}");
    }

    #[test]
    fn a_vex_microsolver_error_leaves_the_simulation_unchanged() {
        let baseline = falling_network();
        for code in ["@v += {1.0, 0.0, 0.0}; missing_function();", "@force += ;"] {
            let broken = vex_network(code);
            let base = cook(&baseline, &[falling_ball()], &[], 6).expect("base");
            let errored = cook(&broken, &[falling_ball()], &[], 6).expect("errored");
            assert_eq!(
                serde_json::to_string(&base.state).expect("base json"),
                serde_json::to_string(&errored.state).expect("errored json"),
                "an error must leave the state identical for {code:?}"
            );
            let (step, message) = last_vex_error().expect("the error is recorded");
            assert_eq!(step, 6, "the error names the step it happened on");
            assert!(!message.is_empty(), "the error text is empty");
        }
    }

    #[test]
    fn the_vex_microsolver_exposes_solver_data_and_primitive_runs() {
        let mut network = falling_network();
        network.solvers.push(MicroSolver::Vex(VexSettings {
            code: "@v = {1.0, 2.0, 3.0}; @mass = 4.0; @w = {0.0, 0.5, 0.0}; @orient = {0.1, 0.2, 0.3};".to_string(),
            run_over: VexDomain::Points,
            group: DopGroup::Rigid,
        }));
        let result = cook(&network, &[falling_ball()], &[], 1).expect("cook");
        let object = &result.state.objects[0];
        assert_eq!(object.velocity, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(object.mass, 4.0);
        assert!((object.angular_velocity - Vec3::new(0.0, 0.5, 0.0)).length() < 1e-6);
        assert!((object.rotation - Vec3::new(0.1, 0.2, 0.3)).length() < 1e-6);

        let mut primitives = falling_network();
        primitives.solvers.push(MicroSolver::Vex(VexSettings {
            code: "@force += {12.0, 0.0, 0.0};".to_string(),
            run_over: VexDomain::Primitives,
            group: DopGroup::All,
        }));
        let veg_end = cook(&primitives, &[falling_ball()], &[], 12).expect("primitives");
        let base_end = cook(&falling_network(), &[falling_ball()], &[], 12).expect("base");
        assert!(
            veg_end.state.objects[0].position.x > base_end.state.objects[0].position.x + 1e-3,
            "a primitive run must change the body too"
        );
    }

    #[test]
    fn the_vex_microsolver_runs_over_volumes_and_writes_fields() {
        let mut network = falling_network();
        network.solvers.push(MicroSolver::Vex(VexSettings {
            code: "if (@density > 0.0) { @density *= 0.25; } @temperature = @density + 3.0;"
                .to_string(),
            run_over: VexDomain::Volumes,
            group: DopGroup::All,
        }));
        let volume = crate::geometry_types::volume_primitive(
            "Box",
            Vec3::splat(2.0),
            1.0,
            4,
            0.0,
            "density",
            "Slice",
        );
        let result = cook(&network, &[volume], &[], 1).expect("cook");
        let fields = &result.state.objects[0].geometry.volumes;
        assert_eq!(fields.len(), 2, "density and the new temperature field");
        assert_eq!(fields[0].name, "density");
        assert_eq!(fields[1].name, "temperature");
        let interior = fields[0]
            .values
            .iter()
            .filter(|value| **value > 0.0)
            .count();
        assert!(interior > 0, "the box volume has interior samples");
        assert!(
            fields[0]
                .values
                .iter()
                .all(|value| value.abs() < 1e-6 || (*value - 0.25).abs() < 1e-6)
        );
        for (density, temperature) in fields[0].values.iter().zip(fields[1].values.iter()) {
            assert!((temperature - (density + 3.0)).abs() < 1e-5);
        }
        let output = state_to_geometry(&result.state);
        assert_eq!(output.volumes.len(), 2, "the SOP output carries the fields");

        // Objects without volumes still report the original error.
        let mut empty = falling_network();
        empty.solvers.push(MicroSolver::Vex(VexSettings {
            code: "@density = 0.0;".to_string(),
            run_over: VexDomain::Volumes,
            group: DopGroup::All,
        }));
        let errored = cook(&empty, &[falling_ball()], &[], 1).expect("errored cook");
        let (step, message) = last_vex_error().expect("volume error recorded");
        assert_eq!(step, 1);
        assert!(message.contains("no volume data"), "{message}");
        assert!(errored.state.objects[0].geometry.volumes.is_empty());
    }

    #[test]
    fn the_vex_microsolver_saves_and_reloads_with_the_scene() {
        let mut params = crate::nodes::defaults(crate::nodes::NodeKind::DopNetwork);
        params.0[P_FRAME] = Value::Int(4);
        params.0[P_VEX_ON] = Value::Bool(true);
        params.0[P_VEX_CODE] = Value::Text("@force += {0, 9.5, 0}; @v.x += 0.4;".to_string());
        params.0[P_VEX_RUN] = Value::Int(0);
        params.0[P_VEX_GROUP] = Value::Int(0);
        let mut scene = crate::graph::Graph::new();
        let block = scene.add_node(crate::nodes::NodeKind::Box, [0.0, 0.0]);
        let sim = scene.add_node(crate::nodes::NodeKind::DopNetwork, [250.0, 0.0]);
        assert!(scene.connect(block, sim, 0));
        scene.node_mut(sim).expect("DOP node").params = params;
        scene.set_display(Some(sim));
        scene.set_frame(4.0);
        let first = scene.evaluate().expect("first cook");
        let text = scene
            .to_scene_json(&crate::anim::Playback::default())
            .expect("scene json");
        let (mut reloaded, _) = crate::graph::Graph::from_scene_json(&text).expect("scene parses");
        reloaded.set_frame(4.0);
        let second = reloaded.evaluate().expect("second cook");
        assert_eq!(first.positions, second.positions);
        assert_eq!(first.normals, second.normals);
        let reloaded_params = &reloaded.node(sim).expect("reloaded DOP node").params;
        assert!(reloaded_params.bv(P_VEX_ON));
        assert_eq!(
            reloaded_params.string(P_VEX_CODE),
            "@force += {0, 9.5, 0}; @v.x += 0.4;"
        );
        assert_eq!(reloaded_params.iv(P_VEX_RUN), 0);
        assert_eq!(reloaded_params.iv(P_VEX_GROUP), 0);
        let network = Network::from_values(reloaded_params);
        assert!(
            matches!(network.solvers.last(), Some(MicroSolver::Vex(settings)) if settings.code == "@force += {0, 9.5, 0}; @v.x += 0.4;"),
            "the VEX microsolver is part of the reloaded chain"
        );
    }
}
