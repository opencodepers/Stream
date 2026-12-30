//! A POP network: a particle stream beside the DOP objects, an ordered chain
//! of POP nodes, and per-frame state that resumes.
//!
//! The network is one SOP node with two inputs. Input 0 is the birth source
//! (surface points or a volume), input 1 is the collision geometry. The chain
//! runs in a fixed order every frame: Birth, Emit Velocity, Force, Collision,
//! Age, Group, Wrangle, VOP. The whole state of a frame is one JSON file, so a later
//! cook reads it back and continues from there.
//!
//! A particle has its own position, velocity, age, life, id, group, mass,
//! radius, colour and the source normal and velocity it was born with. The
//! state sits beside `crate::dop::DopObject`: same idea, different stream.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::dop::colliders_from_geometry;
use crate::geometry::Geometry;
use crate::nodes::{Value, Values};

thread_local! {
    static LAST_STATE: RefCell<Option<PopState>> = const { RefCell::new(None) };
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static WRANGLE_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The state of the most recent POP cook, for the POP Network pane.
pub fn last_state() -> Option<PopState> {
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

// ---- particles ----------------------------------------------------------------

/// One particle. It carries a few attributes of its own beside the state the
/// solver needs.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Particle {
    pub id: u32,
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f32,
    pub life: f32,
    /// Group 0 or 1; the Group node moves a particle between them.
    pub group: u8,
    pub mass: f32,
    pub radius: f32,
    pub color: Vec3,
    /// The source normal the particle was born on.
    pub normal: Vec3,
    /// The `v` attribute of its source point, inherited by Emit Velocity.
    pub source_velocity: Vec3,
    /// Set once the Emit Velocity node has given this particle its velocity.
    pub emitted: bool,
    /// Set by POP Collision when the particle sticks on hit.
    #[serde(default)]
    pub stuck: bool,
    /// Set by POP Replicate so a particle is copied only once.
    #[serde(default)]
    pub replicated: bool,
    /// Sprite opacity written by POP Sprite.
    #[serde(default = "one")]
    pub alpha: f32,
    /// True once POP Sprite has set the particle's billboard size.
    #[serde(default)]
    pub sprite: bool,
}

fn one() -> f32 {
    1.0
}

impl Particle {
    pub fn alive(&self) -> bool {
        self.age < self.life
    }
}

/// The whole particle stream of one frame.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PopState {
    pub frame: i32,
    pub next_id: u32,
    /// Fractional births carried to the next frame, so a rate stays exact.
    pub birth_remainder: f32,
    pub particles: Vec<Particle>,
    /// Volume fields carried from the source and collision inputs, exposed to
    /// POP VEX as `@<field>` bindings and to `volumesample()`.
    #[serde(default)]
    pub volumes: Vec<crate::geometry_types::VolumeData>,
}

impl PopState {
    pub fn empty() -> Self {
        Self {
            frame: 0,
            next_id: 1,
            birth_remainder: 0.0,
            particles: Vec::new(),
            volumes: Vec::new(),
        }
    }
}

// ---- chain nodes --------------------------------------------------------------

/// Which particles a node acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupFilter {
    All,
    Only(u8),
}

impl GroupFilter {
    fn from_index(index: i32) -> Self {
        match index {
            1 => GroupFilter::Only(0),
            2 => GroupFilter::Only(1),
            _ => GroupFilter::All,
        }
    }

    fn accepts(self, group: u8) -> bool {
        match self {
            GroupFilter::All => true,
            GroupFilter::Only(index) => group == index,
        }
    }
}

/// Where new particles come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BirthMode {
    /// Scatter over the source points, along their normals.
    Surface,
    /// Fill the source bounding box, or its `radius` spheres.
    Volume,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmitMode {
    Normal,
    Cone,
    Inherit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollisionMode {
    Kill,
    Slide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorMode {
    Set,
    Add,
    Multiply,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KillMode {
    Group,
    Life,
    Expression,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Birth {
    pub rate: f32,
    pub life: f32,
    pub life_variance: f32,
    pub mode: BirthMode,
    pub group: i32,
    pub radius: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EmitVelocity {
    pub mode: EmitMode,
    pub speed: f32,
    pub cone_angle: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Force {
    pub gravity: Vec3,
    pub wind: Vec3,
    pub drag: f32,
    pub group: GroupFilter,
    pub wind_noise: f32,
    pub wind_scale: f32,
    pub seed: i32,
    pub vortex: f32,
    pub vortex_axis: Vec3,
    pub vortex_center: Vec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Collision {
    pub mode: CollisionMode,
    pub bounce: f32,
    pub friction: f32,
    pub group: GroupFilter,
    pub ground: bool,
    pub ground_height: f32,
    pub stick: bool,
}

/// POP Source: a self-contained emitter with a birth rate, launch impulse,
/// life, variance and seed.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub rate: f32,
    pub impulse: f32,
    pub life: f32,
    pub life_variance: f32,
    pub seed: i32,
    pub group: GroupFilter,
}

/// POP Attractor: pulls particles toward the origin with a falloff and kills
/// particles inside the kill radius.
#[derive(Clone, Debug, PartialEq)]
pub struct Attractor {
    pub strength: f32,
    pub falloff: f32,
    pub kill_radius: f32,
    pub group: GroupFilter,
}

/// POP Replicate: copies every accepted particle a fixed number of times.
#[derive(Clone, Debug, PartialEq)]
pub struct Replicate {
    pub count: i32,
    pub offset: Vec3,
    pub jitter: f32,
    pub group: GroupFilter,
}

/// POP Color: sets, adds or multiplies each accepted particle's colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Color {
    pub color: Vec3,
    pub mode: ColorMode,
    pub group: GroupFilter,
}

/// POP Sprite: billboard size and opacity.
#[derive(Clone, Debug, PartialEq)]
pub struct Sprite {
    pub size: f32,
    pub alpha: f32,
    pub group: GroupFilter,
}

/// POP Kill: remove particles by group, by end of life or by a VEX expression
/// that writes `@kill`.
#[derive(Clone, Debug, PartialEq)]
pub struct Kill {
    pub mode: KillMode,
    pub group: GroupFilter,
    pub expression: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Age {
    pub increment: bool,
    pub kill: bool,
    pub group: GroupFilter,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub from: GroupFilter,
    pub to: u8,
}

/// A VEX snippet that runs once over every accepted particle.
#[derive(Clone, Debug, PartialEq)]
pub struct Wrangle {
    pub code: String,
    pub group: GroupFilter,
}

/// A VOP network that compiles to VEX and runs once over every accepted
/// particle. `graph` is the JSON text of the network.
#[derive(Clone, Debug, PartialEq)]
pub struct Vop {
    pub graph: String,
    pub group: GroupFilter,
}

/// One node in the chain. The chain runs in this order every frame.
#[derive(Clone, Debug, PartialEq)]
pub enum PopNode {
    Birth(Birth),
    Source(Source),
    EmitVelocity(EmitVelocity),
    Force(Force),
    Attractor(Attractor),
    Replicate(Replicate),
    Collision(Collision),
    Age(Age),
    Kill(Kill),
    Color(Color),
    Sprite(Sprite),
    Group(Group),
    Wrangle(Wrangle),
    Vop(Vop),
}

impl PopNode {
    pub fn name(&self) -> &'static str {
        match self {
            PopNode::Birth(_) => "Birth",
            PopNode::Source(_) => "POP Source",
            PopNode::EmitVelocity(_) => "Emit Velocity",
            PopNode::Force(_) => "Force",
            PopNode::Attractor(_) => "POP Attractor",
            PopNode::Replicate(_) => "POP Replicate",
            PopNode::Collision(_) => "Collision",
            PopNode::Age(_) => "Age",
            PopNode::Kill(_) => "POP Kill",
            PopNode::Color(_) => "POP Color",
            PopNode::Sprite(_) => "POP Sprite",
            PopNode::Group(_) => "Group",
            PopNode::Wrangle(_) => "Wrangle",
            PopNode::Vop(_) => "VOP",
        }
    }

    pub fn tag(&self) -> &'static str {
        match self {
            PopNode::Birth(_) => "Birth",
            PopNode::Source(_) => "Source",
            PopNode::EmitVelocity(_) => "EmitVelocity",
            PopNode::Force(_) => "Force",
            PopNode::Attractor(_) => "Attractor",
            PopNode::Replicate(_) => "Replicate",
            PopNode::Collision(_) => "Collision",
            PopNode::Age(_) => "Age",
            PopNode::Kill(_) => "Kill",
            PopNode::Color(_) => "Color",
            PopNode::Sprite(_) => "Sprite",
            PopNode::Group(_) => "Group",
            PopNode::Wrangle(_) => "Wrangle",
            PopNode::Vop(_) => "Vop",
        }
    }

    /// The node parameters this POP node owns, in sheet order.
    pub fn params(&self) -> &'static [usize] {
        match self {
            PopNode::Birth(_) => &BIRTH_PARAMS,
            PopNode::Source(_) => &SOURCE_PARAMS,
            PopNode::EmitVelocity(_) => &EMIT_PARAMS,
            PopNode::Force(_) => &FORCE_PARAMS,
            PopNode::Attractor(_) => &ATTRACTOR_PARAMS,
            PopNode::Replicate(_) => &REPLICATE_PARAMS,
            PopNode::Collision(_) => &COLLISION_PARAMS,
            PopNode::Age(_) => &AGE_PARAMS,
            PopNode::Kill(_) => &KILL_PARAMS,
            PopNode::Color(_) => &COLOR_PARAMS,
            PopNode::Sprite(_) => &SPRITE_PARAMS,
            PopNode::Group(_) => &GROUP_PARAMS,
            PopNode::Wrangle(_) => &WRANGLE_PARAMS,
            PopNode::Vop(_) => &VOP_PARAMS,
        }
    }
}

// Parameter indices of the POP Network node, in sheet order.
pub const P_NAME: usize = 0;
pub const P_FPS: usize = 1;
pub const P_BIRTH_ON: usize = 2;
pub const P_BIRTH_RATE: usize = 3;
pub const P_BIRTH_LIFE: usize = 4;
pub const P_BIRTH_VARIANCE: usize = 5;
pub const P_BIRTH_MODE: usize = 6;
pub const P_BIRTH_GROUP: usize = 7;
pub const P_BIRTH_RADIUS: usize = 8;
pub const P_EMIT_ON: usize = 9;
pub const P_EMIT_MODE: usize = 10;
pub const P_EMIT_SPEED: usize = 11;
pub const P_EMIT_CONE: usize = 12;
pub const P_FORCE_ON: usize = 13;
pub const P_GRAVITY: usize = 14;
pub const P_WIND: usize = 15;
pub const P_DRAG: usize = 16;
pub const P_FORCE_GROUP: usize = 17;
pub const P_COLLISION_ON: usize = 18;
pub const P_COLLISION_MODE: usize = 19;
pub const P_BOUNCE: usize = 20;
pub const P_FRICTION: usize = 21;
pub const P_COLLISION_GROUP: usize = 22;
pub const P_AGE_ON: usize = 23;
pub const P_AGE_KILL: usize = 24;
pub const P_AGE_GROUP: usize = 25;
pub const P_GROUP_ON: usize = 26;
pub const P_GROUP_FROM: usize = 27;
pub const P_GROUP_TO: usize = 28;
pub const P_CACHE: usize = 29;
pub const P_RESUME: usize = 30;
pub const P_WRITE: usize = 31;
pub const P_FRAME: usize = 32;
pub const P_WRANGLE_ON: usize = 33;
pub const P_WRANGLE_CODE: usize = 34;
pub const P_WRANGLE_GROUP: usize = 35;
pub const P_VOP_ON: usize = 36;
pub const P_VOP_GRAPH: usize = 37;
pub const P_VOP_GROUP: usize = 38;
pub const P_SOURCE_ON: usize = 39;
pub const P_SOURCE_RATE: usize = 40;
pub const P_SOURCE_IMPULSE: usize = 41;
pub const P_SOURCE_LIFE: usize = 42;
pub const P_SOURCE_VARIANCE: usize = 43;
pub const P_SOURCE_SEED: usize = 44;
pub const P_SOURCE_GROUP: usize = 45;
pub const P_FORCE_WIND_NOISE: usize = 46;
pub const P_FORCE_WIND_SCALE: usize = 47;
pub const P_FORCE_SEED: usize = 48;
pub const P_VORTEX: usize = 49;
pub const P_VORTEX_AXIS: usize = 50;
pub const P_VORTEX_CENTER: usize = 51;
pub const P_ATTRACTOR_ON: usize = 52;
pub const P_ATTRACTOR_STRENGTH: usize = 53;
pub const P_ATTRACTOR_FALLOFF: usize = 54;
pub const P_ATTRACTOR_KILL_RADIUS: usize = 55;
pub const P_ATTRACTOR_GROUP: usize = 56;
pub const P_COLLISION_GROUND: usize = 57;
pub const P_COLLISION_GROUND_HEIGHT: usize = 58;
pub const P_COLLISION_STICK: usize = 59;
pub const P_REPLICATE_ON: usize = 60;
pub const P_REPLICATE_COUNT: usize = 61;
pub const P_REPLICATE_OFFSET: usize = 62;
pub const P_REPLICATE_JITTER: usize = 63;
pub const P_REPLICATE_GROUP: usize = 64;
pub const P_COLOR_ON: usize = 65;
pub const P_COLOR_VALUE: usize = 66;
pub const P_COLOR_MODE: usize = 67;
pub const P_COLOR_GROUP: usize = 68;
pub const P_SPRITE_ON: usize = 69;
pub const P_SPRITE_SIZE: usize = 70;
pub const P_SPRITE_ALPHA: usize = 71;
pub const P_SPRITE_GROUP: usize = 72;
pub const P_KILL_ON: usize = 73;
pub const P_KILL_MODE: usize = 74;
pub const P_KILL_GROUP: usize = 75;
pub const P_KILL_EXPRESSION: usize = 76;

/// The POP library entries shown in the POP pane's Add node menu. The second
/// value is the on/off parameter that enables the node in the chain.
pub const LIBRARY: [(&str, usize); 8] = [
    ("POP Source", P_SOURCE_ON),
    ("POP Force", P_FORCE_ON),
    ("POP Attractor", P_ATTRACTOR_ON),
    ("POP Collision", P_COLLISION_ON),
    ("POP Replicate", P_REPLICATE_ON),
    ("POP Color", P_COLOR_ON),
    ("POP Sprite", P_SPRITE_ON),
    ("POP Kill", P_KILL_ON),
];

pub const BIRTH_PARAMS: [usize; 7] = [
    P_BIRTH_ON,
    P_BIRTH_RATE,
    P_BIRTH_LIFE,
    P_BIRTH_VARIANCE,
    P_BIRTH_MODE,
    P_BIRTH_GROUP,
    P_BIRTH_RADIUS,
];
pub const EMIT_PARAMS: [usize; 4] = [P_EMIT_ON, P_EMIT_MODE, P_EMIT_SPEED, P_EMIT_CONE];
pub const FORCE_PARAMS: [usize; 11] = [
    P_FORCE_ON,
    P_GRAVITY,
    P_WIND,
    P_DRAG,
    P_FORCE_GROUP,
    P_FORCE_WIND_NOISE,
    P_FORCE_WIND_SCALE,
    P_FORCE_SEED,
    P_VORTEX,
    P_VORTEX_AXIS,
    P_VORTEX_CENTER,
];
pub const COLLISION_PARAMS: [usize; 8] = [
    P_COLLISION_ON,
    P_COLLISION_MODE,
    P_BOUNCE,
    P_FRICTION,
    P_COLLISION_GROUP,
    P_COLLISION_GROUND,
    P_COLLISION_GROUND_HEIGHT,
    P_COLLISION_STICK,
];
pub const SOURCE_PARAMS: [usize; 7] = [
    P_SOURCE_ON,
    P_SOURCE_RATE,
    P_SOURCE_IMPULSE,
    P_SOURCE_LIFE,
    P_SOURCE_VARIANCE,
    P_SOURCE_SEED,
    P_SOURCE_GROUP,
];
pub const ATTRACTOR_PARAMS: [usize; 5] = [
    P_ATTRACTOR_ON,
    P_ATTRACTOR_STRENGTH,
    P_ATTRACTOR_FALLOFF,
    P_ATTRACTOR_KILL_RADIUS,
    P_ATTRACTOR_GROUP,
];
pub const REPLICATE_PARAMS: [usize; 5] = [
    P_REPLICATE_ON,
    P_REPLICATE_COUNT,
    P_REPLICATE_OFFSET,
    P_REPLICATE_JITTER,
    P_REPLICATE_GROUP,
];
pub const COLOR_PARAMS: [usize; 4] = [P_COLOR_ON, P_COLOR_VALUE, P_COLOR_MODE, P_COLOR_GROUP];
pub const SPRITE_PARAMS: [usize; 4] = [P_SPRITE_ON, P_SPRITE_SIZE, P_SPRITE_ALPHA, P_SPRITE_GROUP];
pub const KILL_PARAMS: [usize; 4] = [P_KILL_ON, P_KILL_MODE, P_KILL_GROUP, P_KILL_EXPRESSION];
pub const AGE_PARAMS: [usize; 3] = [P_AGE_ON, P_AGE_KILL, P_AGE_GROUP];
pub const GROUP_PARAMS: [usize; 3] = [P_GROUP_ON, P_GROUP_FROM, P_GROUP_TO];
pub const WRANGLE_PARAMS: [usize; 3] = [P_WRANGLE_ON, P_WRANGLE_CODE, P_WRANGLE_GROUP];
pub const VOP_PARAMS: [usize; 3] = [P_VOP_ON, P_VOP_GRAPH, P_VOP_GROUP];
/// The VOP parameters the POP pane shows beside the graph editor; the graph
/// text itself is edited by the editor.
pub const VOP_UI_PARAMS: [usize; 2] = [P_VOP_ON, P_VOP_GROUP];

// ---- the network --------------------------------------------------------------

/// One POP network: the settings, the chain and the cache.
#[derive(Clone, Debug)]
pub struct Network {
    /// The node name, as the POP pane shows it.
    pub name: String,
    pub fps: f32,
    pub cache: String,
    pub resume: bool,
    pub write: bool,
    pub nodes: Vec<PopNode>,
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
        if values.bv(P_BIRTH_ON) {
            nodes.push(PopNode::Birth(Birth {
                rate: values.f(P_BIRTH_RATE).max(0.0),
                life: values.f(P_BIRTH_LIFE).max(0.01),
                life_variance: values.f(P_BIRTH_VARIANCE).clamp(0.0, 1.0),
                mode: if values.iv(P_BIRTH_MODE) == 1 {
                    BirthMode::Volume
                } else {
                    BirthMode::Surface
                },
                group: values.iv(P_BIRTH_GROUP).clamp(0, 2),
                radius: values.f(P_BIRTH_RADIUS).max(0.001),
            }));
        }
        if values.bv(P_SOURCE_ON) {
            nodes.push(PopNode::Source(Source {
                rate: values.f(P_SOURCE_RATE).max(0.0),
                impulse: values.f(P_SOURCE_IMPULSE),
                life: values.f(P_SOURCE_LIFE).max(0.01),
                life_variance: values.f(P_SOURCE_VARIANCE).clamp(0.0, 1.0),
                seed: values.iv(P_SOURCE_SEED),
                group: GroupFilter::from_index(values.iv(P_SOURCE_GROUP)),
            }));
        }
        if values.bv(P_EMIT_ON) {
            nodes.push(PopNode::EmitVelocity(EmitVelocity {
                mode: match values.iv(P_EMIT_MODE) {
                    1 => EmitMode::Cone,
                    2 => EmitMode::Inherit,
                    _ => EmitMode::Normal,
                },
                speed: values.f(P_EMIT_SPEED),
                cone_angle: values.f(P_EMIT_CONE).clamp(0.0, 180.0),
            }));
        }
        if values.bv(P_FORCE_ON) {
            nodes.push(PopNode::Force(Force {
                gravity: vector(values, P_GRAVITY),
                wind: vector(values, P_WIND),
                drag: values.f(P_DRAG).max(0.0),
                group: GroupFilter::from_index(values.iv(P_FORCE_GROUP)),
                wind_noise: values.f(P_FORCE_WIND_NOISE).max(0.0),
                wind_scale: values.f(P_FORCE_WIND_SCALE).max(0.001),
                seed: values.iv(P_FORCE_SEED).max(0),
                vortex: values.f(P_VORTEX),
                vortex_axis: vector(values, P_VORTEX_AXIS).normalize_or(Vec3::Y),
                vortex_center: vector(values, P_VORTEX_CENTER),
            }));
        }
        if values.bv(P_ATTRACTOR_ON) {
            nodes.push(PopNode::Attractor(Attractor {
                strength: values.f(P_ATTRACTOR_STRENGTH),
                falloff: values.f(P_ATTRACTOR_FALLOFF).max(0.0),
                kill_radius: values.f(P_ATTRACTOR_KILL_RADIUS).max(0.0),
                group: GroupFilter::from_index(values.iv(P_ATTRACTOR_GROUP)),
            }));
        }
        if values.bv(P_REPLICATE_ON) {
            nodes.push(PopNode::Replicate(Replicate {
                count: values.iv(P_REPLICATE_COUNT).clamp(1, 16),
                offset: vector(values, P_REPLICATE_OFFSET),
                jitter: values.f(P_REPLICATE_JITTER).max(0.0),
                group: GroupFilter::from_index(values.iv(P_REPLICATE_GROUP)),
            }));
        }
        if values.bv(P_COLLISION_ON) {
            nodes.push(PopNode::Collision(Collision {
                mode: if values.iv(P_COLLISION_MODE) == 1 {
                    CollisionMode::Slide
                } else {
                    CollisionMode::Kill
                },
                bounce: values.f(P_BOUNCE).clamp(0.0, 0.95),
                friction: values.f(P_FRICTION).clamp(0.0, 1.0),
                group: GroupFilter::from_index(values.iv(P_COLLISION_GROUP)),
                ground: values.bv(P_COLLISION_GROUND),
                ground_height: values.f(P_COLLISION_GROUND_HEIGHT),
                stick: values.bv(P_COLLISION_STICK),
            }));
        }
        if values.bv(P_AGE_ON) {
            nodes.push(PopNode::Age(Age {
                increment: true,
                kill: values.bv(P_AGE_KILL),
                group: GroupFilter::from_index(values.iv(P_AGE_GROUP)),
            }));
        }
        if values.bv(P_COLOR_ON) {
            nodes.push(PopNode::Color(Color {
                color: vector(values, P_COLOR_VALUE),
                mode: match values.iv(P_COLOR_MODE) {
                    1 => ColorMode::Add,
                    2 => ColorMode::Multiply,
                    _ => ColorMode::Set,
                },
                group: GroupFilter::from_index(values.iv(P_COLOR_GROUP)),
            }));
        }
        if values.bv(P_SPRITE_ON) {
            nodes.push(PopNode::Sprite(Sprite {
                size: values.f(P_SPRITE_SIZE).max(0.001),
                alpha: values.f(P_SPRITE_ALPHA).clamp(0.0, 1.0),
                group: GroupFilter::from_index(values.iv(P_SPRITE_GROUP)),
            }));
        }
        if values.bv(P_KILL_ON) {
            nodes.push(PopNode::Kill(Kill {
                mode: match values.iv(P_KILL_MODE) {
                    1 => KillMode::Life,
                    2 => KillMode::Expression,
                    _ => KillMode::Group,
                },
                group: GroupFilter::from_index(values.iv(P_KILL_GROUP)),
                expression: values.string(P_KILL_EXPRESSION).to_string(),
            }));
        }
        if values.bv(P_GROUP_ON) {
            nodes.push(PopNode::Group(Group {
                from: GroupFilter::from_index(values.iv(P_GROUP_FROM)),
                to: values.iv(P_GROUP_TO).clamp(0, 1) as u8,
            }));
        }
        if values.bv(P_WRANGLE_ON) {
            nodes.push(PopNode::Wrangle(Wrangle {
                code: values.string(P_WRANGLE_CODE).to_string(),
                group: GroupFilter::from_index(values.iv(P_WRANGLE_GROUP)),
            }));
        }
        if values.bv(P_VOP_ON) {
            nodes.push(PopNode::Vop(Vop {
                graph: values.string(P_VOP_GRAPH).to_string(),
                group: GroupFilter::from_index(values.iv(P_VOP_GROUP)),
            }));
        }
        Self {
            name: values.string(P_NAME).to_string(),
            fps: values.f(P_FPS).clamp(1.0, 240.0),
            cache: values.string(P_CACHE).to_string(),
            resume: values.bv(P_RESUME),
            write: values.bv(P_WRITE),
            nodes,
        }
    }

    pub fn node(&self, tag: &str) -> Option<&PopNode> {
        self.nodes.iter().find(|node| node.tag() == tag)
    }

    pub fn dt(&self) -> f32 {
        1.0 / self.fps.max(1.0)
    }

    /// Advance the stream one frame. The chain runs in creation order: Birth,
    /// Emit Velocity, Force, Collision, Age, Group, Wrangle, VOP.
    pub fn step(&self, state: &mut PopState, frame: i32, source: &Geometry, collision: &Geometry) {
        let dt = self.dt();
        state.volumes = source
            .volumes
            .iter()
            .chain(collision.volumes.iter())
            .cloned()
            .collect();
        if let Some(PopNode::Birth(settings)) = self.node("Birth") {
            self.birth(state, settings, dt, source);
        }
        if let Some(PopNode::Source(settings)) = self.node("Source") {
            self.source(state, settings, dt, source);
        }
        if let Some(node) = self.node("EmitVelocity") {
            self.emit(state, node, dt);
        }
        if let Some(PopNode::Force(settings)) = self.node("Force") {
            for particle in &mut state.particles {
                if !settings.group.accepts(particle.group) {
                    continue;
                }
                if particle.stuck {
                    continue;
                }
                let mut force = settings.gravity + settings.wind;
                if settings.wind_noise > 0.0 {
                    let time = frame as f32 / self.fps.max(1.0);
                    let p = particle.position * settings.wind_scale
                        + Vec3::splat(settings.seed as f32 * 0.37);
                    force += Vec3::new(
                        (p.x * 1.7 + time * 2.1 + p.y * 0.9).sin(),
                        (p.z * 1.3 + time * 1.7 + p.x * 0.4).cos() * 0.5,
                        (p.y * 1.9 + time * 1.3 + p.z * 0.7).sin(),
                    ) * settings.wind_noise;
                }
                if settings.vortex != 0.0 {
                    let offset = particle.position - settings.vortex_center;
                    let axis = settings.vortex_axis.normalize_or(Vec3::Y);
                    let inward = axis.cross(offset).cross(axis);
                    force += axis.cross(inward) * settings.vortex + inward * settings.vortex * 0.15;
                }
                particle.velocity += force * dt;
                if settings.drag > 0.0 {
                    particle.velocity *= (1.0 - (settings.drag * dt).clamp(0.0, 1.0)).max(0.0);
                }
            }
        }
        if let Some(PopNode::Attractor(settings)) = self.node("Attractor") {
            for particle in &mut state.particles {
                if !settings.group.accepts(particle.group) || particle.stuck {
                    continue;
                }
                let offset = -particle.position;
                let distance = offset.length();
                if settings.kill_radius > 0.0 && distance <= settings.kill_radius {
                    particle.life = 0.0;
                    particle.age = particle.age.max(particle.life);
                    continue;
                }
                if distance > 1e-5 {
                    let falloff = (1.0 + settings.falloff * distance * distance).max(1.0);
                    particle.velocity += offset / distance * (settings.strength / falloff) * dt;
                }
            }
            state.particles.retain(|particle| particle.alive());
        }
        if let Some(PopNode::Replicate(settings)) = self.node("Replicate") {
            let mut next = Vec::with_capacity(state.particles.len());
            let mut next_id = state.next_id;
            for mut particle in state.particles.drain(..) {
                if particle.replicated || !settings.group.accepts(particle.group) {
                    next.push(particle);
                    continue;
                }
                particle.replicated = true;
                let base = particle.clone();
                next.push(particle);
                for copy in 1..settings.count.max(1) {
                    let seed = next_id.wrapping_mul(2_654_435_761).wrapping_add(17);
                    let jitter = Vec3::new(
                        random01(seed) - 0.5,
                        random01(seed.wrapping_add(1)) - 0.5,
                        random01(seed.wrapping_add(2)) - 0.5,
                    ) * settings.jitter;
                    let mut clone = base.clone();
                    clone.id = next_id;
                    clone.position = base.position + settings.offset * copy as f32 + jitter;
                    clone.replicated = true;
                    clone.stuck = false;
                    next.push(clone);
                    next_id += 1;
                }
            }
            state.next_id = next_id;
            state.particles = next;
        }
        // The solver's own step: the chain has set the velocities, so move the
        // particles once before the collision pass sees them.
        for particle in &mut state.particles {
            if !particle.stuck {
                particle.position += particle.velocity * dt;
            }
        }
        if let Some(PopNode::Collision(settings)) = self.node("Collision") {
            self.collide(state, settings, collision);
        }
        if let Some(PopNode::Age(settings)) = self.node("Age") {
            if settings.increment {
                for particle in &mut state.particles {
                    if !settings.group.accepts(particle.group) {
                        continue;
                    }
                    particle.age += dt;
                }
            }
            if settings.kill {
                state
                    .particles
                    .retain(|particle| !settings.group.accepts(particle.group) || particle.alive());
            }
        }
        if let Some(node) = self.node("Kill") {
            if let PopNode::Kill(settings) = node {
                self.kill(state, frame, settings);
            }
        }
        if let Some(PopNode::Color(settings)) = self.node("Color") {
            for particle in &mut state.particles {
                if !settings.group.accepts(particle.group) {
                    continue;
                }
                particle.color = match settings.mode {
                    ColorMode::Set => settings.color,
                    ColorMode::Add => particle.color + settings.color,
                    ColorMode::Multiply => particle.color * settings.color,
                };
            }
        }
        if let Some(PopNode::Sprite(settings)) = self.node("Sprite") {
            for particle in &mut state.particles {
                if !settings.group.accepts(particle.group) {
                    continue;
                }
                particle.radius = settings.size * 0.5;
                particle.alpha = settings.alpha;
                particle.sprite = true;
            }
        }
        if let Some(PopNode::Group(settings)) = self.node("Group") {
            for particle in &mut state.particles {
                if settings.from.accepts(particle.group) {
                    particle.group = settings.to;
                }
            }
        }
        if let Some(PopNode::Wrangle(settings)) = self.node("Wrangle") {
            self.wrangle(state, frame, settings);
        }
        if let Some(PopNode::Vop(settings)) = self.node("Vop") {
            self.vop(state, frame, settings);
        }
        state.frame = frame;
    }

    /// Run the Wrangle snippet over the particle stream as point geometry.
    /// The particle fields and attributes are exposed as `@P`, `@v`, `@N`,
    /// `@Cd`, `@age`, `@life`, `@group`, `@mass` and `@radius`; accepted
    /// particles get their edits back. A compile or runtime error leaves the
    /// particles unchanged and is reported to the POP pane.
    fn wrangle(&self, state: &mut PopState, frame: i32, settings: &Wrangle) {
        self.run_particle_vex(state, frame, &settings.code, settings.group);
    }

    /// Compile the VOP network to VEX and run it through the same particle
    /// path as the Wrangle. A graph error, VEX error or runtime error leaves
    /// the particles unchanged and is reported to the POP pane.
    fn vop(&self, state: &mut PopState, frame: i32, settings: &Vop) {
        WRANGLE_ERROR.with(|slot| *slot.borrow_mut() = None);
        if state.particles.is_empty() {
            return;
        }
        let code = crate::pop_vop::Graph::parse(&settings.graph).and_then(|graph| graph.compile());
        match code {
            Ok(code) => self.run_particle_vex(state, frame, &code, settings.group),
            Err(error) => {
                WRANGLE_ERROR.with(|slot| {
                    *slot.borrow_mut() = Some(format!("Wrangle: {error}"));
                });
            }
        }
    }

    fn run_particle_vex(&self, state: &mut PopState, frame: i32, code: &str, group: GroupFilter) {
        WRANGLE_ERROR.with(|slot| *slot.borrow_mut() = None);
        if code.trim().is_empty() || state.particles.is_empty() {
            return;
        }
        let mut geometry = state_to_geometry(state);
        // Volume bindings: each carried volume field is sampled at the
        // particle position as a read-only float attribute, so a POP snippet
        // can read `@density` directly as well as through `volumesample()`.
        for volume in &state.volumes {
            let name = volume.name.trim();
            if name.is_empty()
                || geometry.attributes.floats.contains_key(name)
                || geometry.attributes.vectors.contains_key(name)
            {
                continue;
            }
            let column: Vec<f32> = geometry
                .positions
                .iter()
                .map(|position| volume.sample(*position))
                .collect();
            geometry.attributes.floats.insert(name.to_string(), column);
        }
        crate::vex::set_frame(frame as f32);
        let result = match crate::vex::run_mode(code, &geometry, crate::vex::RunMode::Points) {
            Ok(result) => result,
            Err(error) => {
                WRANGLE_ERROR.with(|slot| {
                    *slot.borrow_mut() = Some(format!("Wrangle: {error}"));
                });
                return;
            }
        };
        let count = state.particles.len().min(result.point_count());
        for (index, particle) in state.particles.iter_mut().enumerate().take(count) {
            if !group.accepts(particle.group) {
                continue;
            }
            let position = result.positions[index];
            if position.is_finite() {
                particle.position = position;
            }
            if let Some(color) = result.colors.get(index).filter(|color| color.is_finite()) {
                particle.color = *color;
            }
            if let Some(normal) = result
                .normals
                .get(index)
                .filter(|normal| normal.is_finite())
            {
                particle.normal = *normal;
            }
            if let Some(velocity) = result
                .attributes
                .vectors
                .get("v")
                .and_then(|values| values.get(index))
                .filter(|velocity| velocity.is_finite())
            {
                particle.velocity = *velocity;
            }
            let float = |name: &str| {
                result
                    .attributes
                    .floats
                    .get(name)
                    .and_then(|values| values.get(index))
                    .copied()
                    .filter(|value| value.is_finite())
            };
            if let Some(age) = float("age") {
                particle.age = age.max(0.0);
            }
            if let Some(life) = float("life") {
                particle.life = life.max(0.01);
            }
            if let Some(group) = float("group") {
                particle.group = u8::from(group >= 0.5);
            }
            if let Some(mass) = float("mass") {
                particle.mass = mass.max(0.0);
            }
            if let Some(radius) = float("radius") {
                particle.radius = radius.max(0.0);
            }
        }
    }

    fn birth(&self, state: &mut PopState, settings: &Birth, dt: f32, source: &Geometry) {
        if source.positions.is_empty() {
            return;
        }
        state.birth_remainder += settings.rate * dt;
        let count = state.birth_remainder.floor() as u32;
        state.birth_remainder -= count as f32;
        for _ in 0..count {
            let id = state.next_id;
            state.next_id += 1;
            let (position, normal, source_velocity) = sample_source(source, settings, id);
            let spread = random01(id.wrapping_mul(2).wrapping_add(11));
            let life = (settings.life * (1.0 + (spread - 0.5) * settings.life_variance)).max(0.01);
            let group = match settings.group {
                0 => 0,
                1 => 1,
                _ => (id % 2) as u8,
            };
            let color = if group == 0 {
                Vec3::new(0.35, 0.62, 1.0)
            } else {
                Vec3::new(1.0, 0.62, 0.28)
            };
            state.particles.push(Particle {
                id,
                position,
                velocity: Vec3::ZERO,
                age: 0.0,
                life,
                group,
                mass: 1.0,
                radius: settings.radius,
                color,
                normal,
                source_velocity,
                emitted: false,
                stuck: false,
                replicated: false,
                alpha: 1.0,
                sprite: false,
            });
        }
    }

    fn emit(&self, state: &mut PopState, node: &PopNode, _dt: f32) {
        let PopNode::EmitVelocity(settings) = node else {
            return;
        };
        for particle in &mut state.particles {
            // Only newborn particles get the emit velocity; an older particle
            // keeps the velocity the previous frames gave it.
            if particle.emitted {
                continue;
            }
            let normal = particle.normal.normalize_or(Vec3::Y);
            particle.emitted = true;
            particle.velocity = match settings.mode {
                EmitMode::Normal => normal * settings.speed,
                EmitMode::Inherit => particle.source_velocity,
                EmitMode::Cone => {
                    let spread = settings.cone_angle.to_radians()
                        * random01(particle.id.wrapping_mul(3).wrapping_add(5)).sqrt();
                    let around = random01(particle.id.wrapping_mul(7).wrapping_add(3))
                        * std::f32::consts::TAU;
                    let (u, w) = basis(normal);
                    let direction = normal * spread.cos()
                        + (u * around.cos() + w * around.sin()) * spread.sin();
                    direction.normalize_or(normal) * settings.speed
                }
            };
        }
    }

    fn source(&self, state: &mut PopState, settings: &Source, dt: f32, source: &Geometry) {
        for particle in &mut state.particles {
            if settings.group.accepts(particle.group) {
                particle.age += dt;
            }
        }
        state
            .particles
            .retain(|particle| !settings.group.accepts(particle.group) || particle.alive());
        if source.positions.is_empty() {
            return;
        }
        state.birth_remainder += settings.rate * dt;
        let count = state.birth_remainder.floor() as u32;
        state.birth_remainder -= count as f32;
        let sampler = Birth {
            rate: settings.rate,
            life: settings.life,
            life_variance: settings.life_variance,
            mode: BirthMode::Surface,
            group: 0,
            radius: 0.05,
        };
        for _ in 0..count {
            let id = state.next_id;
            state.next_id += 1;
            let seed = settings.seed.max(0) as u32;
            let (position, normal, _) =
                sample_source(source, &sampler, id.wrapping_add(seed.wrapping_mul(9973)));
            let spread = random01(id.wrapping_mul(2).wrapping_add(seed).wrapping_add(11));
            let life = (settings.life * (1.0 + (spread - 0.5) * settings.life_variance)).max(0.01);
            let group = match settings.group {
                GroupFilter::Only(group) => group,
                GroupFilter::All => (id % 2) as u8,
            };
            let color = if group == 0 {
                Vec3::new(0.35, 0.62, 1.0)
            } else {
                Vec3::new(1.0, 0.62, 0.28)
            };
            state.particles.push(Particle {
                id,
                position,
                velocity: normal.normalize_or(Vec3::Y) * settings.impulse,
                age: 0.0,
                life,
                group,
                mass: 1.0,
                radius: 0.05,
                color,
                normal,
                source_velocity: Vec3::ZERO,
                emitted: true,
                stuck: false,
                replicated: false,
                alpha: 1.0,
                sprite: false,
            });
        }
    }

    fn kill(&self, state: &mut PopState, frame: i32, settings: &Kill) {
        match settings.mode {
            KillMode::Group => {
                state
                    .particles
                    .retain(|particle| !settings.group.accepts(particle.group));
            }
            KillMode::Life => {
                state
                    .particles
                    .retain(|particle| !settings.group.accepts(particle.group) || particle.alive());
            }
            KillMode::Expression => {
                let code = settings.expression.trim();
                if code.is_empty() || state.particles.is_empty() {
                    return;
                }
                let mut geometry = state_to_geometry(state);
                geometry
                    .attributes
                    .floats
                    .insert("kill".to_string(), vec![0.0; state.particles.len()]);
                crate::vex::set_frame(frame as f32);
                let killed =
                    match crate::vex::run_mode(code, &geometry, crate::vex::RunMode::Points) {
                        Ok(result) => result
                            .attributes
                            .floats
                            .get("kill")
                            .cloned()
                            .unwrap_or_default(),
                        Err(error) => {
                            WRANGLE_ERROR.with(|slot| {
                                *slot.borrow_mut() = Some(format!("Kill: {error}"));
                            });
                            return;
                        }
                    };
                let mut index = 0usize;
                state.particles.retain(|particle| {
                    let dead = settings.group.accepts(particle.group)
                        && killed.get(index).copied().unwrap_or(0.0) >= 0.5;
                    index += 1;
                    !dead
                });
            }
        }
    }

    fn collide(&self, state: &mut PopState, settings: &Collision, collision: &Geometry) {
        let colliders = colliders_from_geometry(Some(collision));
        if colliders.is_empty() && !settings.ground {
            return;
        }
        let mut keep: Vec<Particle> = Vec::with_capacity(state.particles.len());
        for particle in state.particles.drain(..) {
            if !settings.group.accepts(particle.group) || particle.stuck {
                keep.push(particle);
                continue;
            }
            let mut hit = false;
            let mut position = particle.position;
            let mut velocity = particle.velocity;
            if settings.ground && position.y - particle.radius <= settings.ground_height {
                position.y = settings.ground_height + particle.radius;
                if velocity.y < 0.0 {
                    velocity.y = -velocity.y * settings.bounce;
                }
                let grip = settings.friction.clamp(0.0, 1.0);
                velocity.x *= 1.0 - grip;
                velocity.z *= 1.0 - grip;
                hit = true;
            }
            for collider in &colliders {
                let (resolved, resolved_velocity, touched) = collider.resolve(
                    position,
                    velocity,
                    particle.radius,
                    settings.bounce,
                    settings.friction,
                );
                if touched {
                    position = resolved;
                    velocity = resolved_velocity;
                    hit = true;
                }
            }
            if !hit {
                keep.push(particle);
                continue;
            }
            match settings.mode {
                CollisionMode::Kill => {}
                CollisionMode::Slide => {
                    let mut particle = particle;
                    particle.position = position;
                    if settings.stick {
                        particle.velocity = Vec3::ZERO;
                        particle.stuck = true;
                    } else {
                        particle.velocity = velocity;
                    }
                    keep.push(particle);
                }
            }
        }
        state.particles = keep;
    }
}

/// A deterministic pseudo-random number in [0, 1) from an integer seed.
fn random01(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    x ^= x >> 16;
    x = x.wrapping_mul(2_246_822_519);
    x ^= x >> 13;
    x = x.wrapping_mul(3_266_489_917);
    x ^= x >> 16;
    (x & 0xFF_FFFF) as f32 / 16_777_215.0
}

/// Two unit vectors that square up with `normal`.
fn basis(normal: Vec3) -> (Vec3, Vec3) {
    let helper = if normal.y.abs() < 0.9 {
        Vec3::Y
    } else {
        Vec3::X
    };
    let u = normal.cross(helper).normalize_or(Vec3::X);
    let w = normal.cross(u).normalize_or(Vec3::Z);
    (u, w)
}

/// One birth position, its normal and the source velocity it inherits.
fn sample_source(source: &Geometry, settings: &Birth, id: u32) -> (Vec3, Vec3, Vec3) {
    let count = source.positions.len();
    let normal_at = |index: usize| {
        source
            .normals
            .get(index)
            .copied()
            .unwrap_or(Vec3::Y)
            .normalize_or(Vec3::Y)
    };
    let velocity_at = |index: usize| {
        source
            .attributes
            .vectors
            .get("v")
            .and_then(|values| values.get(index))
            .copied()
            .unwrap_or(Vec3::ZERO)
    };
    match settings.mode {
        BirthMode::Surface => {
            let index = (random01(id.wrapping_mul(2).wrapping_add(1)) * count as f32)
                .floor()
                .min(count as f32 - 1.0) as usize;
            let normal = normal_at(index);
            let position = source.positions[index] + normal * 1e-3;
            (position, normal, velocity_at(index))
        }
        BirthMode::Volume => {
            let radii = source.attributes.floats.get("radius");
            if let Some(radii) =
                radii.filter(|radii| radii.len() == count && radii.iter().any(|r| *r > 0.0))
            {
                let index = (random01(id.wrapping_mul(2).wrapping_add(1)) * count as f32)
                    .floor()
                    .min(count as f32 - 1.0) as usize;
                let radius = radii[index].max(0.0);
                let direction = Vec3::new(
                    random01(id.wrapping_mul(11).wrapping_add(3)) * 2.0 - 1.0,
                    random01(id.wrapping_mul(11).wrapping_add(5)) * 2.0 - 1.0,
                    random01(id.wrapping_mul(11).wrapping_add(7)) * 2.0 - 1.0,
                )
                .normalize_or(Vec3::Y);
                let distance = radius * random01(id.wrapping_mul(13).wrapping_add(9)).cbrt();
                let position = source.positions[index] + direction * distance;
                (position, direction, velocity_at(index))
            } else {
                let mut minimum = Vec3::splat(f32::MAX);
                let mut maximum = Vec3::splat(f32::MIN);
                for position in &source.positions {
                    minimum = minimum.min(*position);
                    maximum = maximum.max(*position);
                }
                let mix = |index: u32, low: f32, high: f32| {
                    low + (high - low) * random01(id.wrapping_mul(17).wrapping_add(index))
                };
                (
                    Vec3::new(
                        mix(1, minimum.x, maximum.x),
                        mix(3, minimum.y, maximum.y),
                        mix(5, minimum.z, maximum.z),
                    ),
                    Vec3::Y,
                    Vec3::ZERO,
                )
            }
        }
    }
}

// ---- cache --------------------------------------------------------------------

pub fn state_path(directory: &str, frame: i32) -> PathBuf {
    Path::new(directory).join(format!("pop.{frame:04}.pop"))
}

pub fn save_state(directory: &str, state: &PopState) -> Result<(), String> {
    let path = state_path(directory, state.frame);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("POP Network could not make {}: {error}", parent.display()))?;
    }
    let text = serde_json::to_string(state).map_err(|error| {
        format!(
            "POP Network could not encode frame {}: {error}",
            state.frame
        )
    })?;
    std::fs::write(&path, text)
        .map_err(|error| format!("POP Network could not write {}: {error}", path.display()))
}

pub fn load_state(directory: &str, frame: i32) -> Result<PopState, String> {
    let path = state_path(directory, frame);
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("POP Network could not read {}: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| {
        format!(
            "POP Network found a damaged state file {}: {error}",
            path.display()
        )
    })
}

/// The newest saved state at or before `frame`.
pub fn latest_state(directory: &str, frame: i32) -> Option<(i32, PopState)> {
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
    pub state: PopState,
    pub resumed_from: Option<i32>,
    pub stepped: i32,
}

/// Simulate up to `target`, resuming from the newest saved state when requested.
pub fn cook(
    network: &Network,
    source: &Geometry,
    collision: &Geometry,
    target: i32,
) -> Result<Cook, String> {
    let target = target.max(1);
    if (network.write || network.resume) && network.cache.trim().is_empty() {
        return Err(
            "POP Network has no cache path; set one, or turn Write and Resume off".to_string(),
        );
    }
    let resumed = if network.resume {
        latest_state(&network.cache, target)
    } else {
        None
    };
    let (mut state, resumed_from) = match resumed {
        Some((frame, state)) => (state, Some(frame)),
        None => (PopState::empty(), None),
    };
    let mut stepped = 0;
    if network.write && resumed_from.is_none() {
        save_state(&network.cache, &state)?;
    }
    while state.frame < target {
        let frame = state.frame + 1;
        network.step(&mut state, frame, source, collision);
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

/// The SOP output: one point per particle, with `age`, `life`, `id`, `v`,
/// `group`, `mass`, `radius`, `Cd` and `N`.
pub fn state_to_geometry(state: &PopState) -> Geometry {
    let count = state.particles.len();
    let mut out = Geometry::with_capacity(count, 0);
    let mut age = Vec::with_capacity(count);
    let mut life = Vec::with_capacity(count);
    let mut ids = Vec::with_capacity(count);
    let mut groups = Vec::with_capacity(count);
    let mut masses = Vec::with_capacity(count);
    let mut radii = Vec::with_capacity(count);
    let mut velocities = Vec::with_capacity(count);
    let mut normals = Vec::with_capacity(count);
    let mut stuck = Vec::with_capacity(count);
    let mut alpha = Vec::with_capacity(count);
    let mut sprite = Vec::with_capacity(count);
    let mut replicated = Vec::with_capacity(count);
    for particle in &state.particles {
        out.add_point(
            particle.position,
            particle.normal,
            particle.color,
            particle.radius,
        );
        age.push(particle.age);
        life.push(particle.life);
        ids.push(particle.id as f32);
        groups.push(particle.group as f32);
        masses.push(particle.mass);
        radii.push(particle.radius);
        velocities.push(particle.velocity);
        normals.push(particle.normal);
        stuck.push(if particle.stuck { 1.0 } else { 0.0 });
        alpha.push(particle.alpha);
        sprite.push(if particle.sprite { 1.0 } else { 0.0 });
        replicated.push(if particle.replicated { 1.0 } else { 0.0 });
    }
    out.attributes.floats.insert("age".to_string(), age);
    out.attributes.floats.insert("life".to_string(), life);
    out.attributes.floats.insert("id".to_string(), ids);
    out.attributes.floats.insert("group".to_string(), groups);
    out.attributes.floats.insert("mass".to_string(), masses);
    out.attributes.floats.insert("radius".to_string(), radii);
    out.attributes.floats.insert("stuck".to_string(), stuck);
    out.attributes.floats.insert("alpha".to_string(), alpha);
    out.attributes.floats.insert("sprite".to_string(), sprite);
    out.attributes
        .floats
        .insert("replicated".to_string(), replicated);
    out.attributes.vectors.insert("v".to_string(), velocities);
    out.attributes.vectors.insert("N".to_string(), normals);
    out.volumes = state.volumes.clone();
    out.detail_attributes
        .floats
        .insert("pop_frame".to_string(), vec![state.frame as f32]);
    out.detail_attributes
        .floats
        .insert("pop_particles".to_string(), vec![count as f32]);
    out
}

/// The node entry point: input 0 is the birth source, input 1 the collision
/// geometry, and the state is kept for the POP pane.
pub fn evaluate(inputs: &[Option<&Geometry>], values: &Values) -> Geometry {
    let network = Network::from_values(values);
    let empty = Geometry::new();
    let source = inputs.first().and_then(|input| *input).unwrap_or(&empty);
    let collision = inputs.get(1).and_then(|input| *input).unwrap_or(&empty);
    let target = values.iv(P_FRAME).max(1);
    WRANGLE_ERROR.with(|slot| *slot.borrow_mut() = None);
    match cook(&network, source, collision, target) {
        Ok(cook) => {
            LAST_STATE.with(|state| *state.borrow_mut() = Some(cook.state.clone()));
            clear_last_error();
            if let Some(error) = WRANGLE_ERROR.with(|slot| slot.borrow().clone()) {
                record_error(&error);
            }
            let mut geometry = state_to_geometry(&cook.state);
            geometry.detail_attributes.floats.insert(
                "pop_resumed".to_string(),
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

    fn values(overrides: &[(usize, Value)]) -> Values {
        let mut values = Values(vec![
            Value::Text("pop".to_string()),
            Value::Float(24.0),
            Value::Bool(true),
            Value::Float(24.0),
            Value::Float(1.0),
            Value::Float(0.0),
            Value::Int(0),
            Value::Int(0),
            Value::Float(0.05),
            Value::Bool(true),
            Value::Int(0),
            Value::Float(2.0),
            Value::Float(30.0),
            Value::Bool(true),
            Value::Vec3(Vec3::new(0.0, -9.8, 0.0)),
            Value::Vec3(Vec3::ZERO),
            Value::Float(0.0),
            Value::Int(0),
            Value::Bool(false),
            Value::Int(0),
            Value::Float(0.2),
            Value::Float(0.5),
            Value::Int(0),
            Value::Bool(true),
            Value::Bool(true),
            Value::Int(0),
            Value::Bool(false),
            Value::Int(0),
            Value::Int(1),
            Value::Text(String::new()),
            Value::Bool(false),
            Value::Bool(false),
            Value::Int(40),
            Value::Bool(false),
            Value::Text(String::new()),
            Value::Int(0),
            Value::Bool(false),
            Value::Text(crate::pop_vop::default_graph_text()),
            Value::Int(0),
        ]);
        let defaults = crate::nodes::defaults(crate::nodes::NodeKind::PopNetwork);
        while values.0.len() < defaults.0.len() {
            values.0.push(defaults.0[values.0.len()].clone());
        }
        for (index, value) in overrides {
            values.0[*index] = value.clone();
        }
        values
    }

    fn source_grid() -> Geometry {
        let mut geometry = Geometry::new();
        for x in 0..3 {
            for z in 0..3 {
                geometry.add_point(
                    Vec3::new(x as f32 - 1.0, 2.0, z as f32 - 1.0),
                    Vec3::Y,
                    Vec3::ONE,
                    1.0,
                );
            }
        }
        geometry
    }

    fn run(overrides: &[(usize, Value)], frames: i32) -> PopState {
        let network = Network::from_values(&values(overrides));
        cook(&network, &source_grid(), &Geometry::new(), frames)
            .expect("cook")
            .state
    }

    #[test]
    fn birth_follows_the_rate() {
        let state = run(&[], 24);
        assert!(
            (23..=24).contains(&state.particles.len()),
            "24 frames at 24 particles per second give about 24, got {}",
            state.particles.len()
        );
        assert!(state.particles.iter().all(|p| p.life > 0.0));
    }

    #[test]
    fn emit_velocity_uses_the_source_normal() {
        let state = run(&[(P_GRAVITY, Value::Vec3(Vec3::ZERO))], 2);
        assert!(state.particles.iter().all(|p| {
            p.velocity.y > 1.9 && p.velocity.x.abs() < 1e-4 && p.velocity.z.abs() < 1e-4
        }));
    }

    #[test]
    fn force_pulls_the_particles_down() {
        let falling = run(&[], 24);
        let floating = run(&[(P_GRAVITY, Value::Vec3(Vec3::ZERO))], 24);
        let low = falling
            .particles
            .iter()
            .map(|p| p.position.y)
            .fold(f32::MAX, f32::min);
        assert!(low < 1.0, "gravity must pull a particle down, lowest {low}");
        assert!(
            floating
                .particles
                .iter()
                .all(|p| p.position.y >= 2.0 - 1e-3),
            "without gravity nothing falls"
        );
    }

    #[test]
    fn age_kills_the_particles() {
        let state = run(&[], 40);
        // life is 1 second, so after 40 frames at 24 fps the early ones are gone.
        assert!(state.particles.len() < 30, "{} left", state.particles.len());
        assert!(state.particles.iter().all(|p| p.age < p.life));
    }

    #[test]
    fn a_collision_kills_or_slides() {
        let floor = {
            let mut geometry = Geometry::new();
            geometry.add_point(Vec3::new(0.0, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
            let mut extents = std::collections::BTreeMap::new();
            extents.insert("extent".to_string(), vec![Vec3::new(4.0, 0.1, 4.0)]);
            geometry.attributes.vectors = extents;
            geometry
        };
        let network = Network::from_values(&values(&[(P_COLLISION_ON, Value::Bool(true))]));
        let killed = cook(&network, &source_grid(), &floor, 60)
            .expect("kill")
            .state;
        assert!(
            killed.particles.iter().all(|p| p.position.y > -0.05),
            "a killed particle must not pass the floor"
        );
        let sliding = Network::from_values(&values(&[
            (P_COLLISION_ON, Value::Bool(true)),
            (P_COLLISION_MODE, Value::Int(1)),
        ]));
        let slid = cook(&sliding, &source_grid(), &floor, 60)
            .expect("slide")
            .state;
        assert!(!slid.particles.is_empty(), "sliding particles stay alive");
        assert!(slid.particles.iter().all(|p| p.position.y >= -0.05));
    }

    #[test]
    fn a_group_filter_treats_two_groups_differently() {
        let state = run(
            &[
                (P_BIRTH_GROUP, Value::Int(2)),
                (P_EMIT_SPEED, Value::Float(0.0)),
                (P_FORCE_GROUP, Value::Int(1)),
                (P_AGE_ON, Value::Bool(false)),
            ],
            20,
        );
        let zero: Vec<&Particle> = state.particles.iter().filter(|p| p.group == 0).collect();
        let one: Vec<&Particle> = state.particles.iter().filter(|p| p.group == 1).collect();
        assert!(!zero.is_empty() && !one.is_empty());
        let lowest = zero.iter().map(|p| p.position.y).fold(f32::MAX, f32::min);
        assert!(lowest < 1.0, "group 0 is pulled down, lowest {lowest}");
        assert!(
            zero.iter().all(|p| p.position.y < 2.001),
            "group 0 never rises"
        );
        assert!(
            one.iter().all(|p| p.position.y >= 2.0 - 1e-3),
            "group 1 is not pulled down"
        );
    }

    #[test]
    fn the_group_node_moves_particles() {
        let state = run(
            &[(P_GROUP_ON, Value::Bool(true)), (P_GROUP_TO, Value::Int(1))],
            8,
        );
        assert!(!state.particles.is_empty());
        assert!(state.particles.iter().all(|p| p.group == 1));
    }

    #[test]
    fn a_resumed_cook_matches_a_fresh_one_bit_for_bit() {
        let network = Network::from_values(&values(&[]));
        let source = source_grid();
        let fresh = cook(&network, &source, &Geometry::new(), 40).expect("fresh");
        let directory =
            std::env::temp_dir().join(format!("stream-pop-resume-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let cache = directory.to_string_lossy().to_string();
        let mut writer = Network::from_values(&values(&[]));
        writer.cache = cache.clone();
        writer.write = true;
        cook(&writer, &source, &Geometry::new(), 20).expect("first half");
        let mut reader = Network::from_values(&values(&[]));
        reader.cache = cache.clone();
        reader.resume = true;
        let resumed = cook(&reader, &source, &Geometry::new(), 40).expect("resume");
        assert_eq!(resumed.resumed_from, Some(20));
        assert_eq!(resumed.stepped, 20);
        assert_eq!(
            serde_json::to_string(&fresh.state).expect("fresh json"),
            serde_json::to_string(&resumed.state).expect("resumed json")
        );
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_bridge_writes_the_particle_attributes() {
        let state = run(&[], 6);
        let geometry = state_to_geometry(&state);
        assert_eq!(geometry.point_count(), state.particles.len());
        for name in ["age", "life", "id", "group", "mass", "radius"] {
            assert_eq!(
                geometry.attributes.floats[name].len(),
                geometry.point_count()
            );
        }
        for name in ["v", "N"] {
            assert_eq!(
                geometry.attributes.vectors[name].len(),
                geometry.point_count()
            );
        }
        assert_eq!(
            geometry.detail_attributes.floats["pop_frame"][0],
            state.frame as f32
        );
        assert!(
            geometry
                .positions
                .iter()
                .all(|position| position.is_finite())
        );
    }

    #[test]
    fn pop_vex_binds_volume_fields_and_volumesample() {
        let code =
            "@life = 2.0 + @density + volumesample(\"density\", @P); @P.y += @density * 3.0;";
        let network = Network::from_values(&values(&[
            (P_GRAVITY, Value::Vec3(Vec3::ZERO)),
            (P_EMIT_SPEED, Value::Float(0.0)),
            (P_WRANGLE_ON, Value::Bool(true)),
            (P_WRANGLE_CODE, Value::Text(code.to_string())),
        ]));
        let mut source = source_grid();
        source.volumes = crate::geometry_types::volume_primitive(
            "Box",
            Vec3::splat(6.0),
            3.0,
            6,
            0.0,
            "density",
            "Slice",
        )
        .volumes;
        let state = cook(&network, &source, &Geometry::new(), 1)
            .expect("cook")
            .state;
        assert_eq!(state.volumes.len(), 1, "the source volume is carried");
        assert!(
            !state.particles.is_empty(),
            "the wrangle test needs particles"
        );
        let error = WRANGLE_ERROR.with(|slot| slot.borrow().clone());
        assert!(error.is_none(), "wrangle reported: {error:?}");
        for particle in &state.particles {
            let density = state.volumes[0].sample(particle.position - Vec3::new(0.0, 3.0, 0.0));
            assert!(
                density > 0.5,
                "the source volume covers the births: {density}"
            );
            assert!(
                particle.life > 3.9,
                "@density and volumesample both drive the result: life={} pos={:?} density={}",
                particle.life,
                particle.position,
                density
            );
            assert!(
                particle.position.y > 4.9,
                "the volume binding moved the particle: {}",
                particle.position.y
            );
        }
        assert!(
            WRANGLE_ERROR.with(|error| error.borrow().clone()).is_none(),
            "no wrangle error"
        );
    }

    #[test]
    fn a_wrangle_snippet_edits_the_particles() {
        let code = "@P.y += 10; @v = {0, 2, 0}; @Cd = {1, 0, 0}; @life = 5;";
        let network = Network::from_values(&values(&[
            (P_GRAVITY, Value::Vec3(Vec3::ZERO)),
            (P_EMIT_SPEED, Value::Float(0.0)),
            (P_WRANGLE_ON, Value::Bool(true)),
            (P_WRANGLE_CODE, Value::Text(code.to_string())),
        ]));
        let state = cook(&network, &source_grid(), &Geometry::new(), 2)
            .expect("cook")
            .state;
        assert!(
            !state.particles.is_empty(),
            "the wrangle test needs particles"
        );
        for particle in &state.particles {
            assert!(
                particle.position.y > 11.9,
                "the wrangle moves P: {} ({:?})",
                particle.position.y,
                WRANGLE_ERROR.with(|error| error.borrow().clone())
            );
            assert!((particle.velocity.y - 2.0).abs() < 1e-4);
            assert!(particle.color.x > 0.99 && particle.color.y < 0.01);
            assert!((particle.life - 5.0).abs() < 1e-4);
        }

        // The group filter leaves the other group untouched.
        let filtered = Network::from_values(&values(&[
            (P_BIRTH_GROUP, Value::Int(2)),
            (P_EMIT_SPEED, Value::Float(0.0)),
            (P_GRAVITY, Value::Vec3(Vec3::ZERO)),
            (P_AGE_ON, Value::Bool(false)),
            (P_WRANGLE_ON, Value::Bool(true)),
            (P_WRANGLE_CODE, Value::Text("@P.y = 99;".to_string())),
            (P_WRANGLE_GROUP, Value::Int(1)),
        ]));
        let filtered = cook(&filtered, &source_grid(), &Geometry::new(), 2)
            .expect("filtered cook")
            .state;
        assert!(
            filtered
                .particles
                .iter()
                .filter(|particle| particle.group == 0)
                .all(|particle| particle.position.y > 98.9)
        );
        assert!(
            filtered
                .particles
                .iter()
                .filter(|particle| particle.group == 1)
                .all(|particle| particle.position.y < 3.0)
        );
    }

    #[test]
    fn a_damaged_state_file_names_the_file() {
        let directory = std::env::temp_dir()
            .join(format!("stream-pop-damaged-{}", std::process::id()))
            .to_string_lossy()
            .to_string();
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("directory");
        std::fs::write(state_path(&directory, 3), "{\"frame\":").expect("write");
        let error = load_state(&directory, 3).expect_err("damaged file");
        assert!(error.contains("pop.0003.pop"), "{error}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn two_cooks_of_the_same_frame_agree() {
        let network = Network::from_values(&values(&[
            (P_BIRTH_GROUP, Value::Int(2)),
            (P_BIRTH_RATE, Value::Float(96.0)),
        ]));
        let source = source_grid();
        let first = cook(&network, &source, &Geometry::new(), 15).expect("first");
        let second = cook(&network, &source, &Geometry::new(), 15).expect("second");
        assert_eq!(
            serde_json::to_string(&first.state).expect("first json"),
            serde_json::to_string(&second.state).expect("second json")
        );
    }

    /// A small VOP network: P feeds Noise, Math adds the noise to P, Mix blends
    /// the sum with the input P by the same noise, and P is written back. A
    /// Ramp also turns the noise into a particle colour.
    fn small_vop_graph() -> crate::pop_vop::Graph {
        use crate::pop_vop::{Graph, Kind, Node};
        let noise = Node {
            id: 2,
            kind: Kind::Noise.name().to_string(),
            inputs: vec![Some(1)],
            values: vec![1.5, 0.5, 0.0, 0.0, 0.0],
        };
        Graph {
            nodes: vec![
                Node {
                    id: 1,
                    kind: Kind::InputP.name().to_string(),
                    inputs: vec![],
                    values: vec![],
                },
                noise,
                Node {
                    id: 3,
                    kind: Kind::Math.name().to_string(),
                    inputs: vec![Some(1), Some(2)],
                    values: vec![0.0],
                },
                Node {
                    id: 4,
                    kind: Kind::Mix.name().to_string(),
                    inputs: vec![Some(1), Some(3), Some(2)],
                    values: vec![],
                },
                Node {
                    id: 5,
                    kind: Kind::Ramp.name().to_string(),
                    inputs: vec![Some(2)],
                    values: Kind::Ramp.defaults(),
                },
                Node {
                    id: 6,
                    kind: Kind::OutputP.name().to_string(),
                    inputs: vec![Some(4)],
                    values: vec![],
                },
                Node {
                    id: 7,
                    kind: Kind::OutputCd.name().to_string(),
                    inputs: vec![Some(5)],
                    values: vec![],
                },
            ],
        }
    }

    fn still_particles() -> Vec<(usize, Value)> {
        vec![
            (P_BIRTH_RATE, Value::Float(24.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_EMIT_SPEED, Value::Float(0.0)),
            (P_FORCE_ON, Value::Bool(false)),
            (P_AGE_ON, Value::Bool(false)),
        ]
    }

    #[test]
    fn a_vop_network_changes_particles_like_the_same_vex() {
        let graph = small_vop_graph();
        let base = run(&still_particles(), 2);
        let mut overrides = still_particles();
        overrides.push((P_VOP_ON, Value::Bool(true)));
        overrides.push((P_VOP_GRAPH, Value::Text(graph.to_text())));
        let vop_state = run(&overrides, 2);
        assert_eq!(vop_state.particles.len(), base.particles.len());
        assert!(
            vop_state.particles.len() >= 2,
            "the VOP test needs particles"
        );
        for (before, after) in base.particles.iter().zip(vop_state.particles.iter()) {
            let delta = after.position - before.position;
            assert!(
                delta.x > 0.0 && delta.y > 0.0 && delta.z > 0.0,
                "Math adds the noise and Mix moves P: {delta:?}"
            );
            assert!(
                (delta.x - delta.y).abs() < 1e-4 && (delta.y - delta.z).abs() < 1e-4,
                "noise is added the same way on every axis: {delta:?}"
            );
            // Noise is in 0..=1, amplitude is 0.5, and Mix uses the same noise
            // as t, so each axis moves by n + n * clamp(n) in 0..=0.75.
            assert!(delta.x <= 0.75 + 1e-3, "the move stays in range: {delta:?}");
            assert!(
                (after.color - before.color).length() > 1e-3,
                "the Ramp writes Cd"
            );
        }

        // The same graph compiled to VEX and run by the POP Wrangle node gives
        // the same particles.
        let code = graph.compile().expect("the VOP graph compiles to VEX");
        let mut wrangle = still_particles();
        wrangle.push((P_WRANGLE_ON, Value::Bool(true)));
        wrangle.push((P_WRANGLE_CODE, Value::Text(code)));
        let wrangle_state = run(&wrangle, 2);
        assert_eq!(
            serde_json::to_string(&vop_state).expect("VOP state"),
            serde_json::to_string(&wrangle_state).expect("Wrangle state")
        );
        assert!(
            WRANGLE_ERROR.with(|error| error.borrow().clone()).is_none(),
            "the VOP network cooks without an error"
        );
    }

    #[test]
    fn a_vop_error_leaves_particles_unchanged_and_matches_the_wrangle() {
        use crate::pop_vop::{Graph, Kind, Node};
        let graph = Graph {
            nodes: vec![
                Node {
                    id: 1,
                    kind: Kind::InputAge.name().to_string(),
                    inputs: vec![],
                    values: vec![],
                },
                Node {
                    id: 2,
                    kind: Kind::Math.name().to_string(),
                    inputs: vec![Some(1), None],
                    values: vec![3.0], // Divide, with a zero second input
                },
                Node {
                    id: 3,
                    kind: Kind::Ramp.name().to_string(),
                    inputs: vec![Some(2)],
                    values: Kind::Ramp.defaults(),
                },
                Node {
                    id: 4,
                    kind: Kind::OutputCd.name().to_string(),
                    inputs: vec![Some(3)],
                    values: vec![],
                },
            ],
        };
        let base = run(&still_particles(), 2);
        let mut overrides = still_particles();
        overrides.push((P_VOP_ON, Value::Bool(true)));
        overrides.push((P_VOP_GRAPH, Value::Text(graph.to_text())));
        let vop_state = run(&overrides, 2);
        let vop_error = WRANGLE_ERROR.with(|error| error.borrow().clone());
        assert!(
            vop_error
                .as_deref()
                .is_some_and(|text| text.contains("division by zero")),
            "the VOP error reaches the POP pane: {vop_error:?}"
        );
        assert_eq!(
            serde_json::to_string(&base.particles).expect("base"),
            serde_json::to_string(&vop_state.particles).expect("vop"),
            "an error leaves the particles unchanged"
        );

        let mut wrangle = still_particles();
        wrangle.push((P_WRANGLE_ON, Value::Bool(true)));
        wrangle.push((
            P_WRANGLE_CODE,
            Value::Text("float a = @age; float b = a / 0.0; @Cd = b;".to_string()),
        ));
        let _ = run(&wrangle, 2);
        let wrangle_error = WRANGLE_ERROR.with(|error| error.borrow().clone());
        assert_eq!(wrangle_error, vop_error, "both nodes report the same text");
    }

    #[test]
    fn a_vop_network_saves_and_reloads_with_the_scene() {
        let graph = small_vop_graph();
        let mut params = crate::nodes::defaults(crate::nodes::NodeKind::PopNetwork);
        for (index, value) in still_particles() {
            params.0[index] = value;
        }
        params.0[P_VOP_ON] = Value::Bool(true);
        params.0[P_VOP_GRAPH] = Value::Text(graph.to_text());
        params.0[P_FRAME] = Value::Int(2);
        let mut scene = crate::graph::Graph::new();
        let grid = scene.add_node(crate::nodes::NodeKind::Grid, [0.0, 0.0]);
        let pop = scene.add_node(crate::nodes::NodeKind::PopNetwork, [200.0, 0.0]);
        assert!(scene.connect(grid, pop, 0));
        scene.node_mut(pop).expect("POP node").params = params;
        scene.set_display(Some(pop));
        scene.set_frame(2.0);
        let first = scene.evaluate().expect("first scene cook");
        assert!(!first.positions.is_empty(), "the scene makes particles");
        let text = scene
            .to_scene_json(&crate::anim::Playback::default())
            .expect("scene json");
        let (mut reloaded, _) = crate::graph::Graph::from_scene_json(&text).expect("scene parses");
        reloaded.set_frame(2.0);
        let second = reloaded.evaluate().expect("reloaded scene cook");
        assert_eq!(first.positions, second.positions);
        assert_eq!(first.colors, second.colors);
        let reloaded_params = &reloaded.node(pop).expect("reloaded POP node").params;
        assert_eq!(
            crate::pop_vop::Graph::parse(reloaded_params.string(P_VOP_GRAPH)).expect("graph"),
            graph,
            "the VOP graph comes back from the scene file"
        );
    }

    fn library_values(overrides: &[(usize, Value)]) -> Values {
        let mut base = vec![
            (P_BIRTH_ON, Value::Bool(false)),
            (P_EMIT_ON, Value::Bool(false)),
            (P_FORCE_ON, Value::Bool(false)),
            (P_COLLISION_ON, Value::Bool(false)),
            (P_AGE_ON, Value::Bool(false)),
            (P_FRAME, Value::Int(3)),
        ];
        base.extend_from_slice(overrides);
        values(&base)
    }

    fn eval_pop(values: &Values) -> Geometry {
        let grid = source_grid();
        crate::nodes::evaluate(
            crate::nodes::NodeKind::PopNetwork,
            &[Some(&grid), None],
            values,
        )
    }

    #[test]
    fn pop_source_emits_particles_with_impulse_and_life() {
        let source = library_values(&[
            (P_BIRTH_ON, Value::Bool(false)),
            (P_SOURCE_ON, Value::Bool(true)),
            (P_SOURCE_RATE, Value::Float(48.0)),
            (P_SOURCE_IMPULSE, Value::Float(3.0)),
            (P_SOURCE_LIFE, Value::Float(0.2)),
            (P_SOURCE_VARIANCE, Value::Float(0.5)),
            (P_SOURCE_SEED, Value::Int(7)),
            (P_FRAME, Value::Int(3)),
        ]);
        let out = eval_pop(&source);
        assert!(out.point_count() > 0, "POP Source must birth particles");
        assert!(
            out.positions.iter().all(|p| p.y > 2.0),
            "the launch impulse must move particles upward from the emitter"
        );
        let short = library_values(&[
            (P_SOURCE_ON, Value::Bool(true)),
            (P_SOURCE_RATE, Value::Float(48.0)),
            (P_SOURCE_IMPULSE, Value::Float(0.0)),
            (P_SOURCE_LIFE, Value::Float(0.05)),
            (P_SOURCE_VARIANCE, Value::Float(0.0)),
            (P_FRAME, Value::Int(6)),
        ]);
        let dead = eval_pop(&short);
        assert!(
            dead.point_count() <= 4,
            "POP Source life must expire older particles, leaving only newborns: {}",
            dead.point_count()
        );
    }

    #[test]
    fn pop_force_applies_gravity_wind_noise_vortex_and_drag() {
        let plain = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_FORCE_ON, Value::Bool(true)),
            (P_GRAVITY, Value::Vec3(Vec3::ZERO)),
            (P_WIND, Value::Vec3(Vec3::new(2.0, 0.0, 0.0))),
            (P_DRAG, Value::Float(0.0)),
            (P_FRAME, Value::Int(4)),
        ]);
        let shaped = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_FORCE_ON, Value::Bool(true)),
            (P_GRAVITY, Value::Vec3(Vec3::new(0.0, -1.0, 0.0))),
            (P_WIND, Value::Vec3(Vec3::new(2.0, 0.0, 0.0))),
            (P_DRAG, Value::Float(0.6)),
            (P_FORCE_WIND_NOISE, Value::Float(0.8)),
            (P_FORCE_WIND_SCALE, Value::Float(0.7)),
            (P_FORCE_SEED, Value::Int(5)),
            (P_VORTEX, Value::Float(1.5)),
            (P_VORTEX_AXIS, Value::Vec3(Vec3::Y)),
            (P_FRAME, Value::Int(4)),
        ]);
        let a = eval_pop(&plain);
        let b = eval_pop(&shaped);
        assert!(a.point_count() > 2 && b.point_count() == a.point_count());
        assert!(
            a.positions != b.positions,
            "noise, vortex, drag and gravity must change the motion"
        );
        let velocities = &b.attributes.vectors["v"];
        assert!(velocities.iter().any(|v| v.y < 0.0 || v.z.abs() > 0.01));
    }

    #[test]
    fn pop_attractor_pulls_and_kills_inside_the_kill_radius() {
        let pull = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_ATTRACTOR_ON, Value::Bool(true)),
            (P_ATTRACTOR_STRENGTH, Value::Float(12.0)),
            (P_ATTRACTOR_FALLOFF, Value::Float(0.0)),
            (P_ATTRACTOR_KILL_RADIUS, Value::Float(0.0)),
            (P_FRAME, Value::Int(6)),
        ]);
        let pulled = eval_pop(&pull);
        assert!(pulled.point_count() > 0);
        assert!(
            pulled.positions.iter().all(|p| p.y < 1.995),
            "POP Attractor must pull particles toward its centre"
        );
        let mean_y =
            pulled.positions.iter().map(|p| p.y).sum::<f32>() / pulled.positions.len() as f32;
        assert!(
            mean_y < 1.9,
            "POP Attractor must pull the stream down: {mean_y}"
        );
        let kill = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_ATTRACTOR_ON, Value::Bool(true)),
            (P_ATTRACTOR_STRENGTH, Value::Float(0.0)),
            (P_ATTRACTOR_KILL_RADIUS, Value::Float(3.0)),
            (P_FRAME, Value::Int(3)),
        ]);
        assert_eq!(
            eval_pop(&kill).point_count(),
            0,
            "kill radius removes particles"
        );
    }

    #[test]
    fn pop_collision_ground_bounces_slides_and_writes_stuck() {
        let values = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_FORCE_ON, Value::Bool(true)),
            (P_GRAVITY, Value::Vec3(Vec3::new(0.0, -20.0, 0.0))),
            (P_COLLISION_ON, Value::Bool(true)),
            (P_COLLISION_MODE, Value::Enum(1)),
            (P_COLLISION_GROUND, Value::Bool(true)),
            (P_COLLISION_GROUND_HEIGHT, Value::Float(0.0)),
            (P_COLLISION_STICK, Value::Bool(true)),
            (P_BOUNCE, Value::Float(0.2)),
            (P_FRICTION, Value::Float(0.5)),
            (P_FRAME, Value::Int(14)),
        ]);
        let out = eval_pop(&values);
        assert!(
            out.point_count() > 0,
            "sliding particles survive the collision"
        );
        let no_collision = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_FORCE_ON, Value::Bool(true)),
            (P_GRAVITY, Value::Vec3(Vec3::new(0.0, -20.0, 0.0))),
            (P_FRAME, Value::Int(14)),
        ]);
        let (positive_before, _) = (eval_pop(&no_collision).point_count(), 0);
        assert!(
            out.positions.iter().all(|p| p.y >= 0.05 - 0.02),
            "the ground plane must keep particles above it"
        );
        assert!(
            out.attributes.floats["stuck"].iter().any(|v| *v >= 0.5),
            "stick on hit must write stuck = 1"
        );
        let unstick = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_FORCE_ON, Value::Bool(true)),
            (P_GRAVITY, Value::Vec3(Vec3::new(0.0, -20.0, 0.0))),
            (P_COLLISION_ON, Value::Bool(true)),
            (P_COLLISION_MODE, Value::Enum(0)),
            (P_COLLISION_GROUND, Value::Bool(true)),
            (P_FRAME, Value::Int(14)),
        ]);
        let killed = eval_pop(&unstick).point_count();
        assert!(
            killed < positive_before,
            "Kill mode removes particles that hit the ground: {killed} of {positive_before}"
        );
    }

    #[test]
    fn pop_replicate_copies_particles_with_an_offset() {
        let single = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_FRAME, Value::Int(2)),
        ]);
        let replicated = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_REPLICATE_ON, Value::Bool(true)),
            (P_REPLICATE_COUNT, Value::Int(3)),
            (P_REPLICATE_OFFSET, Value::Vec3(Vec3::new(0.5, 0.0, 0.0))),
            (P_REPLICATE_JITTER, Value::Float(0.0)),
            (P_FRAME, Value::Int(2)),
        ]);
        let before = eval_pop(&single);
        let after = eval_pop(&replicated);
        assert!(before.point_count() > 0);
        assert_eq!(after.point_count(), before.point_count() * 3);
        assert!(
            after.attributes.floats["replicated"]
                .iter()
                .all(|v| *v >= 0.5)
        );
        let xs: Vec<f32> = after.positions.iter().map(|p| p.x).collect();
        let min = xs.iter().copied().fold(f32::INFINITY, f32::min);
        let max = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(max - min >= 1.0, "the copy offset must spread the copies");
    }

    #[test]
    fn pop_color_sets_particle_colors() {
        let color = Vec3::new(0.2, 0.7, 0.3);
        let values = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_COLOR_ON, Value::Bool(true)),
            (P_COLOR_VALUE, Value::Vec3(color)),
            (P_COLOR_MODE, Value::Enum(0)),
            (P_FRAME, Value::Int(2)),
        ]);
        let out = eval_pop(&values);
        assert!(out.point_count() > 0);
        assert!(out.colors.iter().all(|c| c.distance(color) < 1e-4));
        let add = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_COLOR_ON, Value::Bool(true)),
            (P_COLOR_VALUE, Value::Vec3(Vec3::new(0.1, 0.0, 0.0))),
            (P_COLOR_MODE, Value::Enum(1)),
            (P_FRAME, Value::Int(2)),
        ]);
        let added = eval_pop(&add);
        assert!(
            added
                .colors
                .iter()
                .any(|c| (c.x - 0.45).abs() < 1e-4 || (c.x - 1.1).abs() < 1e-4)
        );
    }

    #[test]
    fn pop_sprite_sets_size_and_alpha() {
        let values = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_SPRITE_ON, Value::Bool(true)),
            (P_SPRITE_SIZE, Value::Float(0.4)),
            (P_SPRITE_ALPHA, Value::Float(0.3)),
            (P_FRAME, Value::Int(2)),
        ]);
        let out = eval_pop(&values);
        assert!(out.point_count() > 0);
        assert!(out.pscale.iter().all(|size| (size - 0.2).abs() < 1e-5));
        assert!(
            out.attributes.floats["alpha"]
                .iter()
                .all(|a| (a - 0.3).abs() < 1e-5)
        );
        assert!(out.attributes.floats["sprite"].iter().all(|s| *s >= 0.5));
    }

    #[test]
    fn pop_kill_removes_by_group_life_or_expression() {
        let without = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_BIRTH_GROUP, Value::Int(0)),
            (P_FRAME, Value::Int(3)),
        ]);
        let baseline = eval_pop(&without);
        assert!(baseline.point_count() > 0);
        let by_group = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_KILL_ON, Value::Bool(true)),
            (P_KILL_MODE, Value::Enum(0)),
            (P_KILL_GROUP, Value::Enum(1)),
            (P_FRAME, Value::Int(3)),
        ]);
        assert_eq!(eval_pop(&by_group).point_count(), 0, "Kill group filter");
        let without_life_kill = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(0.05)),
            (P_AGE_ON, Value::Bool(true)),
            (P_AGE_KILL, Value::Bool(false)),
            (P_FRAME, Value::Int(5)),
        ]);
        let by_life = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(0.05)),
            (P_AGE_ON, Value::Bool(true)),
            (P_AGE_KILL, Value::Bool(false)),
            (P_KILL_ON, Value::Bool(true)),
            (P_KILL_MODE, Value::Enum(1)),
            (P_FRAME, Value::Int(5)),
        ]);
        let life_left = eval_pop(&by_life).point_count();
        assert!(
            life_left < eval_pop(&without_life_kill).point_count(),
            "Kill life mode removes particles past their life: {life_left}"
        );
        let by_expression = library_values(&[
            (P_BIRTH_ON, Value::Bool(true)),
            (P_BIRTH_RATE, Value::Float(48.0)),
            (P_BIRTH_LIFE, Value::Float(5.0)),
            (P_KILL_ON, Value::Bool(true)),
            (P_KILL_MODE, Value::Enum(2)),
            (P_KILL_GROUP, Value::Enum(0)),
            (
                P_KILL_EXPRESSION,
                Value::Text("@kill = @P.x > 0.0;".to_string()),
            ),
            (P_FRAME, Value::Int(3)),
        ]);
        let killed = eval_pop(&by_expression);
        assert!(
            killed.point_count() > 0 && killed.point_count() < baseline.point_count(),
            "Kill expression removes only the accepted particles"
        );
    }
}
