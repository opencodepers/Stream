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
}

impl PopState {
    pub fn empty() -> Self {
        Self {
            frame: 0,
            next_id: 1,
            birth_remainder: 0.0,
            particles: Vec::new(),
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Collision {
    pub mode: CollisionMode,
    pub bounce: f32,
    pub friction: f32,
    pub group: GroupFilter,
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
    EmitVelocity(EmitVelocity),
    Force(Force),
    Collision(Collision),
    Age(Age),
    Group(Group),
    Wrangle(Wrangle),
    Vop(Vop),
}

impl PopNode {
    pub fn name(&self) -> &'static str {
        match self {
            PopNode::Birth(_) => "Birth",
            PopNode::EmitVelocity(_) => "Emit Velocity",
            PopNode::Force(_) => "Force",
            PopNode::Collision(_) => "Collision",
            PopNode::Age(_) => "Age",
            PopNode::Group(_) => "Group",
            PopNode::Wrangle(_) => "Wrangle",
            PopNode::Vop(_) => "VOP",
        }
    }

    pub fn tag(&self) -> &'static str {
        match self {
            PopNode::Birth(_) => "Birth",
            PopNode::EmitVelocity(_) => "EmitVelocity",
            PopNode::Force(_) => "Force",
            PopNode::Collision(_) => "Collision",
            PopNode::Age(_) => "Age",
            PopNode::Group(_) => "Group",
            PopNode::Wrangle(_) => "Wrangle",
            PopNode::Vop(_) => "Vop",
        }
    }

    /// The node parameters this POP node owns, in sheet order.
    pub fn params(&self) -> &'static [usize] {
        match self {
            PopNode::Birth(_) => &BIRTH_PARAMS,
            PopNode::EmitVelocity(_) => &EMIT_PARAMS,
            PopNode::Force(_) => &FORCE_PARAMS,
            PopNode::Collision(_) => &COLLISION_PARAMS,
            PopNode::Age(_) => &AGE_PARAMS,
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
pub const FORCE_PARAMS: [usize; 5] = [P_FORCE_ON, P_GRAVITY, P_WIND, P_DRAG, P_FORCE_GROUP];
pub const COLLISION_PARAMS: [usize; 5] = [
    P_COLLISION_ON,
    P_COLLISION_MODE,
    P_BOUNCE,
    P_FRICTION,
    P_COLLISION_GROUP,
];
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
            }));
        }
        if values.bv(P_AGE_ON) {
            nodes.push(PopNode::Age(Age {
                increment: true,
                kill: values.bv(P_AGE_KILL),
                group: GroupFilter::from_index(values.iv(P_AGE_GROUP)),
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
        if let Some(PopNode::Birth(settings)) = self.node("Birth") {
            self.birth(state, settings, dt, source);
        }
        if let Some(node) = self.node("EmitVelocity") {
            self.emit(state, node, dt);
        }
        if let Some(PopNode::Force(settings)) = self.node("Force") {
            for particle in &mut state.particles {
                if !settings.group.accepts(particle.group) {
                    continue;
                }
                particle.velocity += (settings.gravity + settings.wind) * dt;
                if settings.drag > 0.0 {
                    particle.velocity *= (1.0 - (settings.drag * dt).clamp(0.0, 1.0)).max(0.0);
                }
            }
        }
        // The solver's own step: the chain has set the velocities, so move the
        // particles once before the collision pass sees them.
        for particle in &mut state.particles {
            particle.position += particle.velocity * dt;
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
        let geometry = state_to_geometry(state);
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

    fn collide(&self, state: &mut PopState, settings: &Collision, collision: &Geometry) {
        let colliders = colliders_from_geometry(Some(collision));
        if colliders.is_empty() {
            return;
        }
        let mut keep: Vec<Particle> = Vec::with_capacity(state.particles.len());
        for particle in state.particles.drain(..) {
            if !settings.group.accepts(particle.group) {
                keep.push(particle);
                continue;
            }
            let mut hit = false;
            let mut position = particle.position;
            let mut velocity = particle.velocity;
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
                    particle.velocity = velocity;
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
    }
    out.attributes.floats.insert("age".to_string(), age);
    out.attributes.floats.insert("life".to_string(), life);
    out.attributes.floats.insert("id".to_string(), ids);
    out.attributes.floats.insert("group".to_string(), groups);
    out.attributes.floats.insert("mass".to_string(), masses);
    out.attributes.floats.insert("radius".to_string(), radii);
    out.attributes.vectors.insert("v".to_string(), velocities);
    out.attributes.vectors.insert("N".to_string(), normals);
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
}
