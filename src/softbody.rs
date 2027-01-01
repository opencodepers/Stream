//! Soft bodies: a material point method (MPM) solver for snow, sand and mud,
//! and a tetrahedral finite element (FEM) solver for elastic and plastic
//! solids.
//!
//! Both solvers are SOP back ends: they take an optional source or surface in
//! input 0 and optional static colliders in input 1 (the second input socket,
//! the same convention the RBD Solve and FEM Network nodes use), solve from
//! the start frame to the target frame, and write ordinary `Geometry` that
//! the viewport, the still renderer and every downstream SOP already handle.
//!
//! The state at a frame is rebuilt from the start frame with fixed steps, so
//! scrubbing and playback are deterministic for a given seed and parameter
//! set.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use glam::{Mat3, Vec3};

use crate::dop::{Collider, colliders_from_geometry};
use crate::geometry::Geometry;
use crate::nodes::{Value, Values};

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The last error reported by either soft-body solver, for the pane and the
/// CLI. A failed cook also writes the message to the `mpm_error` or
/// `fem_error` detail attribute of its output geometry.
pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

pub fn clear_last_error() {
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
}

fn record_error(message: impl Into<String>) -> String {
    let message = message.into();
    LAST_ERROR.with(|error| *error.borrow_mut() = Some(message.clone()));
    message
}

// ---- parameter indices --------------------------------------------------------

/// MPM node parameters, in sheet order.
pub const M_FRAME: usize = 0;
pub const M_MATERIAL: usize = 1;
pub const M_PARTICLES: usize = 2;
pub const M_RESOLUTION: usize = 3;
pub const M_SIZE: usize = 4;
pub const M_GRAVITY: usize = 5;
pub const M_FRICTION: usize = 6;
pub const M_COHESION: usize = 7;
pub const M_HARDENING: usize = 8;
pub const M_YOUNGS: usize = 9;
pub const M_POISSON: usize = 10;
pub const M_PLASTICITY: usize = 11;
pub const M_VISCOSITY: usize = 12;
pub const M_DENSITY: usize = 13;
pub const M_GROUP: usize = 14;
pub const M_SUBSTEPS: usize = 15;
pub const M_CFL: usize = 16;
pub const M_FLOOR: usize = 17;
pub const M_START: usize = 18;
pub const M_END: usize = 19;
pub const M_FPS: usize = 20;
pub const M_SEED: usize = 21;
pub const M_MANUAL: usize = 22;

/// FEM node parameters, in sheet order.
pub const F_FRAME: usize = 0;
pub const F_MATERIAL: usize = 1;
pub const F_RESOLUTION: usize = 2;
pub const F_GRAVITY: usize = 3;
pub const F_YOUNGS: usize = 4;
pub const F_POISSON: usize = 5;
pub const F_DENSITY: usize = 6;
pub const F_DAMPING: usize = 7;
pub const F_PLASTICITY: usize = 8;
pub const F_FRICTION: usize = 9;
pub const F_FLOOR: usize = 10;
pub const F_PIN: usize = 11;
pub const F_SUBSTEPS: usize = 12;
pub const F_CFL: usize = 13;
pub const F_START: usize = 14;
pub const F_END: usize = 15;
pub const F_FPS: usize = 16;
pub const F_MANUAL: usize = 17;

/// The constitutive models the Material parameter can choose for MPM.
pub const MATERIALS: [&str; 3] = ["Snow", "Sand", "Mud"];
/// The material identities the FEM Material parameter can choose. On FEM the
/// choice names the display colour; the physics is the explicit parameter set
/// and the Jelly, Rubber and Soft presets.
pub const FEM_MATERIALS: [&str; 3] = ["Jelly", "Rubber", "Soft"];
/// The FEM display colours for Jelly, Rubber and Soft.
pub const FEM_COLOURS: [Vec3; 3] = [
    Vec3::new(0.95, 0.35, 0.42),
    Vec3::new(0.22, 0.24, 0.28),
    Vec3::new(0.55, 0.78, 0.95),
];
/// The MPM display colours for Snow, Sand and Mud.
pub const MPM_COLOURS: [Vec3; 3] = [
    Vec3::new(0.90, 0.94, 1.0),
    Vec3::new(0.80, 0.62, 0.38),
    Vec3::new(0.42, 0.30, 0.20),
];

/// Hard limits, reported in `docs/SOFTBODY.md`.
pub const MAX_MPM_PARTICLES: usize = 12_000;
pub const MAX_MPM_RESOLUTION: usize = 48;
pub const MAX_FEM_SURFACE_POINTS: usize = 40_000;
pub const MAX_SUBSTEPS: usize = 32;

// ---- material presets ----------------------------------------------------------

/// One MPM preset: the values its Snow, Sand or Mud preset writes into the
/// node parameters. The CLI `--preset` flag, the MCP `preset` property and the
/// Presets list all read this table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MpmPreset {
    pub name: &'static str,
    pub material: usize,
    pub friction: f32,
    pub cohesion: f32,
    pub hardening: f32,
    pub youngs: f32,
    pub poisson: f32,
    pub plasticity: f32,
    pub viscosity: f32,
    pub density: f32,
}

pub const MPM_PRESETS: [MpmPreset; 3] = [
    MpmPreset {
        name: "Snow",
        material: 0,
        friction: 0.55,
        cohesion: 0.0,
        hardening: 10.0,
        youngs: 60_000.0,
        poisson: 0.20,
        plasticity: 0.025,
        viscosity: 0.05,
        density: 300.0,
    },
    MpmPreset {
        name: "Sand",
        material: 1,
        friction: 0.75,
        cohesion: 0.0,
        hardening: 0.0,
        youngs: 100_000.0,
        poisson: 0.30,
        plasticity: 0.02,
        viscosity: 0.05,
        density: 1500.0,
    },
    MpmPreset {
        name: "Mud",
        material: 2,
        friction: 0.15,
        cohesion: 1200.0,
        hardening: 0.0,
        youngs: 4000.0,
        poisson: 0.35,
        plasticity: 0.05,
        viscosity: 0.20,
        density: 1600.0,
    },
];

/// One FEM preset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FemPreset {
    pub name: &'static str,
    pub material: usize,
    pub youngs: f32,
    pub poisson: f32,
    pub density: f32,
    pub damping: f32,
    pub plasticity: f32,
    pub friction: f32,
}

pub const FEM_PRESETS: [FemPreset; 3] = [
    FemPreset {
        name: "Jelly",
        material: 0,
        youngs: 30_000.0,
        poisson: 0.42,
        density: 1000.0,
        damping: 0.18,
        plasticity: 0.0,
        friction: 0.35,
    },
    FemPreset {
        name: "Rubber",
        material: 1,
        youngs: 150_000.0,
        poisson: 0.40,
        density: 1100.0,
        damping: 0.10,
        plasticity: 0.08,
        friction: 0.60,
    },
    FemPreset {
        name: "Soft",
        material: 2,
        youngs: 30_000.0,
        poisson: 0.30,
        density: 300.0,
        damping: 0.25,
        plasticity: 0.10,
        friction: 0.50,
    },
];

/// Look up an MPM preset by name (case-insensitive).
pub fn find_mpm_preset(name: &str) -> Option<MpmPreset> {
    MPM_PRESETS
        .iter()
        .copied()
        .find(|preset| preset.name.eq_ignore_ascii_case(name.trim()))
}

/// Look up an FEM preset by name (case-insensitive).
pub fn find_fem_preset(name: &str) -> Option<FemPreset> {
    FEM_PRESETS
        .iter()
        .copied()
        .find(|preset| preset.name.eq_ignore_ascii_case(name.trim()))
}

/// Build the full MPM parameter list from a preset name, keeping the default
/// geometry, timeline and random seed. Returns `None` for an unknown name.
pub fn mpm_preset_values(name: &str) -> Option<Vec<Value>> {
    let preset = find_mpm_preset(name)?;
    let mut values = vec![Value::Float(0.0); M_MANUAL + 1];
    values[M_FRAME] = Value::Float(24.0);
    values[M_MATERIAL] = Value::Enum(preset.material);
    values[M_PARTICLES] = Value::Int(1200);
    values[M_RESOLUTION] = Value::Int(24);
    values[M_SIZE] = Value::Float(2.0);
    values[M_GRAVITY] = Value::Float(-9.8);
    values[M_FRICTION] = Value::Float(preset.friction);
    values[M_COHESION] = Value::Float(preset.cohesion);
    values[M_HARDENING] = Value::Float(preset.hardening);
    values[M_YOUNGS] = Value::Float(preset.youngs);
    values[M_POISSON] = Value::Float(preset.poisson);
    values[M_PLASTICITY] = Value::Float(preset.plasticity);
    values[M_VISCOSITY] = Value::Float(preset.viscosity);
    values[M_DENSITY] = Value::Float(preset.density);
    values[M_GROUP] = Value::Text(String::new());
    values[M_SUBSTEPS] = Value::Int(2);
    values[M_CFL] = Value::Float(0.8);
    values[M_FLOOR] = Value::Float(0.0);
    values[M_START] = Value::Int(1);
    values[M_END] = Value::Int(48);
    values[M_FPS] = Value::Float(24.0);
    values[M_SEED] = Value::Int(1);
    values[M_MANUAL] = Value::Bool(false);
    Some(values)
}

/// Build the full FEM parameter list from a preset name.
pub fn fem_preset_values(name: &str) -> Option<Vec<Value>> {
    let preset = find_fem_preset(name)?;
    let mut values = vec![Value::Float(0.0); F_MANUAL + 1];
    values[F_FRAME] = Value::Float(24.0);
    values[F_MATERIAL] = Value::Enum(preset.material);
    values[F_RESOLUTION] = Value::Int(5);
    values[F_GRAVITY] = Value::Float(-9.8);
    values[F_YOUNGS] = Value::Float(preset.youngs);
    values[F_POISSON] = Value::Float(preset.poisson);
    values[F_DENSITY] = Value::Float(preset.density);
    values[F_DAMPING] = Value::Float(preset.damping);
    values[F_PLASTICITY] = Value::Float(preset.plasticity);
    values[F_FRICTION] = Value::Float(preset.friction);
    values[F_FLOOR] = Value::Float(0.0);
    values[F_PIN] = Value::Text(String::new());
    values[F_SUBSTEPS] = Value::Int(2);
    values[F_CFL] = Value::Float(0.8);
    values[F_START] = Value::Int(1);
    values[F_END] = Value::Int(48);
    values[F_FPS] = Value::Float(24.0);
    values[F_MANUAL] = Value::Bool(false);
    Some(values)
}

// ---- small math helpers ----------------------------------------------------------

fn hash01(mut value: u32, seed: u32) -> f32 {
    value = value.wrapping_add(seed).wrapping_mul(0x9e37_79b9);
    value ^= value >> 16;
    value = value.wrapping_mul(0x85eb_ca6b);
    value ^= value >> 13;
    (value & 0x00ff_ffff) as f32 / 0x0100_0000 as f32
}

/// Lamé parameters from Young's modulus and Poisson's ratio. A non-positive
/// modulus or a Poisson ratio near 0.5 falls back to a safe positive set.
pub fn lame(youngs: f32, poisson: f32) -> (f32, f32) {
    let youngs = if youngs.is_finite() {
        youngs.clamp(1.0, 10_000_000.0)
    } else {
        1000.0
    };
    let nu = if poisson.is_finite() {
        poisson.clamp(0.0, 0.49)
    } else {
        0.25
    };
    let mu = youngs / (2.0 * (1.0 + nu));
    let lambda = youngs * nu / ((1.0 + nu) * (1.0 - 2.0 * nu));
    (mu.max(1e-3), lambda.max(0.0))
}

/// Symmetric 3 x 3 eigendecomposition by Jacobi rotations: `a = v diag(d) v^T`.
/// Rows and columns are plain arrays so the rotation update is explicit.
fn symmetric_eigen(a: Mat3) -> (Vec3, Mat3) {
    let mut m = [[0.0f32; 3]; 3];
    for (row, slots) in m.iter_mut().enumerate() {
        for (col, slot) in slots.iter_mut().enumerate() {
            *slot = a.col(col)[row];
        }
    }
    let mut v = [[0.0f32; 3]; 3];
    for (index, row) in v.iter_mut().enumerate() {
        row[index] = 1.0;
    }
    for _sweep in 0..24 {
        let mut rotated = false;
        for (p, q) in [(0usize, 1usize), (0, 2), (1, 2)] {
            let apq = m[p][q];
            if apq.abs() < 1e-12 {
                continue;
            }
            let theta = (m[q][q] - m[p][p]) / (2.0 * apq);
            let sign = if theta >= 0.0 { 1.0 } else { -1.0 };
            let t = sign / (theta.abs() + (theta * theta + 1.0).sqrt());
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for k in 0..3 {
                let akp = m[k][p];
                let akq = m[k][q];
                m[k][p] = c * akp - s * akq;
                m[k][q] = s * akp + c * akq;
            }
            for k in 0..3 {
                let apk = m[p][k];
                let aqk = m[q][k];
                m[p][k] = c * apk - s * aqk;
                m[q][k] = s * apk + c * aqk;
            }
            for k in 0..3 {
                let vkp = v[k][p];
                let vkq = v[k][q];
                v[k][p] = c * vkp - s * vkq;
                v[k][q] = s * vkp + c * vkq;
            }
            rotated = true;
        }
        if !rotated {
            break;
        }
    }
    let d = Vec3::new(m[0][0], m[1][1], m[2][2]);
    let columns = [
        Vec3::new(v[0][0], v[1][0], v[2][0]),
        Vec3::new(v[0][1], v[1][1], v[2][1]),
        Vec3::new(v[0][2], v[1][2], v[2][2]),
    ];
    (d, Mat3::from_cols(columns[0], columns[1], columns[2]))
}

/// Singular value decomposition `f = u * diag(s) * v^T` with `u` and `v`
/// orthonormal. For a proper (non-inverted) deformation the singular values
/// are positive and `u * v^T` is the polar rotation. A negative third value
/// marks an inverted element whose polar factor keeps determinant +1.
fn svd(f: Mat3) -> (Mat3, Vec3, Mat3) {
    let ata = f.transpose() * f;
    let (d, v) = symmetric_eigen(ata);
    let s0 = d.x.max(0.0).sqrt();
    let s1 = d.y.max(0.0).sqrt();
    let s2 = d.z.max(0.0).sqrt();
    let c0 = v.col(0);
    let c1 = v.col(1);
    let c2 = v.col(2);
    let mut u0 = if s0 > 1e-7 {
        (f * c0) / s0
    } else if f.x_axis.length_squared() > 1e-12 {
        f.x_axis.normalize()
    } else {
        Vec3::X
    };
    if !u0.is_finite() || u0.length_squared() < 1e-12 {
        u0 = Vec3::X;
    }
    u0 = u0.normalize();
    let mut u1 = if s1 > 1e-7 { (f * c1) / s1 } else { Vec3::ZERO };
    if !u1.is_finite() || u1.length_squared() < 1e-12 {
        u1 = if u0.x.abs() < 0.9 {
            u0.cross(Vec3::Y)
        } else {
            u0.cross(Vec3::X)
        };
    }
    u1 = (u1 - u0 * u0.dot(u1)).normalize_or(Vec3::Y);
    let u2 = u0.cross(u1);
    // Keep F = U diag(s) V^T for the orthonormal frame. If the raw third
    // singular vector points the other way, flip both u2 and s2 so the polar
    // rotation U V^T stays proper.
    let raw2 = f * c2;
    let mut s = Vec3::new(s0, s1, s2);
    // Keep u2 = u0 x u1 so the polar rotation U V^T stays proper. An
    // inverted deformation gets a negative third singular value instead; the
    // reconstruction U diag(s) V^T still equals F.
    if s2 > 1e-7 && raw2.dot(u2) < 0.0 {
        s.z = -s.z;
    }
    (Mat3::from_cols(u0, u1, u2), s, v)
}

/// Reconstruction `u * diag(s) * v^T`. Kept beside the decomposition so tests
/// can check the round trip.
pub fn svd_recompose(u: Mat3, s: Vec3, v: Mat3) -> Mat3 {
    u * Mat3::from_diagonal(s) * v.transpose()
}

fn finite(value: Vec3) -> Vec3 {
    Vec3::new(
        if value.x.is_finite() { value.x } else { 0.0 },
        if value.y.is_finite() { value.y } else { 0.0 },
        if value.z.is_finite() { value.z } else { 0.0 },
    )
    .clamp(Vec3::splat(-1_000.0), Vec3::splat(1_000.0))
}

/// Does a ray along +X from `point` cross this triangle surface an odd number
/// of times? Used to fill a closed source mesh with particles.
fn point_inside_mesh(geometry: &Geometry, point: Vec3) -> bool {
    let mut crossings = 0;
    for triangle in geometry.indices.chunks_exact(3) {
        let (Some(a), Some(b), Some(c)) = (
            geometry.positions.get(triangle[0] as usize),
            geometry.positions.get(triangle[1] as usize),
            geometry.positions.get(triangle[2] as usize),
        ) else {
            continue;
        };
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

// ---- colliders -------------------------------------------------------------------

/// The static colliders read from the second input socket: a Collision Ground
/// payload sets the floor height and friction, and every point with a `radius`
/// or `pscale` (or an `extent` vector) is a sphere or box collider, exactly as
/// the DOP and FEM networks read them.
struct CollisionSet {
    floor: f32,
    friction: f32,
    colliders: Vec<Collider>,
}

fn collision_set(floor: f32, friction: f32, input: Option<&Geometry>) -> CollisionSet {
    let mut set = CollisionSet {
        floor,
        friction: friction.clamp(0.0, 1.0),
        colliders: Vec::new(),
    };
    let Some(geometry) = input else {
        return set;
    };
    if let Some(ground) = geometry.ground.as_ref() {
        set.floor = ground.height;
        set.friction = ground.friction.clamp(0.0, 1.0);
    }
    // A Collision Ground node also draws a preview slab mesh. Its ground
    // payload already carries the plane, so the slab is not read again as a
    // set of collider points.
    if geometry.ground.is_none() {
        set.colliders = colliders_from_geometry(Some(geometry));
    }
    set
}

fn error_geometry(kind: &str, message: String) -> Geometry {
    record_error(message.clone());
    let mut out = Geometry::new();
    out.detail_attributes
        .strings
        .insert(format!("{kind}_error"), vec![message]);
    out
}

// ---- MPM ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct MpmParticle {
    x: Vec3,
    v: Vec3,
    /// Affine velocity field (APIC / MLS transfer).
    c: Mat3,
    /// Elastic deformation gradient.
    f: Mat3,
    /// Snow plastic volume: product of clamped singular values.
    jp: f32,
    /// Accumulated plastic strain, for sand and mud hardening and display.
    plastic: f32,
    /// Display stress magnitude, written as `stress`.
    stress: f32,
    /// Particle volume in cubic metres and mass in kilograms.
    volume: f32,
    mass: f32,
    active: bool,
}

#[derive(Clone, Debug)]
struct MpmConfig {
    frame: f32,
    material: usize,
    particles: usize,
    resolution: usize,
    size: f32,
    gravity: f32,
    friction: f32,
    cohesion: f32,
    hardening: f32,
    youngs: f32,
    poisson: f32,
    plasticity: f32,
    viscosity: f32,
    density: f32,
    group: String,
    substeps: usize,
    cfl: f32,
    floor: f32,
    start: i32,
    end: i32,
    fps: f32,
    seed: u32,
}

impl MpmConfig {
    fn from_values(p: &Values) -> Result<Self, String> {
        let finite = |index: usize, name: &str| -> Result<f32, String> {
            let value = p.f(index);
            if value.is_finite() {
                Ok(value)
            } else {
                Err(format!(
                    "MPM: the {name} parameter must be a finite number."
                ))
            }
        };
        let frame = finite(M_FRAME, "Frame")?;
        let size = finite(M_SIZE, "Domain size")?;
        let gravity = finite(M_GRAVITY, "Gravity")?;
        let friction = finite(M_FRICTION, "Friction")?;
        let cohesion = finite(M_COHESION, "Cohesion")?;
        let hardening = finite(M_HARDENING, "Hardening")?;
        let youngs = finite(M_YOUNGS, "Young's modulus")?;
        let poisson = finite(M_POISSON, "Poisson ratio")?;
        let plasticity = finite(M_PLASTICITY, "Plasticity")?;
        let viscosity = finite(M_VISCOSITY, "Viscosity")?;
        let density = finite(M_DENSITY, "Density")?;
        let cfl = finite(M_CFL, "CFL")?;
        let floor = finite(M_FLOOR, "Floor")?;
        let fps = finite(M_FPS, "FPS")?;
        if !(0.2..=20.0).contains(&size) {
            return Err(format!(
                "MPM: Domain size must be between 0.2 and 20 metres, got {size}."
            ));
        }
        if youngs <= 0.0 {
            return Err(format!(
                "MPM: Young's modulus must be greater than zero, got {youngs}."
            ));
        }
        if density <= 0.0 {
            return Err(format!(
                "MPM: Density must be greater than zero, got {density}."
            ));
        }
        if cfl <= 0.0 {
            return Err(format!("MPM: CFL must be greater than zero, got {cfl}."));
        }
        if fps <= 0.0 {
            return Err(format!("MPM: FPS must be greater than zero, got {fps}."));
        }
        let start = p.iv(M_START).max(1);
        let end = p.iv(M_END).max(start);
        let material = p.ev(M_MATERIAL).min(MATERIALS.len() - 1);
        Ok(Self {
            frame,
            material,
            particles: p.iv(M_PARTICLES).clamp(16, MAX_MPM_PARTICLES as i32) as usize,
            resolution: p.iv(M_RESOLUTION).clamp(8, MAX_MPM_RESOLUTION as i32) as usize,
            size,
            gravity,
            friction: friction.clamp(0.0, 1.0),
            cohesion: cohesion.max(0.0),
            hardening: hardening.clamp(0.0, 20.0),
            youngs: youngs.clamp(1.0, 200_000.0),
            poisson: poisson.clamp(0.0, 0.49),
            plasticity: plasticity.clamp(0.0, 0.5),
            viscosity: viscosity.clamp(0.0, 2.0),
            density: density.clamp(1.0, 10_000.0),
            group: p.string(M_GROUP).to_string(),
            substeps: p.iv(M_SUBSTEPS).clamp(1, MAX_SUBSTEPS as i32) as usize,
            cfl: cfl.clamp(0.05, 2.0),
            floor,
            start,
            end,
            fps: fps.clamp(1.0, 240.0),
            seed: p.iv(M_SEED).max(0) as u32,
        })
    }
}

/// The particle volume estimate for an input point cloud: the bounding box
/// volume split between the points, kept within sensible cell limits.
fn cloud_volume(points: &[Vec3], cell: f32) -> f32 {
    if points.is_empty() {
        return cell * cell * cell * 0.125;
    }
    let mut low = Vec3::splat(f32::INFINITY);
    let mut high = Vec3::splat(f32::NEG_INFINITY);
    for point in points {
        low = low.min(*point);
        high = high.max(*point);
    }
    let extent = (high - low).max(Vec3::splat(cell * 0.25));
    let estimate = extent.x * extent.y * extent.z / points.len() as f32;
    estimate.clamp(cell * cell * cell * 0.01, cell * cell * cell * 4.0)
}

fn build_particles(
    cfg: &MpmConfig,
    input: Option<&Geometry>,
    cell: f32,
    floor: f32,
) -> Result<(Vec<MpmParticle>, f32, f32), String> {
    // Returns the particles, a display radius and the estimated particle
    // spacing, or the error message for an unusable source.
    let mut particles: Vec<MpmParticle> = Vec::new();
    let spacing;
    let new_particle = |x: Vec3, v: Vec3, volume: f32, mass: f32| MpmParticle {
        x,
        v,
        c: Mat3::ZERO,
        f: Mat3::IDENTITY,
        jp: 1.0,
        plastic: 0.0,
        stress: 0.0,
        volume,
        mass,
        active: true,
    };
    match input {
        Some(geometry) if geometry.tri_count() > 0 => {
            let bounds = geometry.bounds();
            if !bounds.is_valid() {
                return Err("MPM: the source mesh has no points to fill.".to_string());
            }
            let extent = bounds.size().max(Vec3::splat(1e-3));
            let bbox_volume = extent.x * extent.y * extent.z;
            // Choose the lattice spacing so the bounding box holds about
            // `Particles` samples, then keep the ones inside the mesh.
            let h = (bbox_volume / cfg.particles as f32)
                .max(1e-9)
                .cbrt()
                .max(1e-3);
            let counts = (extent / h).ceil().max(Vec3::ONE);
            let nx = (counts.x.ceil() as usize).clamp(1, 96);
            let ny = (counts.y.ceil() as usize).clamp(1, 96);
            let nz = (counts.z.ceil() as usize).clamp(1, 96);
            let step = Vec3::new(
                extent.x / nx as f32,
                extent.y / ny as f32,
                extent.z / nz as f32,
            );
            let volume = (step.x * step.y * step.z).max(1e-12);
            let mass = cfg.density * volume;
            let velocity = geometry
                .attributes
                .vectors
                .get("v")
                .and_then(|values| values.first().copied())
                .unwrap_or(Vec3::ZERO);
            let mut full = false;
            'fill: for z in 0..nz {
                for y in 0..ny {
                    for x in 0..nx {
                        if particles.len() >= cfg.particles {
                            full = true;
                            break 'fill;
                        }
                        let probe = bounds.min
                            + Vec3::new(
                                (x as f32 + 0.5) * step.x,
                                (y as f32 + 0.5) * step.y,
                                (z as f32 + 0.5) * step.z,
                            )
                            + Vec3::splat(step.min_element() * 1.3e-3);
                        if !point_inside_mesh(geometry, probe) {
                            continue;
                        }
                        let index = particles.len() as u32;
                        let jitter = Vec3::new(
                            hash01(index, cfg.seed ^ 0x0001) - 0.5,
                            hash01(index, cfg.seed ^ 0x0002) - 0.5,
                            hash01(index, cfg.seed ^ 0x0003) - 0.5,
                        ) * 0.4;
                        let point = bounds.min
                            + Vec3::new(
                                (x as f32 + 0.5 + jitter.x) * step.x,
                                (y as f32 + 0.5 + jitter.y) * step.y,
                                (z as f32 + 0.5 + jitter.z) * step.z,
                            );
                        particles.push(new_particle(point, velocity, volume, mass));
                    }
                }
            }
            let _ = full;
            if particles.is_empty() {
                return Err(
                    "MPM: the source mesh has no closed volume to fill. Use a closed mesh or a point cloud."
                        .to_string(),
                );
            }
            spacing = step.min_element().max(1e-4);
        }
        Some(geometry) if !geometry.positions.is_empty() => {
            let count = geometry.positions.len().min(MAX_MPM_PARTICLES);
            let volume = cloud_volume(&geometry.positions[..count], cell);
            spacing = volume.cbrt();
            let mass = cfg.density * volume;
            let velocities = geometry.attributes.vectors.get("v");
            for (index, position) in geometry.positions.iter().take(count).enumerate() {
                particles.push(new_particle(
                    *position,
                    velocities
                        .and_then(|values| values.get(index).copied())
                        .unwrap_or(Vec3::ZERO),
                    volume,
                    mass,
                ));
            }
        }
        _ => {
            // Default falling block: a jittered lattice near the middle of
            // the domain, resting at about 55 % of the domain height.
            let n = (cfg.particles as f32).cbrt().round().max(2.0) as usize;
            let edge = cfg.size * 0.32;
            spacing = edge / n as f32;
            let volume = spacing * spacing * spacing;
            let mass = cfg.density * volume;
            let centre = Vec3::new(0.0, floor + cfg.size * 0.55, 0.0);
            for z in 0..n {
                for y in 0..n {
                    for x in 0..n {
                        let index = particles.len() as u32;
                        let jitter = Vec3::new(
                            hash01(index, cfg.seed ^ 0x0011) - 0.5,
                            hash01(index, cfg.seed ^ 0x0012) - 0.5,
                            hash01(index, cfg.seed ^ 0x0013) - 0.5,
                        ) * spacing
                            * 0.18;
                        let offset = Vec3::new(
                            (x as f32 + 0.5) / n as f32 - 0.5,
                            (y as f32 + 0.5) / n as f32 - 0.5,
                            (z as f32 + 0.5) / n as f32 - 0.5,
                        ) * edge;
                        particles.push(new_particle(
                            centre + offset + jitter,
                            Vec3::ZERO,
                            volume,
                            mass,
                        ));
                    }
                }
            }
        }
    }
    // Bound particles to the domain before the first step. The seed cloud may
    // sit slightly outside a small domain; clamping keeps the B-spline splat
    // inside the grid.
    let margin = cell * 0.6;
    let low = Vec3::new(
        -cfg.size * 0.5 + margin,
        cfg.floor + margin,
        -cfg.size * 0.5 + margin,
    );
    let high = Vec3::new(
        cfg.size * 0.5 - margin,
        cfg.floor + cfg.size - margin,
        cfg.size * 0.5 - margin,
    );
    for particle in &mut particles {
        particle.x = particle.x.clamp(low, high);
    }
    let radius = (spacing * 0.8).clamp(cell * 0.3, cfg.size * 0.12);
    Ok((particles, radius, spacing))
}

/// Quadratic B-spline weights for one axis. `g` is the grid coordinate; the
/// three nodes start at `floor(g) - 1`. Returns that base index, the three
/// weights and their derivatives with respect to the grid coordinate.
fn bspline3(g: f32) -> (i32, [f32; 3], [f32; 3]) {
    // The three nodes within 1.5 cells of g start at floor(g - 0.5).
    let base = (g - 0.5).floor() as i32;
    let mut weights = [0.0f32; 3];
    let mut derivatives = [0.0f32; 3];
    for slot in 0..3 {
        let d = g - (base + slot as i32) as f32;
        let distance = d.abs();
        if distance < 0.5 {
            weights[slot] = 0.75 - d * d;
            derivatives[slot] = -2.0 * d;
        } else if distance < 1.5 {
            let edge = 1.5 - distance;
            weights[slot] = 0.5 * edge * edge;
            derivatives[slot] = -d.signum() * edge;
        } else {
            weights[slot] = 0.0;
            derivatives[slot] = 0.0;
        }
    }
    (base, weights, derivatives)
}

/// One MPM material step: update the deformation gradient with the velocity
/// gradient, apply the material's plastic return map and return the symmetric
/// Kirchhoff stress `tau = P F^T`. The internal force on a grid node is
/// `-rest_volume * tau * grad`, with `grad` the particle-space gradient of that
/// node's B-spline weight. Using `P F^T` (not `P` alone) keeps the force pair
/// between two grid nodes equal and opposite, so the step conserves angular
/// momentum and does not pump energy when the deformation leaves identity.
fn mpm_stress(particle: &mut MpmParticle, dt: f32, cfg: &MpmConfig, mu: f32, lambda: f32) -> Mat3 {
    let f_trial = (Mat3::IDENTITY + particle.c * dt) * particle.f;
    let (u, s, v) = svd(f_trial);
    let mut tau;
    match cfg.material {
        0 => {
            // Snow: fixed corotated elasticity with the Stomakhin plastic
            // clamp on the singular values and exponential hardening.
            let lower = (1.0 - cfg.plasticity).max(0.2);
            let upper = 1.0 + cfg.plasticity * 0.3;
            let clamped = Vec3::new(
                s.x.clamp(lower, upper),
                s.y.clamp(lower, upper),
                s.z.clamp(lower, upper),
            );
            particle.jp = (particle.jp * clamped.x * clamped.y * clamped.z).clamp(0.4, 4.0);
            particle.f = u * Mat3::from_diagonal(clamped) * v.transpose();
            let j = clamped.x * clamped.y * clamped.z;
            // Hardening factor bounded by snow_hardening_cap so the CFL
            // substep count computed from it stays valid.
            let hardening = (cfg.hardening * 0.05 * (1.0 - particle.jp))
                .exp()
                .clamp(1.0, snow_hardening_cap(cfg));
            let mu_h = mu * hardening;
            let lambda_h = lambda * hardening;
            let principal = Vec3::new(
                2.0 * mu_h * (clamped.x - 1.0) + lambda_h * (j - 1.0) * j / clamped.x.max(1e-4),
                2.0 * mu_h * (clamped.y - 1.0) + lambda_h * (j - 1.0) * j / clamped.y.max(1e-4),
                2.0 * mu_h * (clamped.z - 1.0) + lambda_h * (j - 1.0) * j / clamped.z.max(1e-4),
            );
            tau = u * Mat3::from_diagonal(principal) * u.transpose();
            particle.plastic = (1.0 - particle.jp).max(0.0);
            let mean = (principal.x + principal.y + principal.z) / 3.0;
            particle.stress = (principal - Vec3::splat(mean)).length();
        }
        _ => {
            // Sand and mud: Hencky elastoplasticity with a Drucker-Prager
            // style yield surface (cohesion plus friction times pressure).
            let s_abs = Vec3::new(
                s.x.abs().max(1e-4),
                s.y.abs().max(1e-4),
                s.z.abs().max(1e-4),
            );
            let eps = Vec3::new(s_abs.x.ln(), s_abs.y.ln(), s_abs.z.ln());
            let trace = eps.x + eps.y + eps.z;
            let hardening = 1.0 + cfg.hardening * particle.plastic * 0.05;
            let mu_h = mu * hardening;
            let lambda_h = lambda * hardening;
            let principal = eps * (2.0 * mu_h) + Vec3::splat(lambda_h * trace);
            let pressure = (principal.x + principal.y + principal.z) / 3.0;
            let dev = principal - Vec3::splat(pressure);
            let q = dev.length();
            // Compression is positive pressure; tension does not add strength
            // beyond the cohesion, and a purely tensile hydrostatic state is
            // cut off at the cohesion so the material does not hold together
            // in mid-air.
            let compression = (-pressure).max(0.0);
            // The cone matches a Coulomb friction angle: with q = |dev tau|
            // and p the compression, friction 1.0 gives q = 1.4 p, which is a
            // triaxial friction angle of about 39 degrees; the default sand
            // friction of 0.75 gives about 32 degrees, the angle of repose of
            // dry sand.
            let yield_stress = cfg.cohesion + cfg.friction * 1.4 * compression;
            let mut final_principal = principal;
            if q > yield_stress && q > 1e-8 {
                let scale = yield_stress / q;
                final_principal = dev * scale + Vec3::splat(pressure);
                particle.plastic += (q - yield_stress) / (mu_h * 3.0).max(1e-3);
                particle.plastic = particle.plastic.min(20.0);
            }
            // Tensile hydrostatic cutoff: p <= cohesion (no glue in tension).
            let cap = cfg.cohesion;
            let mean = (final_principal.x + final_principal.y + final_principal.z) / 3.0;
            if mean > cap {
                final_principal -= Vec3::splat(mean - cap);
            }
            let final_mean = (final_principal.x + final_principal.y + final_principal.z) / 3.0;
            let tr_e = (final_mean * 3.0) / (2.0 * mu_h + 3.0 * lambda_h).max(1e-6);
            let eps_new = Vec3::new(
                (final_principal.x - lambda_h * tr_e) / (2.0 * mu_h).max(1e-6),
                (final_principal.y - lambda_h * tr_e) / (2.0 * mu_h).max(1e-6),
                (final_principal.z - lambda_h * tr_e) / (2.0 * mu_h).max(1e-6),
            );
            // Guard against a wild return map on a degenerate element.
            let stretch = Vec3::new(
                eps_new.x.clamp(-1.5, 1.5).exp(),
                eps_new.y.clamp(-1.5, 1.5).exp(),
                eps_new.z.clamp(-1.5, 1.5).exp(),
            );
            particle.f = u * Mat3::from_diagonal(stretch) * v.transpose();
            // The Kirchhoff stress is symmetric, so it stays in the left
            // singular basis of the trial deformation gradient.
            tau = u * Mat3::from_diagonal(final_principal) * u.transpose();
            particle.stress = (final_principal - Vec3::splat(final_mean)).length();
        }
    }
    if !particle.f.is_finite() || !particle.f.determinant().is_finite() {
        particle.f = Mat3::IDENTITY;
        particle.jp = 1.0;
        particle.plastic = 0.0;
        particle.c = Mat3::ZERO;
    }
    if !tau.is_finite() {
        tau = Mat3::ZERO;
        particle.f = Mat3::IDENTITY;
    }
    // Bound the stress so one bad element cannot poison the grid.
    let bound = 2.0e6f32;
    let clamp = |value: f32| {
        if value.is_finite() {
            value.clamp(-bound, bound)
        } else {
            0.0
        }
    };
    Mat3::from_cols(
        Vec3::new(
            clamp(tau.x_axis.x),
            clamp(tau.x_axis.y),
            clamp(tau.x_axis.z),
        ),
        Vec3::new(
            clamp(tau.y_axis.x),
            clamp(tau.y_axis.y),
            clamp(tau.y_axis.z),
        ),
        Vec3::new(
            clamp(tau.z_axis.x),
            clamp(tau.z_axis.y),
            clamp(tau.z_axis.z),
        ),
    )
}

/// Largest snow hardening factor the solver can reach; the CFL substep count
/// includes it so a hardening snow never outruns the explicit step.
fn snow_hardening_cap(cfg: &MpmConfig) -> f32 {
    if cfg.material != 0 {
        return 1.0;
    }
    (cfg.hardening * 0.05 * 0.6).exp().clamp(1.0, 2.0)
}

struct MpmRun {
    particles: Vec<MpmParticle>,
    radius: f32,
    spacing: f32,
    substeps: usize,
    cfl: f32,
    stiffness_scale: f32,
    frames: usize,
}

fn mpm_run(
    cfg: &MpmConfig,
    input: Option<&Geometry>,
    collider: Option<&Geometry>,
) -> Result<MpmRun, String> {
    let n = cfg.resolution;
    let cell = cfg.size / n as f32;
    let collisions = collision_set(cfg.floor, cfg.friction, collider);
    let floor = collisions.floor;
    let (mut particles, radius, spacing) = build_particles(cfg, input, cell, floor)?;
    let count = particles.len();
    if count == 0 {
        return Err("MPM: the source produced no particles.".to_string());
    }
    // Group: a point group of the source point cloud, or an index range over
    // the produced particles.
    let group = cfg.group.trim();
    if !group.is_empty() {
        let members: Vec<u32> = match input {
            Some(geometry) if geometry.tri_count() == 0 && !geometry.positions.is_empty() => {
                geometry.point_group(group)
            }
            _ => crate::attributes::resolve_group(group, count, &BTreeMap::new()),
        };
        if members.is_empty() {
            return Err(format!("MPM: the group `{}` matches no points.", cfg.group));
        }
        let selected: BTreeSet<u32> = members.into_iter().collect();
        for (index, particle) in particles.iter_mut().enumerate() {
            particle.active = selected.contains(&(index as u32));
        }
    }
    // Material constants and the CFL substep count.
    let (mu0, lambda0) = lame(cfg.youngs, cfg.poisson);
    let rho = cfg.density;
    let dt_frame = 1.0 / cfg.fps;
    let wave = |mu: f32, lam: f32| ((lam + 2.0 * mu) / rho).max(1e-6).sqrt();
    let mut speed = wave(mu0, lambda0) * snow_hardening_cap(cfg);
    let need = (dt_frame * speed / (cfg.cfl * cell)).ceil().max(1.0) as usize;
    let requested = cfg.substeps.max(need).max(1);
    let mut stiffness_scale = 1.0f32;
    let substeps = if requested > MAX_SUBSTEPS {
        // The stiffness is scaled down so the requested CFL fits the substep
        // cap; mpm_stiffness_scale reports the factor.
        let ratio = (MAX_SUBSTEPS as f32 * cfg.cfl * cell) / (dt_frame * speed);
        stiffness_scale = (ratio * ratio).clamp(1e-4, 1.0);
        speed *= stiffness_scale.sqrt();
        MAX_SUBSTEPS
    } else {
        requested
    };
    let (mu, lambda) = (mu0 * stiffness_scale, lambda0 * stiffness_scale);
    let dt = dt_frame / substeps as f32;
    let actual_cfl = speed * dt / cell;

    let nodes = n + 1;
    let node_count = nodes * nodes * nodes;
    let origin = Vec3::new(-cfg.size * 0.5, floor, -cfg.size * 0.5);
    let mut mass = vec![0.0f32; node_count];
    let mut momentum = vec![Vec3::ZERO; node_count];
    let mut grid_v = vec![Vec3::ZERO; node_count];

    let target = cfg.frame.round().clamp(cfg.start as f32, cfg.end as f32) as i32;
    let frames = (target - cfg.start).max(0) as usize;
    let margin = cell * 0.5;
    let low = Vec3::new(
        -cfg.size * 0.5 + margin,
        floor + margin,
        -cfg.size * 0.5 + margin,
    );
    let high = Vec3::new(
        cfg.size * 0.5 - margin,
        floor + cfg.size - margin,
        cfg.size * 0.5 - margin,
    );

    for _frame in 0..frames {
        for _sub in 0..substeps {
            mass.fill(0.0);
            momentum.fill(Vec3::ZERO);
            // Particle to grid: mass, momentum and the MLS-MPM affine
            // momentum from the Kirchhoff stress and the particle C field.
            for particle in particles.iter_mut() {
                if !particle.active {
                    continue;
                }
                let tau = mpm_stress(particle, dt, cfg, mu, lambda);
                let g = (particle.x - origin) / cell;
                let (bx, wx, dwx) = bspline3(g.x);
                let (by, wy, dwy) = bspline3(g.y);
                let (bz, wz, dwz) = bspline3(g.z);
                for i in 0..3 {
                    let xi = bx + i as i32;
                    if xi < 0 || xi >= nodes as i32 {
                        continue;
                    }
                    for j in 0..3 {
                        let yi = by + j as i32;
                        if yi < 0 || yi >= nodes as i32 {
                            continue;
                        }
                        for k in 0..3 {
                            let zi = bz + k as i32;
                            if zi < 0 || zi >= nodes as i32 {
                                continue;
                            }
                            let weight = wx[i] * wy[j] * wz[k];
                            if weight <= 0.0 {
                                continue;
                            }
                            let index = (zi as usize * nodes + yi as usize) * nodes + xi as usize;
                            // x_i - x_p = (node index - g) * cell.
                            let dpos = Vec3::new(
                                (bx + i as i32) as f32 - g.x,
                                (by + j as i32) as f32 - g.y,
                                (bz + k as i32) as f32 - g.z,
                            ) * cell;
                            // Particle-space gradient of the weight:
                            // dw_i/dx = (1/cell) * deriv * other axes.
                            let grad = Vec3::new(
                                dwx[i] * wy[j] * wz[k],
                                wx[i] * dwy[j] * wz[k],
                                wx[i] * wy[j] * dwz[k],
                            ) / cell;
                            mass[index] += weight * particle.mass;
                            momentum[index] +=
                                weight * particle.mass * (particle.v + particle.c * dpos)
                                    - tau * grad * (dt * particle.volume);
                        }
                    }
                }
            }
            // Grid update: gravity, floor and wall boundaries.
            for k in 0..nodes {
                for j in 0..nodes {
                    for i in 0..nodes {
                        let index = (k * nodes + j) * nodes + i;
                        let m = mass[index];
                        if m <= 1e-12 {
                            grid_v[index] = Vec3::ZERO;
                            continue;
                        }
                        let mut v = momentum[index] / m;
                        v.y += cfg.gravity * dt;
                        if j == 0 {
                            if v.y < 0.0 {
                                v.y = 0.0;
                            }
                            let keep = 1.0 - collisions.friction;
                            v.x *= keep;
                            v.z *= keep;
                        }
                        if i == 0 && v.x < 0.0 {
                            v.x = 0.0;
                        }
                        if i == nodes - 1 && v.x > 0.0 {
                            v.x = 0.0;
                        }
                        if k == 0 && v.z < 0.0 {
                            v.z = 0.0;
                        }
                        if k == nodes - 1 && v.z > 0.0 {
                            v.z = 0.0;
                        }
                        if j == nodes - 1 && v.y > 0.0 {
                            v.y = 0.0;
                        }
                        grid_v[index] = finite(v).clamp(Vec3::splat(-80.0), Vec3::splat(80.0));
                    }
                }
            }
            // Grid to particle: velocity and affine field, then advect and
            // resolve the domain and colliders.
            let visc = (1.0 - cfg.viscosity * dt * 4.0).clamp(0.0, 1.0);
            for particle in particles.iter_mut() {
                if !particle.active {
                    continue;
                }
                let g = (particle.x - origin) / cell;
                let (bx, wx, _) = bspline3(g.x);
                let (by, wy, _) = bspline3(g.y);
                let (bz, wz, _) = bspline3(g.z);
                let mut new_v = Vec3::ZERO;
                let mut new_c = Mat3::ZERO;
                let mut total = 0.0f32;
                for i in 0..3 {
                    let xi = bx + i as i32;
                    if xi < 0 || xi >= nodes as i32 {
                        continue;
                    }
                    for j in 0..3 {
                        let yi = by + j as i32;
                        if yi < 0 || yi >= nodes as i32 {
                            continue;
                        }
                        for k in 0..3 {
                            let zi = bz + k as i32;
                            if zi < 0 || zi >= nodes as i32 {
                                continue;
                            }
                            let weight = wx[i] * wy[j] * wz[k];
                            if weight <= 0.0 {
                                continue;
                            }
                            let index = (zi as usize * nodes + yi as usize) * nodes + xi as usize;
                            let vi = grid_v[index];
                            let off = Vec3::new(
                                (bx + i as i32) as f32 - g.x,
                                (by + j as i32) as f32 - g.y,
                                (bz + k as i32) as f32 - g.z,
                            );
                            total += weight;
                            new_v += vi * weight;
                            new_c += Mat3::from_cols(vi * off.x, vi * off.y, vi * off.z)
                                * (weight * 4.0 / cell);
                        }
                    }
                }
                if total > 1e-6 {
                    new_v /= total;
                }
                particle.v = finite(new_v * visc);
                particle.c = new_c * visc;
                particle.x += particle.v * dt;
                if particle.x.x < low.x {
                    particle.x.x = low.x;
                    particle.v.x = particle.v.x.max(0.0);
                }
                if particle.x.x > high.x {
                    particle.x.x = high.x;
                    particle.v.x = particle.v.x.min(0.0);
                }
                if particle.x.z < low.z {
                    particle.x.z = low.z;
                    particle.v.z = particle.v.z.max(0.0);
                }
                if particle.x.z > high.z {
                    particle.x.z = high.z;
                    particle.v.z = particle.v.z.min(0.0);
                }
                if particle.x.y < low.y {
                    particle.x.y = low.y;
                    if particle.v.y < 0.0 {
                        particle.v.y = 0.0;
                    }
                    let keep = 1.0 - collisions.friction;
                    particle.v.x *= keep;
                    particle.v.z *= keep;
                }
                if particle.x.y > high.y {
                    particle.x.y = high.y;
                    if particle.v.y > 0.0 {
                        particle.v.y = 0.0;
                    }
                }
                for collider in &collisions.colliders {
                    let (position, velocity, hit) =
                        collider.resolve(particle.x, particle.v, margin, 0.0, collisions.friction);
                    if hit {
                        particle.x = position;
                        particle.v = velocity;
                    }
                }
                particle.x =
                    finite(particle.x).clamp(low - Vec3::splat(cell), high + Vec3::splat(cell));
                particle.v = finite(particle.v).clamp(Vec3::splat(-80.0), Vec3::splat(80.0));
            }
        }
    }
    Ok(MpmRun {
        particles,
        radius,
        spacing,
        substeps,
        cfl: actual_cfl,
        stiffness_scale,
        frames,
    })
}

/// The MPM output: one material cube per particle, transported and deformed
/// by the particle's deformation gradient F, so the viewport and the still
/// renderer show the real shape of each simulated block (stretch, squash,
/// shear and rigid rotation) with the particle data on every vertex and on
/// the detail attributes.
fn mpm_geometry_from(run: &MpmRun, cfg: &MpmConfig) -> Geometry {
    const CORNERS: usize = 24;
    let count = run.particles.len();
    let base = MPM_COLOURS[cfg.material.min(MPM_COLOURS.len() - 1)];
    let mut out = Geometry::with_capacity(count * CORNERS, count * 12);
    let mut velocities = Vec::with_capacity(count * CORNERS);
    let mut centres = Vec::with_capacity(count * CORNERS);
    let mut speeds = Vec::with_capacity(count * CORNERS);
    let mut stress = Vec::with_capacity(count * CORNERS);
    let mut plastic = Vec::with_capacity(count * CORNERS);
    let mut material = Vec::with_capacity(count * CORNERS);
    let mut active = Vec::with_capacity(count * CORNERS);
    let r = run.radius;
    // Rest cube half extent: particles are seeded on a cubic lattice of side
    // `spacing`, so rest cubes tile the material volume without gaps.
    let half = run.spacing * 0.5;
    let faces: [([Vec3; 4], Vec3); 6] = [
        (
            [
                Vec3::new(1.0, -1.0, -1.0),
                Vec3::new(1.0, 1.0, -1.0),
                Vec3::new(1.0, 1.0, 1.0),
                Vec3::new(1.0, -1.0, 1.0),
            ],
            Vec3::X,
        ),
        (
            [
                Vec3::new(-1.0, -1.0, -1.0),
                Vec3::new(-1.0, -1.0, 1.0),
                Vec3::new(-1.0, 1.0, 1.0),
                Vec3::new(-1.0, 1.0, -1.0),
            ],
            Vec3::NEG_X,
        ),
        (
            [
                Vec3::new(-1.0, 1.0, -1.0),
                Vec3::new(-1.0, 1.0, 1.0),
                Vec3::new(1.0, 1.0, 1.0),
                Vec3::new(1.0, 1.0, -1.0),
            ],
            Vec3::Y,
        ),
        (
            [
                Vec3::new(-1.0, -1.0, -1.0),
                Vec3::new(1.0, -1.0, -1.0),
                Vec3::new(1.0, -1.0, 1.0),
                Vec3::new(-1.0, -1.0, 1.0),
            ],
            Vec3::NEG_Y,
        ),
        (
            [
                Vec3::new(-1.0, -1.0, 1.0),
                Vec3::new(1.0, -1.0, 1.0),
                Vec3::new(1.0, 1.0, 1.0),
                Vec3::new(-1.0, 1.0, 1.0),
            ],
            Vec3::Z,
        ),
        (
            [
                Vec3::new(-1.0, -1.0, -1.0),
                Vec3::new(-1.0, 1.0, -1.0),
                Vec3::new(1.0, 1.0, -1.0),
                Vec3::new(1.0, -1.0, -1.0),
            ],
            Vec3::NEG_Z,
        ),
    ];
    for particle in &run.particles {
        let centre = particle.x;
        let speed = particle.v.length();
        let active_flag = if particle.active { 1.0 } else { 0.0 };
        let shade = 0.78 + 0.22 * (1.0 - (particle.plastic * 1.5).clamp(0.0, 1.0));
        let colour = base * shade;
        let tint = if particle.plastic > 0.02 {
            base.lerp(
                Vec3::new(0.24, 0.20, 0.18),
                (particle.plastic * 0.8).clamp(0.0, 0.35),
            )
        } else {
            colour
        };
        // Normals transform by the inverse transpose of F (the cofactor
        // matrix). A collapsed or non-finite F falls back to the rest normal.
        let normal_matrix = particle.f.inverse().transpose();
        let normal_ok = normal_matrix.is_finite();
        for (corners, local_normal) in faces {
            let mut normal = if normal_ok {
                normal_matrix * local_normal
            } else {
                Vec3::ZERO
            };
            if !normal.is_finite() || normal.length_squared() < 1e-10 {
                normal = local_normal;
            } else {
                normal = normal.normalize();
            }
            let first = out.positions.len() as u32;
            for corner in corners {
                let point = centre + particle.f * (corner * half);
                out.add_point(point, normal, tint, r);
                velocities.push(particle.v);
                centres.push(centre);
                speeds.push(speed);
                stress.push(particle.stress);
                plastic.push(particle.plastic);
                material.push(cfg.material as f32);
                active.push(active_flag);
            }
            out.add_tri(first, first + 1, first + 2);
            out.add_tri(first, first + 2, first + 3);
        }
    }
    out.attributes.vectors.insert("v".to_string(), velocities);
    out.attributes
        .vectors
        .insert("mpm_center".to_string(), centres);
    out.attributes.floats.insert("speed".to_string(), speeds);
    out.attributes.floats.insert("stress".to_string(), stress);
    out.attributes.floats.insert("plastic".to_string(), plastic);
    out.attributes
        .floats
        .insert("material".to_string(), material);
    out.attributes.floats.insert("active".to_string(), active);
    let max_speed = run
        .particles
        .iter()
        .filter(|particle| particle.active)
        .map(|particle| particle.v.length())
        .fold(0.0f32, f32::max);
    let max_plastic = run
        .particles
        .iter()
        .map(|particle| particle.plastic)
        .fold(0.0f32, f32::max);
    let active_count = run
        .particles
        .iter()
        .filter(|particle| particle.active)
        .count();
    let min_det = run
        .particles
        .iter()
        .filter(|particle| particle.active)
        .map(|particle| particle.f.determinant())
        .fold(f32::INFINITY, f32::min);
    let max_stress = run
        .particles
        .iter()
        .filter(|particle| particle.active)
        .map(|particle| particle.stress)
        .fold(0.0f32, f32::max);
    let detail = |out: &mut Geometry, name: &str, value: f32| {
        out.detail_attributes
            .floats
            .insert(name.to_string(), vec![value]);
    };
    detail(&mut out, "mpm_particles", count as f32);
    detail(&mut out, "mpm_active", active_count as f32);
    detail(&mut out, "mpm_material", cfg.material as f32);
    detail(&mut out, "mpm_resolution", cfg.resolution as f32);
    detail(&mut out, "mpm_substeps", run.substeps as f32);
    detail(&mut out, "mpm_cfl", run.cfl);
    detail(&mut out, "mpm_stiffness_scale", run.stiffness_scale);
    detail(&mut out, "mpm_spacing", run.spacing);
    detail(&mut out, "mpm_frame", cfg.frame.round());
    detail(&mut out, "mpm_steps", run.frames as f32);
    detail(&mut out, "mpm_max_speed", max_speed);
    detail(&mut out, "mpm_max_plastic", max_plastic);
    detail(&mut out, "mpm_min_det", min_det);
    detail(&mut out, "mpm_max_stress", max_stress);
    out.detail_attributes.strings.insert(
        "mpm_material_name".to_string(),
        vec![MATERIALS[cfg.material.min(MATERIALS.len() - 1)].to_string()],
    );
    out
}

/// The MPM SOP: input 0 is an optional source point cloud or closed mesh
/// (a default falling block when absent), input 1 optional colliders.
pub fn mpm_geometry(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let cfg = match MpmConfig::from_values(p) {
        Ok(cfg) => cfg,
        Err(message) => return error_geometry("mpm", message),
    };
    let source = inputs.first().copied().flatten();
    let collider = inputs.get(1).copied().flatten();
    match mpm_run(&cfg, source, collider) {
        Ok(run) => mpm_geometry_from(&run, &cfg),
        Err(message) => error_geometry("mpm", message),
    }
}

// ---- FEM ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct FemConfig {
    frame: f32,
    material: usize,
    resolution: usize,
    gravity: f32,
    youngs: f32,
    poisson: f32,
    density: f32,
    damping: f32,
    plasticity: f32,
    friction: f32,
    floor: f32,
    pin: String,
    substeps: usize,
    cfl: f32,
    start: i32,
    end: i32,
    fps: f32,
}

impl FemConfig {
    fn from_values(p: &Values) -> Result<Self, String> {
        let finite = |index: usize, name: &str| -> Result<f32, String> {
            let value = p.f(index);
            if value.is_finite() {
                Ok(value)
            } else {
                Err(format!(
                    "FEM: the {name} parameter must be a finite number."
                ))
            }
        };
        let frame = finite(F_FRAME, "Frame")?;
        let gravity = finite(F_GRAVITY, "Gravity")?;
        let youngs = finite(F_YOUNGS, "Young's modulus")?;
        let poisson = finite(F_POISSON, "Poisson ratio")?;
        let density = finite(F_DENSITY, "Density")?;
        let damping = finite(F_DAMPING, "Damping")?;
        let plasticity = finite(F_PLASTICITY, "Plasticity")?;
        let friction = finite(F_FRICTION, "Friction")?;
        let floor = finite(F_FLOOR, "Floor")?;
        let cfl = finite(F_CFL, "CFL")?;
        let fps = finite(F_FPS, "FPS")?;
        if youngs <= 0.0 {
            return Err(format!(
                "FEM: Young's modulus must be greater than zero, got {youngs}."
            ));
        }
        if density <= 0.0 {
            return Err(format!(
                "FEM: Density must be greater than zero, got {density}."
            ));
        }
        if !(0.0..=0.49).contains(&poisson) {
            return Err(format!(
                "FEM: Poisson ratio must be between 0 and 0.49, got {poisson}."
            ));
        }
        if cfl <= 0.0 {
            return Err(format!("FEM: CFL must be greater than zero, got {cfl}."));
        }
        if fps <= 0.0 {
            return Err(format!("FEM: FPS must be greater than zero, got {fps}."));
        }
        let start = p.iv(F_START).max(1);
        let end = p.iv(F_END).max(start);
        Ok(Self {
            frame,
            material: p.ev(F_MATERIAL).min(FEM_MATERIALS.len() - 1),
            resolution: p.iv(F_RESOLUTION).clamp(2, 10) as usize,
            gravity,
            youngs: youngs.clamp(1.0, 200_000.0),
            poisson: poisson.clamp(0.0, 0.49),
            density: density.clamp(1.0, 20_000.0),
            damping: damping.clamp(0.0, 1.0),
            plasticity: plasticity.clamp(0.0, 0.5),
            friction: friction.clamp(0.0, 1.0),
            floor,
            pin: p.string(F_PIN).to_string(),
            substeps: p.iv(F_SUBSTEPS).clamp(1, MAX_SUBSTEPS as i32) as usize,
            cfl: cfl.clamp(0.05, 2.0),
            start,
            end,
            fps: fps.clamp(1.0, 240.0),
        })
    }
}

struct FemTet {
    nodes: [usize; 4],
    inverse: Mat3,
    volume: f32,
}

struct FemRun {
    surface: Geometry,
    deformed: Vec<Vec3>,
    point_v: Vec<Vec3>,
    point_stress: Vec<f32>,
    point_plastic: Vec<f32>,
    point_pin: Vec<f32>,
    nodes: usize,
    tets: usize,
    pinned: usize,
    substeps: usize,
    cfl: f32,
    stiffness_scale: f32,
    frames: usize,
    max_displacement: f32,
    max_speed: f32,
    max_plastic: f32,
}

fn default_fem_surface() -> Geometry {
    let mut surface = crate::geometry::box_mesh(Vec3::new(0.85, 0.85, 0.85), 2);
    for point in &mut surface.positions {
        point.y += 1.45;
    }
    surface.compute_normals();
    surface
}

/// One tetrahedron's material update: Hencky (log-strain) elasticity with a
/// von Mises plastic return map, in the singular frame of the trial elastic
/// deformation gradient `f_trial = f_total * fp^-1`.
///
/// Returns the first Piola stress `P = tau F^-T` (which acts on the rest
/// configuration with the reference gradients), updates the plastic
/// deformation gradient `fp` when the deviatoric Kirchhoff stress exceeds
/// `yield_stress`, adds the equivalent plastic strain to `plastic`, and
/// returns the deviatoric stress magnitude for display.
fn fem_element_stress(
    f_total: Mat3,
    fp: &mut Mat3,
    plastic: &mut f32,
    yield_stress: f32,
    mu: f32,
    lambda: f32,
) -> (Mat3, f32) {
    let fp_inverse = fp.try_inverse().unwrap_or(Mat3::IDENTITY);
    let f_trial = f_total * fp_inverse;
    if !f_trial.is_finite() {
        *fp = Mat3::IDENTITY;
        return (Mat3::ZERO, 0.0);
    }
    let (u, s, v) = svd(f_trial);
    // Clamp the stretch to a safe positive band so an inverted or collapsed
    // element pushes back instead of exploding.
    let s_safe = Vec3::new(
        s.x.clamp(0.05, 10.0),
        s.y.clamp(0.05, 10.0),
        s.z.clamp(0.05, 10.0),
    );
    let eps = Vec3::new(s_safe.x.ln(), s_safe.y.ln(), s_safe.z.ln());
    let trace = eps.x + eps.y + eps.z;
    let mut tau_principal = eps * (2.0 * mu) + Vec3::splat(lambda * trace);
    let mean_trial = (tau_principal.x + tau_principal.y + tau_principal.z) / 3.0;
    let dev = tau_principal - Vec3::splat(mean_trial);
    let q = dev.length();
    let mut flow = 0.0f32;
    if yield_stress > 0.0 && q > yield_stress && q > 1e-8 {
        let scale = yield_stress / q;
        tau_principal = dev * scale + Vec3::splat(mean_trial);
        flow = (q - yield_stress) / (mu * 3.0).max(1e-3);
    }
    let mean = (tau_principal.x + tau_principal.y + tau_principal.z) / 3.0;
    let tr_e = (mean * 3.0) / (2.0 * mu + 3.0 * lambda).max(1e-6);
    let eps_new = (tau_principal - Vec3::splat(lambda * tr_e)) / (2.0 * mu).max(1e-6);
    // When no flow happened the returned stress is the trial stress, so the
    // elastic stretch is exactly the clamped trial stretch. After flow,
    // recover the elastic stretch from the returned stress without cutting
    // off a strongly compressed axis; the band keeps exp() finite on a
    // degenerate element.
    let stretch_el = if flow > 0.0 {
        Vec3::new(
            eps_new.x.clamp(-6.0, 2.3).exp(),
            eps_new.y.clamp(-6.0, 2.3).exp(),
            eps_new.z.clamp(-6.0, 2.3).exp(),
        )
    } else {
        s_safe
    };
    if flow > 0.0 {
        let elastic = u * Mat3::from_diagonal(stretch_el) * v.transpose();
        if let Some(elastic_inverse) = elastic.try_inverse() {
            let next = elastic_inverse * f_total;
            let det = next.determinant();
            if next.is_finite() && det.abs() > 1e-3 && det.abs() < 1e3 {
                *fp = next;
            } else {
                *fp = Mat3::IDENTITY;
            }
        }
        *plastic = (*plastic + flow).min(10.0);
    }
    // The nodal force acts on the rest configuration, so the first Piola
    // stress is P = tau F_total^-T with the TOTAL deformation gradient
    // (elastic times plastic). Using F_e^-T here would be wrong once the
    // plastic gradient is not the identity: it would miss the F_p^T factor
    // and add energy every step.
    let tau_mat = u * Mat3::from_diagonal(tau_principal) * u.transpose();
    let p_mat = match f_total.try_inverse() {
        Some(inverse) => tau_mat * inverse.transpose(),
        None => Mat3::ZERO,
    };
    let stress = (tau_principal - Vec3::splat(mean)).length();
    (p_mat, stress)
}

fn fem_run(
    cfg: &FemConfig,
    input: Option<&Geometry>,
    collider: Option<&Geometry>,
) -> Result<FemRun, String> {
    let surface = match input {
        Some(geometry) if geometry.tri_count() > 0 => geometry.clone(),
        Some(geometry) if !geometry.positions.is_empty() => {
            return Err(
                "FEM: input 1 needs a closed triangle surface (or no input for the default block)."
                    .to_string(),
            );
        }
        _ => default_fem_surface(),
    };
    if surface.point_count() > MAX_FEM_SURFACE_POINTS {
        return Err(format!(
            "FEM: the surface has {} points; the limit is {MAX_FEM_SURFACE_POINTS}.",
            surface.point_count()
        ));
    }
    let mesh = crate::fem::tetrahedralize(&surface, cfg.resolution as u32);
    if mesh.tets.is_empty() || mesh.rest.is_empty() {
        return Err("FEM: the surface produced no tetrahedra.".to_string());
    }
    let collisions = collision_set(cfg.floor, cfg.friction, collider);
    let floor = collisions.floor;
    let mut tets: Vec<FemTet> = Vec::with_capacity(mesh.tets.len());
    for tet in &mesh.tets {
        let nodes = [
            tet[0] as usize,
            tet[1] as usize,
            tet[2] as usize,
            tet[3] as usize,
        ];
        let p0 = mesh.rest[nodes[0]];
        let dm = Mat3::from_cols(
            mesh.rest[nodes[1]] - p0,
            mesh.rest[nodes[2]] - p0,
            mesh.rest[nodes[3]] - p0,
        );
        let determinant = dm.determinant();
        if determinant.abs() < 1e-12 {
            continue;
        }
        tets.push(FemTet {
            nodes,
            inverse: dm.inverse(),
            volume: determinant.abs() / 6.0,
        });
    }
    if tets.is_empty() {
        return Err("FEM: the surface produced only degenerate tetrahedra.".to_string());
    }
    let node_count = mesh.rest.len();
    // Lumped nodal masses: each tetrahedron gives a quarter of its mass to
    // each of its four nodes. An equal share per node would make interior
    // nodes far too light and raise their vibration frequency above the
    // stable explicit time step.
    let mut node_masses = vec![0.0f32; node_count];
    for tet in &tets {
        let share = tet.volume * cfg.density / 4.0;
        for node in tet.nodes {
            node_masses[node] += share;
        }
    }

    // Pinned nodes from the surface point group: a surface point in the
    // group holds the tetrahedron nodes it is embedded in.
    let mut pinned = vec![false; node_count];
    let pin_group = cfg.pin.trim();
    if !pin_group.is_empty() {
        let members = surface.point_group(pin_group);
        if members.is_empty() {
            return Err(format!(
                "FEM: the pin group `{}` matches no surface points.",
                cfg.pin
            ));
        }
        for point in members {
            let index = point as usize;
            let tet = mesh.embed_tet.get(index).copied().unwrap_or(0) as usize;
            let weights = mesh.embed_weights.get(index).copied().unwrap_or([0.25; 4]);
            if let Some(tet) = mesh.tets.get(tet) {
                let mut any = false;
                for (slot, node) in tet.iter().enumerate() {
                    if weights[slot] > 0.05 {
                        pinned[*node as usize] = true;
                        any = true;
                    }
                }
                if !any {
                    for node in tet {
                        pinned[*node as usize] = true;
                    }
                }
            }
        }
        if !pinned.iter().any(|flag| *flag) {
            return Err(format!(
                "FEM: the pin group `{}` does not reach any tetrahedron node.",
                cfg.pin
            ));
        }
    }
    let pinned_count = pinned.iter().filter(|flag| **flag).count();

    let (mu0, lambda0) = lame(cfg.youngs, cfg.poisson);
    let rho = cfg.density;
    let dt_frame = 1.0 / cfg.fps;
    let min_edge = mesh.min_edge.max(1e-4);
    let wave = |mu: f32, lam: f32| ((lam + 2.0 * mu) / rho).max(1e-6).sqrt();
    let mut speed = wave(mu0, lambda0);
    // Explicit stability for a tetrahedral mesh with lumped masses: the
    // highest element mode is about three times the P-wave speed over the
    // shortest edge, and symplectic Euler stays stable while the Courant
    // number times that factor is below 2. The CFL parameter (default 0.8)
    // caps the reported Courant number `3 * c * dt / min_edge`, which leaves
    // a safe margin for surface nodes with less lumped mass than interior
    // nodes.
    let need = (dt_frame * 3.0 * speed / (cfg.cfl * min_edge))
        .ceil()
        .max(1.0) as usize;
    let requested = cfg.substeps.max(need).max(1);
    let mut stiffness_scale = 1.0f32;
    let substeps = if requested > MAX_SUBSTEPS {
        let ratio = (MAX_SUBSTEPS as f32 * cfg.cfl * min_edge) / (dt_frame * 3.0 * speed);
        stiffness_scale = (ratio * ratio).clamp(1e-4, 1.0);
        speed *= stiffness_scale.sqrt();
        MAX_SUBSTEPS
    } else {
        requested
    };
    let (mu, lambda) = (mu0 * stiffness_scale, lambda0 * stiffness_scale);
    let dt = dt_frame / substeps as f32;
    let actual_cfl = 3.0 * speed * dt / min_edge;

    let mut points = mesh.rest.clone();
    let mut velocities = vec![Vec3::ZERO; node_count];
    let mut forces = vec![Vec3::ZERO; node_count];
    let mut fp = vec![Mat3::IDENTITY; tets.len()];
    let mut plastic = vec![0.0f32; tets.len()];
    let mut stress = vec![0.0f32; tets.len()];

    let target = cfg.frame.round().clamp(cfg.start as f32, cfg.end as f32) as i32;
    let frames = (target - cfg.start).max(0) as usize;
    // Damping is a fraction of the velocity removed per frame, split evenly
    // over the substeps so the same value gives the same settle time at any
    // substep count.
    let damp = (1.0 - 0.5 * cfg.damping)
        .clamp(0.0, 1.0)
        .powf(1.0 / substeps as f32);
    for _frame in 0..frames {
        for _sub in 0..substeps {
            forces.fill(Vec3::ZERO);
            for (index, tet) in tets.iter().enumerate() {
                let [n0, n1, n2, n3] = tet.nodes;
                let p0 = points[n0];
                let ds = Mat3::from_cols(points[n1] - p0, points[n2] - p0, points[n3] - p0);
                let f_total = ds * tet.inverse;
                let yield_stress = cfg.youngs * cfg.plasticity;
                let (p_mat, stress_mag) = fem_element_stress(
                    f_total,
                    &mut fp[index],
                    &mut plastic[index],
                    yield_stress,
                    mu,
                    lambda,
                );
                stress[index] = stress_mag;
                // Internal forces: f_k = -V P grad N_k with grad N from the
                // rest inverse transpose.
                let gradients = tet.inverse.transpose();
                let g1 = gradients.col(0);
                let g2 = gradients.col(1);
                let g3 = gradients.col(2);
                let g0 = -(g1 + g2 + g3);
                let scale = -tet.volume;
                forces[n0] += (p_mat * g0) * scale;
                forces[n1] += (p_mat * g1) * scale;
                forces[n2] += (p_mat * g2) * scale;
                forces[n3] += (p_mat * g3) * scale;
            }
            let gravity = Vec3::new(0.0, cfg.gravity, 0.0);
            for index in 0..node_count {
                if pinned[index] {
                    velocities[index] = Vec3::ZERO;
                    continue;
                }
                let mass = node_masses[index].max(1e-12);
                let acceleration = forces[index] / mass + gravity;
                let mut velocity = velocities[index] + acceleration * dt;
                if !velocity.is_finite() {
                    velocity = Vec3::ZERO;
                }
                velocity *= damp;
                velocities[index] = velocity;
                points[index] += velocity * dt;
            }
            // Collide the nodes with the floor and the static colliders.
            for index in 0..node_count {
                if pinned[index] {
                    continue;
                }
                let mut position = points[index];
                let mut velocity = velocities[index];
                let mut touched = false;
                if position.y < floor {
                    position.y = floor;
                    if velocity.y < 0.0 {
                        velocity.y = 0.0;
                    }
                    let keep = 1.0 - collisions.friction;
                    velocity.x *= keep;
                    velocity.z *= keep;
                    touched = true;
                }
                for collider in &collisions.colliders {
                    // The display surface is embedded between the tet nodes,
                    // so give each node half a tet edge of collision radius.
                    // That keeps the visible skin outside spheres and boxes
                    // instead of cutting through curved colliders by up to
                    // one element.
                    let (next, next_velocity, hit) = collider.resolve(
                        position,
                        velocity,
                        min_edge * 0.45,
                        0.0,
                        collisions.friction,
                    );
                    if hit {
                        position = next;
                        velocity = next_velocity;
                        touched = true;
                    }
                }
                if touched && velocity.length() < 0.02 {
                    velocity = Vec3::ZERO;
                }
                points[index] = finite(position);
                velocities[index] = finite(velocity);
            }
        }
    }

    // Surface positions from the barycentric embedding of each surface point.
    let count = surface.point_count();
    let mut deformed = surface.positions.clone();
    let mut point_v = vec![Vec3::ZERO; count];
    let mut point_stress = vec![0.0f32; count];
    let mut point_plastic = vec![0.0f32; count];
    let mut point_pin = vec![0.0f32; count];
    let mut max_displacement = 0.0f32;
    let mut max_speed = 0.0f32;
    for index in 0..count {
        let tet_index = mesh.embed_tet.get(index).copied().unwrap_or(0) as usize;
        let weights = mesh.embed_weights.get(index).copied().unwrap_or([0.25; 4]);
        let Some(tet) = tets.get(tet_index) else {
            continue;
        };
        let mut position = Vec3::ZERO;
        let mut velocity = Vec3::ZERO;
        let mut is_pinned = false;
        for (slot, node) in tet.nodes.iter().enumerate() {
            position += points[*node] * weights[slot];
            velocity += velocities[*node] * weights[slot];
            is_pinned |= pinned[*node];
        }
        if is_pinned {
            // A surface point in the pin group is held at rest: it reports
            // its rest position and zero velocity even when the other nodes
            // of its tetrahedron are free to move.
            position = surface.positions[index];
            velocity = Vec3::ZERO;
        }
        deformed[index] = position;
        point_v[index] = velocity;
        point_stress[index] = stress[tet_index];
        point_plastic[index] = plastic[tet_index];
        point_pin[index] = if is_pinned { 1.0 } else { 0.0 };
        max_displacement = max_displacement.max(position.distance(surface.positions[index]));
        max_speed = max_speed.max(velocity.length());
    }
    let max_plastic = plastic.iter().copied().fold(0.0f32, f32::max);
    if frames == 0 {
        deformed = surface.positions.clone();
        point_v.fill(Vec3::ZERO);
        max_displacement = 0.0;
        max_speed = 0.0;
    }
    Ok(FemRun {
        surface,
        deformed,
        point_v,
        point_stress,
        point_plastic,
        point_pin,
        nodes: node_count,
        tets: tets.len(),
        pinned: pinned_count,
        substeps,
        cfl: actual_cfl,
        stiffness_scale,
        frames,
        max_displacement,
        max_speed,
        max_plastic,
    })
}

fn fem_geometry_from(run: &FemRun, cfg: &FemConfig) -> Geometry {
    let mut out = run.surface.clone();
    for (index, position) in run.deformed.iter().enumerate() {
        if let Some(slot) = out.positions.get_mut(index) {
            *slot = *position;
        }
    }
    let base = FEM_COLOURS[cfg.material.min(FEM_COLOURS.len() - 1)];
    // A source mesh without a colour column still gets the material colour:
    // the renderer reads `colors` per point, so the column must have one
    // entry per point before the stress tint is written.
    if out.colors.len() < out.point_count() {
        out.colors.resize(out.point_count(), base);
    }
    for index in 0..out.point_count() {
        let stress = run.point_stress.get(index).copied().unwrap_or(0.0);
        // Stress colour: the base material colour warms toward amber where
        // the von Mises-style stress is large relative to the modulus.
        let t = (stress / (stress + cfg.youngs.max(50.0) * 0.02)).clamp(0.0, 1.0);
        let colour = base.lerp(Vec3::new(1.0, 0.74, 0.28), t * 0.55);
        if let Some(slot) = out.colors.get_mut(index) {
            *slot = colour;
        }
        if let Some(slot) = out.pscale.get_mut(index) {
            *slot = 1.0;
        }
    }
    out.attributes
        .vectors
        .insert("v".to_string(), run.point_v.clone());
    out.attributes
        .floats
        .insert("fem_stress".to_string(), run.point_stress.clone());
    out.attributes
        .floats
        .insert("fem_plastic".to_string(), run.point_plastic.clone());
    out.attributes
        .floats
        .insert("fem_pin".to_string(), run.point_pin.clone());
    out.compute_normals();
    let detail = |out: &mut Geometry, name: &str, value: f32| {
        out.detail_attributes
            .floats
            .insert(name.to_string(), vec![value]);
    };
    let surface_points = out.point_count() as f32;
    detail(&mut out, "fem_nodes", run.nodes as f32);
    detail(&mut out, "fem_tets", run.tets as f32);
    detail(&mut out, "fem_surface_points", surface_points);
    detail(&mut out, "fem_pinned", run.pinned as f32);
    detail(&mut out, "fem_substeps", run.substeps as f32);
    detail(&mut out, "fem_cfl", run.cfl);
    detail(&mut out, "fem_stiffness_scale", run.stiffness_scale);
    detail(&mut out, "fem_frame", cfg.frame.round());
    detail(&mut out, "fem_steps", run.frames as f32);
    detail(&mut out, "fem_max_displacement", run.max_displacement);
    detail(&mut out, "fem_max_speed", run.max_speed);
    detail(&mut out, "fem_max_plastic", run.max_plastic);
    detail(&mut out, "fem_material", cfg.material as f32);
    detail(&mut out, "fem_youngs", cfg.youngs);
    out.detail_attributes.strings.insert(
        "fem_material_name".to_string(),
        vec![FEM_MATERIALS[cfg.material.min(FEM_MATERIALS.len() - 1)].to_string()],
    );
    out
}

/// The FEM SOP: input 0 is an optional closed surface (a default soft block
/// when absent), input 1 optional colliders.
pub fn fem_geometry(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let cfg = match FemConfig::from_values(p) {
        Ok(cfg) => cfg,
        Err(message) => return error_geometry("fem", message),
    };
    let source = inputs.first().copied().flatten();
    let collider = inputs.get(1).copied().flatten();
    match fem_run(&cfg, source, collider) {
        Ok(run) => fem_geometry_from(&run, &cfg),
        Err(message) => error_geometry("fem", message),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn mpm_params(preset: &str) -> Values {
        Values(mpm_preset_values(preset).expect("preset"))
    }

    fn fem_params(preset: &str) -> Values {
        Values(fem_preset_values(preset).expect("preset"))
    }

    fn mpm_centers(geometry: &Geometry) -> Vec<Vec3> {
        let centres = geometry
            .attributes
            .vectors
            .get("mpm_center")
            .expect("mpm_center attribute");
        centres.chunks_exact(24).map(|chunk| chunk[0]).collect()
    }

    fn detail(geometry: &Geometry, name: &str) -> f32 {
        geometry
            .detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first().copied())
            .unwrap_or(f32::NAN)
    }

    fn detail_text<'a>(geometry: &'a Geometry, name: &str) -> Option<&'a str> {
        geometry
            .detail_attributes
            .strings
            .get(name)
            .and_then(|values| values.first())
            .map(|text| text.as_str())
    }

    fn bounds(points: &[Vec3]) -> (Vec3, Vec3) {
        points.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(low, high), point| (low.min(*point), high.max(*point)),
        )
    }

    #[test]
    fn bspline_weights_partition_unity_keep_their_first_moment_and_match_their_derivative() {
        for step in 0..=200 {
            let g = step as f32 * 0.0731 + 0.37;
            let (base, w, dw) = bspline3(g);
            let sum: f32 = w.iter().sum();
            assert!((sum - 1.0).abs() < 1e-5, "weights sum to {sum} at {g}");
            assert!(w.iter().all(|value| *value >= 0.0), "non-negative weights");
            let moment: f32 = (0..3)
                .map(|slot| w[slot] * ((base + slot as i32) as f32 - g))
                .sum();
            assert!(moment.abs() < 1e-5, "first moment {moment} at {g}");
            let h = 1e-3;
            let (_, ahead, _) = bspline3(g + h);
            let (_, behind, _) = bspline3(g - h);
            // Align the node indices of the two perturbed sets with `base`.
            let at = |values: &[f32; 3], shift: i32, slot: usize| -> f32 {
                let index = slot as i32 + shift;
                if (0..3).contains(&index) {
                    values[index as usize]
                } else {
                    0.0
                }
            };
            let (base_ahead, _, _) = bspline3(g + h);
            let (base_behind, _, _) = bspline3(g - h);
            for slot in 0..3 {
                let numeric = (at(&ahead, base_ahead - base, slot)
                    - at(&behind, base_behind - base, slot))
                    / (2.0 * h);
                assert!(
                    (numeric - dw[slot]).abs() < 2e-2,
                    "slot {slot} derivative {numeric} vs {} at {g}",
                    dw[slot]
                );
            }
        }
    }

    #[test]
    fn svd_reconstructs_matrices_and_returns_a_proper_rotation() {
        let samples = [
            Mat3::IDENTITY,
            Mat3::from_diagonal(Vec3::new(1.4, 0.7, 0.9)),
            Mat3::from_cols(
                Vec3::new(1.0, 0.2, 0.0),
                Vec3::new(0.1, 0.9, -0.1),
                Vec3::new(0.0, 0.3, 1.1),
            ),
            Mat3::from_cols(
                Vec3::new(-0.8, 0.5, 0.2),
                Vec3::new(0.3, 1.2, -0.4),
                Vec3::new(0.1, -0.2, 0.6),
            ),
        ];
        for f in samples {
            let (u, s, v) = svd(f);
            let rebuilt = svd_recompose(u, s, v);
            for (left, right) in rebuilt
                .to_cols_array()
                .chunks_exact(3)
                .zip(f.to_cols_array().chunks_exact(3))
            {
                for (a, b) in left.iter().zip(right) {
                    assert!((a - b).abs() < 2e-3, "rebuilt {left:?} vs {right:?}");
                }
            }
            let r = u * v.transpose();
            let det = r.determinant();
            assert!((det - 1.0).abs() < 1e-3, "polar rotation det {det}");
            let ortho = r.transpose() * r;
            for (left, right) in ortho
                .to_cols_array()
                .chunks_exact(3)
                .zip(Mat3::IDENTITY.to_cols_array().chunks_exact(3))
            {
                for (a, b) in left.iter().zip(right) {
                    assert!((a - b).abs() < 2e-3, "rotation orthonormal {left:?}");
                }
            }
        }
        // A pure rotation gives unit singular values and its own polar factor.
        let angle = 0.7f32;
        let rotation = Mat3::from_rotation_z(angle);
        let (u, s, v) = svd(rotation);
        assert!((s - Vec3::ONE).length() < 1e-3, "singular values {s:?}");
        let polar = u * v.transpose();
        for (a, b) in polar
            .to_cols_array()
            .iter()
            .zip(rotation.to_cols_array().iter())
        {
            assert!((a - b).abs() < 1e-3, "polar {a} vs rotation {b}");
        }
    }

    #[test]
    fn mpm_kirchhoff_stress_is_symmetric_and_the_internal_force_has_no_net_torque() {
        // Regression: the particle to grid force needs the Kirchhoff stress
        // tau = P F^T, not the first Piola stress P. With P the force pair on
        // two grid nodes is not equal and opposite once F leaves identity, so
        // the step gains angular momentum and a compressed sand block blows up
        // when it lands.
        let values = mpm_params("Sand");
        let cfg = MpmConfig::from_values(&values).expect("sand config");
        let (mu, lambda) = lame(cfg.youngs, cfg.poisson);
        let mut particle = MpmParticle {
            x: Vec3::ZERO,
            v: Vec3::ZERO,
            c: Mat3::from_cols(
                Vec3::new(0.0, 14.0, 2.0),
                Vec3::new(-9.0, -6.0, 1.0),
                Vec3::new(1.0, 0.0, -3.0),
            ),
            f: Mat3::from_cols(
                Vec3::new(0.86, 0.18, 0.02),
                Vec3::new(-0.04, 0.78, 0.05),
                Vec3::new(0.01, -0.03, 0.93),
            ),
            jp: 1.0,
            plastic: 0.0,
            stress: 0.0,
            volume: 1.0e-4,
            mass: 0.15,
            active: true,
        };
        let dt = 1.0 / 24.0 / 6.0;
        let tau = mpm_stress(&mut particle, dt, &cfg, mu, lambda);
        assert!(tau.is_finite(), "stress is finite");
        assert!(
            (tau - tau.transpose())
                .to_cols_array()
                .iter()
                .map(|v| v.abs())
                .fold(0.0f32, f32::max)
                < 1e-2,
            "Kirchhoff stress is symmetric: {tau:?}"
        );
        // Sum the internal force f_i = -V tau grad(w_i) over the 27 nodes of
        // the quadratic B-spline stencil. Forces cancel in pairs and, because
        // tau is symmetric, the net torque about the particle is zero too: the
        // reproducing kernel gives sum (x_i - x_p) grad(w_i)^T = I.
        let cell = cfg.size / cfg.resolution as f32;
        let g = Vec3::new(4.3, 5.6, 7.1);
        let (bx, wx, dwx) = bspline3(g.x);
        let (by, wy, dwy) = bspline3(g.y);
        let (bz, wz, dwz) = bspline3(g.z);
        let mut force_sum = Vec3::ZERO;
        let mut torque_sum = Vec3::ZERO;
        let mut magnitude = 0.0f32;
        for i in 0..3 {
            for j in 0..3 {
                for k in 0..3 {
                    let grad = Vec3::new(
                        dwx[i] * wy[j] * wz[k],
                        wx[i] * dwy[j] * wz[k],
                        wx[i] * wy[j] * dwz[k],
                    ) / cell;
                    let offset = Vec3::new(
                        (bx + i as i32) as f32 - g.x,
                        (by + j as i32) as f32 - g.y,
                        (bz + k as i32) as f32 - g.z,
                    ) * cell;
                    let force = -tau * grad * particle.volume;
                    magnitude = magnitude.max(force.length());
                    force_sum += force;
                    torque_sum += offset.cross(force);
                }
            }
        }
        assert!(
            magnitude > 1.0,
            "the stencil carries real force: {magnitude}"
        );
        assert!(
            force_sum.length() < 1e-3 * magnitude,
            "internal forces cancel: {force_sum:?} against {magnitude}"
        );
        assert!(
            torque_sum.length() < 1e-3 * magnitude * cell,
            "internal forces carry no net torque: {torque_sum:?}"
        );
        // A sheared deformation gradient gives a non-symmetric first Piola
        // stress, which is the case the old P-only force pair got wrong.
        let first_piola = tau * particle.f.inverse();
        assert!(
            (first_piola - first_piola.transpose())
                .to_cols_array()
                .iter()
                .map(|v| v.abs())
                .fold(0.0f32, f32::max)
                > 1e-2,
            "the test deformation makes P non-symmetric: {first_piola:?}"
        );
    }

    #[test]
    fn lame_converts_youngs_and_poisson_and_clamps_unsafe_input() {
        let (mu, lambda) = lame(1000.0, 0.25);
        assert!((mu - 400.0).abs() < 1e-3, "mu {mu}");
        assert!((lambda - 400.0).abs() < 1e-3, "lambda {lambda}");
        let (mu, lambda) = lame(0.0, 0.25);
        assert!(mu > 0.0 && lambda >= 0.0);
        let (mu, lambda) = lame(f32::NAN, 1.0);
        assert!(mu.is_finite() && mu > 0.0 && lambda.is_finite());
        let (mu, lambda) = lame(9000.0, 0.49);
        assert!(mu.is_finite() && lambda.is_finite() && lambda > mu);
    }

    #[test]
    fn presets_fill_every_material_parameter() {
        let snow = find_mpm_preset("Snow").expect("snow preset");
        assert_eq!(snow.material, 0);
        assert_eq!(snow.hardening, 10.0);
        assert_eq!(snow.friction, 0.55);
        let sand = find_mpm_preset(" sand ").expect("sand preset");
        assert_eq!(sand.material, 1);
        assert_eq!(sand.youngs, 100_000.0);
        assert_eq!(sand.friction, 0.75);
        let mud = find_mpm_preset("MUD").expect("mud preset");
        assert_eq!(mud.material, 2);
        assert!(mud.cohesion > 0.0 && mud.friction < sand.friction);
        assert!(find_mpm_preset("concrete").is_none());
        for preset in MPM_PRESETS {
            let values = mpm_preset_values(preset.name).expect("values");
            assert_eq!(values.len(), M_MANUAL + 1);
            assert_eq!(values[M_MATERIAL], Value::Enum(preset.material));
            assert_eq!(values[M_COHESION], Value::Float(preset.cohesion));
            assert_eq!(values[M_YOUNGS], Value::Float(preset.youngs));
            assert_eq!(values[M_DENSITY], Value::Float(preset.density));
        }
        let jelly = find_fem_preset("jelly").expect("jelly preset");
        assert_eq!(jelly.youngs, 30_000.0);
        let rubber = find_fem_preset("Rubber").expect("rubber preset");
        assert!(rubber.youngs > jelly.youngs, "rubber is the stiffest");
        let soft = find_fem_preset("Soft").expect("soft preset");
        assert!(soft.plasticity > 0.0 && jelly.plasticity == 0.0);
        assert!(soft.plasticity >= rubber.plasticity);
        assert!(
            soft.density < jelly.density,
            "soft is the light, yielding foam"
        );
        for preset in FEM_PRESETS {
            let values = fem_preset_values(preset.name).expect("values");
            assert_eq!(values.len(), F_MANUAL + 1);
            assert_eq!(values[F_MATERIAL], Value::Enum(preset.material));
            assert_eq!(values[F_YOUNGS], Value::Float(preset.youngs));
            assert_eq!(values[F_DAMPING], Value::Float(preset.damping));
        }
    }

    #[test]
    fn mpm_cfl_substeps_controls_and_parameter_validation() {
        let values = mpm_params("Snow");
        let base = mpm_geometry(&[], &values);
        let base_steps = detail(&base, "mpm_substeps");
        assert!(base_steps >= 2.0, "substeps {base_steps}");
        assert!(
            detail(&base, "mpm_cfl") <= 0.8 + 1e-3,
            "cfl {}",
            detail(&base, "mpm_cfl")
        );
        let mut fine = values.clone();
        fine.0[M_CFL] = Value::Float(0.2);
        let fine_out = mpm_geometry(&[], &fine);
        assert!(
            detail(&fine_out, "mpm_substeps") > base_steps,
            "a smaller CFL needs more substeps: {} vs {base_steps}",
            detail(&fine_out, "mpm_substeps")
        );
        let mut stiff = values.clone();
        stiff.0[M_YOUNGS] = Value::Float(190_000.0);
        stiff.0[M_CFL] = Value::Float(0.05);
        stiff.0[M_RESOLUTION] = Value::Int(40);
        stiff.0[M_PARTICLES] = Value::Int(64);
        let stiff_out = mpm_geometry(&[], &stiff);
        assert_eq!(detail(&stiff_out, "mpm_substeps"), MAX_SUBSTEPS as f32);
        assert!(
            detail(&stiff_out, "mpm_stiffness_scale") < 1.0,
            "the substep cap scales the stiffness: {}",
            detail(&stiff_out, "mpm_stiffness_scale")
        );
        assert!(
            mpm_centers(&stiff_out)
                .iter()
                .all(|point| point.is_finite())
        );
        // Invalid parameters report a readable error in geometry and slot.
        let mut bad = values.clone();
        bad.0[M_YOUNGS] = Value::Float(0.0);
        let out = mpm_geometry(&[], &bad);
        let error = detail_text(&out, "mpm_error").expect("mpm_error attribute");
        assert!(error.contains("Young's modulus"), "{error}");
        assert!(
            last_error().is_some_and(|message| message.contains("Young's modulus")),
            "last_error reports the same problem"
        );
        let mut bad = values.clone();
        bad.0[M_GRAVITY] = Value::Float(f32::NAN);
        let out = mpm_geometry(&[], &bad);
        assert!(
            detail_text(&out, "mpm_error").is_some_and(|text| text.contains("finite")),
            "non-finite parameter reports an error"
        );
    }

    #[test]
    fn mpm_snow_falls_and_settles_inside_the_domain() {
        let values = mpm_params("Snow");
        let mut start_values = values.clone();
        start_values.0[M_FRAME] = Value::Float(1.0);
        let start = mpm_geometry(&[], &start_values);
        let start_centers = mpm_centers(&start);
        assert_eq!(start_centers.len(), 11 * 11 * 11);
        assert_eq!(start.colors.len(), start.point_count());
        assert_eq!(start.tri_count(), start_centers.len() * 12);
        assert!(start_centers[0].y > 0.7, "block starts above the floor");
        let end = mpm_geometry(&[], &values);
        let centers = mpm_centers(&end);
        assert_eq!(centers.len(), start_centers.len());
        assert!(centers.iter().all(|point| point.is_finite()));
        let (low, high) = bounds(&centers);
        assert!(low.y > 0.0, "snow stays above the floor: {}", low.y);
        assert!(low.y < 0.2, "snow reaches the floor: {}", low.y);
        assert!(high.y < 0.8, "the block has fallen: top {}", high.y);
        assert!(
            low.x > -1.0 && high.x < 1.0 && low.z > -1.0 && high.z < 1.0,
            "snow stays in the domain: {low:?} to {high:?}"
        );
        assert!(
            detail(&end, "mpm_max_plastic") > 0.0,
            "snow is compressed plastically"
        );
        assert!(detail(&end, "mpm_active") == centers.len() as f32);
        // The cube geometry covers the same centres as the particles.
        assert_eq!(
            end.attributes.vectors["mpm_center"].len(),
            end.point_count()
        );
        assert_eq!(end.attributes.vectors["v"].len(), end.point_count());
        assert!(end.attributes.floats["material"].iter().all(|m| *m == 0.0));
    }

    #[test]
    fn mpm_output_cubes_follow_the_deformation_gradient() {
        let cfg = MpmConfig::from_values(&mpm_params("Snow")).expect("mpm config");
        let particle = |f: Mat3| MpmParticle {
            x: Vec3::new(0.1, 0.5, -0.2),
            v: Vec3::new(0.3, -0.4, 0.5),
            c: Mat3::ZERO,
            f,
            jp: 1.0,
            plastic: 0.0,
            stress: 2.0,
            volume: 0.008,
            mass: 0.008,
            active: true,
        };
        let run = |f: Mat3| MpmRun {
            particles: vec![particle(f)],
            radius: 0.05,
            spacing: 0.2,
            substeps: 1,
            cfl: 0.8,
            stiffness_scale: 1.0,
            frames: 0,
        };
        // Stretch 2x in X, squash to half height in Y, rest length in Z.
        let stretched =
            mpm_geometry_from(&run(Mat3::from_diagonal(Vec3::new(2.0, 0.5, 1.0))), &cfg);
        assert_eq!(stretched.point_count(), 24);
        assert_eq!(stretched.tri_count(), 12);
        let bounds = stretched.bounds();
        let half = 0.1;
        let centre = [0.1f32, 0.5, -0.2];
        for (axis, low, high) in [
            (0usize, -2.0 * half, 2.0 * half),
            (1, -0.5 * half, 0.5 * half),
            (2, -half, half),
        ] {
            assert!(
                (bounds.min[axis] - (centre[axis] + low)).abs() < 1e-4,
                "cube min on axis {axis}: {}",
                bounds.min[axis]
            );
            assert!(
                (bounds.max[axis] - (centre[axis] + high)).abs() < 1e-4,
                "cube max on axis {axis}: {}",
                bounds.max[axis]
            );
        }
        // Face normals transform by the inverse transpose of F.
        assert!((stretched.normals[0] - Vec3::X).length() < 1e-5);
        assert!((stretched.normals[8] - Vec3::Y).length() < 1e-5);
        assert!(
            (stretched.attributes.vectors["mpm_center"][0] - Vec3::new(0.1, 0.5, -0.2)).length()
                < 1e-6
        );
        assert!(
            stretched.attributes.floats["active"]
                .iter()
                .all(|flag| *flag == 1.0)
        );
        // Shear rotates the +X face normal off axis.
        let shear = Mat3::from_cols(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.6, 1.0, 0.0), Vec3::Z);
        let sheared = mpm_geometry_from(&run(shear), &cfg);
        let expected = (shear.inverse().transpose() * Vec3::X).normalize();
        assert!(
            expected.x > 0.7 && expected.y < -0.3,
            "shear rotates the normal: {expected:?}"
        );
        assert!((sheared.normals[0] - expected).length() < 1e-5);
        // A collapsed gradient falls back to the rest normal and finite points.
        let flat = mpm_geometry_from(&run(Mat3::from_diagonal(Vec3::new(1.0, 0.0, 1.0))), &cfg);
        assert!(flat.positions.iter().all(|p| p.is_finite()));
        assert!((flat.normals[8] - Vec3::Y).length() < 1e-5);
    }

    #[test]
    fn mpm_sand_keeps_a_pile_and_mud_spreads_farther() {
        let sand = mpm_geometry(&[], &mpm_params("Sand"));
        let mud = mpm_geometry(&[], &mpm_params("Mud"));
        let sand_centers = mpm_centers(&sand);
        let mud_centers = mpm_centers(&mud);
        assert!(sand_centers.iter().all(|point| point.is_finite()));
        assert!(mud_centers.iter().all(|point| point.is_finite()));
        let pile = |points: &[Vec3]| {
            let (low, high) = bounds(points);
            let radius = points
                .iter()
                .map(|point| glam::Vec2::new(point.x, point.z).length())
                .fold(0.0f32, f32::max);
            (low.y, high.y, radius)
        };
        let (sand_low, sand_top, sand_radius) = pile(&sand_centers);
        let (mud_low, mud_top, mud_radius) = pile(&mud_centers);
        assert!(sand_low > 0.0, "sand rests on the floor: {}", sand_low);
        assert!(
            sand_top > 0.3,
            "sand keeps a pile with height: top {sand_top}"
        );
        assert!(
            sand_radius < 0.95,
            "the sand pile does not explode: radius {sand_radius}"
        );
        assert!(
            detail(&sand, "mpm_min_det") > 0.5,
            "the sand deformation gradient stays well conditioned: {}",
            detail(&sand, "mpm_min_det")
        );
        assert!(
            detail(&sand, "mpm_max_stress") < 50_000.0,
            "the sand stress stays bounded: {}",
            detail(&sand, "mpm_max_stress")
        );
        assert!(mud_low > 0.0, "mud rests on the floor: {}", mud_low);
        assert!(
            mud_radius > sand_radius || mud_top < sand_top,
            "mud spreads farther than sand: mud radius {mud_radius} top {mud_top}, sand radius {sand_radius} top {sand_top}"
        );
        assert!(
            detail(&sand, "mpm_material") == 1.0 && detail(&mud, "mpm_material") == 2.0,
            "material detail attributes"
        );
        assert_eq!(sand.attributes.floats["material"][0], 1.0);
        assert_eq!(mud.attributes.floats["material"][0], 2.0);
        // Orange-tan sand and dark brown mud.
        assert!(sand.colors[0].x > sand.colors[0].z);
        assert!(mud.colors[0].x < 0.5 && mud.colors[0].y < 0.4);
    }

    #[test]
    fn mpm_snow_hardening_changes_the_result() {
        let mut soft = mpm_params("Snow");
        soft.0[M_HARDENING] = Value::Float(0.0);
        soft.0[M_PARTICLES] = Value::Int(512);
        soft.0[M_FRAME] = Value::Float(32.0);
        let mut hard = soft.clone();
        hard.0[M_HARDENING] = Value::Float(15.0);
        let a = mpm_centers(&mpm_geometry(&[], &soft));
        let b = mpm_centers(&mpm_geometry(&[], &hard));
        let difference = a
            .iter()
            .zip(&b)
            .map(|(left, right)| left.distance(*right))
            .fold(0.0f32, f32::max);
        assert!(
            difference > 1e-3,
            "hardening changes the snow: max difference {difference}"
        );
    }

    #[test]
    fn mpm_reads_colliders_from_input_2() {
        // A sphere collider (point with a radius attribute) sits in the path
        // of the falling block.
        let mut sphere = Geometry::new();
        sphere.add_point(Vec3::new(0.0, 0.75, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        sphere
            .attributes
            .floats
            .insert("radius".to_string(), vec![0.38]);
        let mut values = mpm_params("Sand");
        values.0[M_PARTICLES] = Value::Int(512);
        values.0[M_FRAME] = Value::Float(36.0);
        let out = mpm_geometry(&[None, Some(&sphere)], &values);
        assert!(detail_text(&out, "mpm_error").is_none());
        let centers = mpm_centers(&out);
        let radius = 0.38;
        let cell = 2.0 / 24.0;
        for center in &centers {
            let distance = center.distance(Vec3::new(0.0, 0.75, 0.0));
            assert!(
                distance > radius - cell * 0.9,
                "particle {center:?} stays outside the sphere: {distance}"
            );
        }
        let (low, _) = bounds(&centers);
        assert!(low.y > 0.0);

        // A box collider: an `extent` vector makes a point a box.
        let mut block = Geometry::new();
        block.add_point(Vec3::new(0.0, 0.35, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        block
            .attributes
            .vectors
            .insert("extent".to_string(), vec![Vec3::new(0.55, 0.12, 0.55)]);
        let out = mpm_geometry(&[None, Some(&block)], &values);
        let centers = mpm_centers(&out);
        for center in &centers {
            let inside_x = (center.x.abs()) < 0.55 - cell * 0.9;
            let inside_z = (center.z.abs()) < 0.55 - cell * 0.9;
            let inside_y = (center.y - 0.35).abs() < 0.12 - cell * 0.9;
            assert!(
                !(inside_x && inside_z && inside_y),
                "particle {center:?} stays outside the box"
            );
        }
        // A Collision Ground payload overrides the Floor parameter.
        let mut ground = Geometry::new();
        ground.ground = Some(crate::rigid::GroundPlane {
            height: 0.4,
            friction: 0.6,
            restitution: 0.1,
        });
        let mut raised = values.clone();
        raised.0[M_PARTICLES] = Value::Int(216);
        raised.0[M_FRAME] = Value::Float(28.0);
        let out = mpm_geometry(&[None, Some(&ground)], &raised);
        let centers = mpm_centers(&out);
        let (low, _) = bounds(&centers);
        assert!(
            low.y >= 0.4 - 1e-3,
            "the ground payload lifts the floor: {}",
            low.y
        );
    }

    #[test]
    fn mpm_source_points_mesh_and_group_are_honoured() {
        // A point cloud becomes one particle per point, with its velocity.
        let mut cloud = Geometry::new();
        for index in 0..24 {
            cloud.add_point(
                Vec3::new(
                    (index % 4) as f32 * 0.1,
                    1.0 + (index / 8) as f32 * 0.1,
                    0.0,
                ),
                Vec3::Y,
                Vec3::ONE,
                0.1,
            );
        }
        cloud
            .attributes
            .vectors
            .insert("v".to_string(), vec![Vec3::new(0.0, -1.0, 0.0); 24]);
        let mut values = mpm_params("Mud");
        values.0[M_PARTICLES] = Value::Int(64);
        values.0[M_FRAME] = Value::Float(10.0);
        let out = mpm_geometry(&[Some(&cloud)], &values);
        let centers = mpm_centers(&out);
        assert_eq!(centers.len(), 24);
        assert!(
            centers.iter().all(|point| point.y < 0.95),
            "the velocity carried them down"
        );

        // A numeric group only simulates the selected particle range.
        let mut group = mpm_params("Snow");
        group.0[M_GROUP] = Value::Text("0-99".to_string());
        group.0[M_FRAME] = Value::Float(24.0);
        group.0[M_PARTICLES] = Value::Int(216);
        let out = mpm_geometry(&[], &group);
        assert_eq!(detail(&out, "mpm_active"), 100.0);
        let active = &out.attributes.floats["active"];
        let centers = mpm_centers(&out);
        assert_eq!(centers.len(), 216);
        let start = mpm_params("Snow");
        let mut start_values = start.clone();
        start_values.0[M_FRAME] = Value::Float(1.0);
        start_values.0[M_PARTICLES] = Value::Int(216);
        let still = mpm_centers(&mpm_geometry(&[], &start_values));
        let mut moved = 0;
        for index in 0..centers.len() {
            if active[index * 24] > 0.5 {
                moved += 1;
                assert!(
                    centers[index].distance(still[index]) > 0.01,
                    "active particle {index} moved"
                );
            } else {
                assert!(
                    centers[index].distance(still[index]) < 1e-4,
                    "inactive particle {index} stayed put"
                );
            }
        }
        assert_eq!(moved, 100);
        let mut missing = group.clone();
        missing.0[M_GROUP] = Value::Text("no_such_group".to_string());
        let out = mpm_geometry(&[], &missing);
        assert!(
            detail_text(&out, "mpm_error").is_some_and(|text| text.contains("no_such_group")),
            "a group with no points reports an error"
        );

        // A closed mesh is filled with particles inside its bounds.
        let box_mesh = crate::geometry::box_mesh(Vec3::new(0.6, 0.5, 0.5), 1);
        let mut mesh_values = mpm_params("Sand");
        mesh_values.0[M_FRAME] = Value::Float(1.0);
        mesh_values.0[M_PARTICLES] = Value::Int(200);
        let out = mpm_geometry(&[Some(&box_mesh)], &mesh_values);
        assert!(detail_text(&out, "mpm_error").is_none());
        let centers = mpm_centers(&out);
        assert!(
            centers.len() > 50 && centers.len() <= 200,
            "{}",
            centers.len()
        );
        let (low, high) = bounds(&centers);
        assert!(
            low.x >= -0.305 && high.x <= 0.305 && low.y >= -0.255 && high.y <= 0.255,
            "mesh particles fill the box: {low:?} {high:?}"
        );
        // A single open triangle has no volume: a readable error, not empty output.
        let mut open = Geometry::new();
        open.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        open.add_point(Vec3::X, Vec3::Y, Vec3::ONE, 1.0);
        open.add_point(Vec3::Z, Vec3::Y, Vec3::ONE, 1.0);
        open.add_tri(0, 1, 2);
        let out = mpm_geometry(&[Some(&open)], &mesh_values);
        assert!(
            detail_text(&out, "mpm_error").is_some_and(|text| text.contains("closed")),
            "an open triangle reports no closed volume"
        );
    }

    #[test]
    fn mpm_is_deterministic_and_seeded() {
        let mut values = mpm_params("Sand");
        values.0[M_FRAME] = Value::Float(20.0);
        values.0[M_PARTICLES] = Value::Int(512);
        let first = mpm_centers(&mpm_geometry(&[], &values));
        let second = mpm_centers(&mpm_geometry(&[], &values));
        assert_eq!(first, second, "same parameters and seed repeat exactly");
        let mut seeded = values.clone();
        seeded.0[M_SEED] = Value::Int(7);
        seeded.0[M_FRAME] = Value::Float(1.0);
        let mut plain = values.clone();
        plain.0[M_FRAME] = Value::Float(1.0);
        assert_ne!(
            mpm_centers(&mpm_geometry(&[], &seeded)),
            mpm_centers(&mpm_geometry(&[], &plain)),
            "a different seed changes the jitter"
        );
    }

    #[test]
    fn fem_element_stress_returns_to_yield_and_is_a_fixed_point() {
        let (mu, lambda) = lame(150_000.0, 0.40);
        let yield_stress = 150_000.0 * 0.05;
        let mut fp = Mat3::IDENTITY;
        let mut plastic = 0.0f32;
        for step in 1..=40 {
            let t = step as f32 / 40.0;
            let f_total = Mat3::from_cols(
                Vec3::new(1.0 - 0.30 * t, 0.10 * t, 0.0),
                Vec3::new(0.0, 1.0 - 0.45 * t, 0.0),
                Vec3::new(0.0, 0.0, 1.0 - 0.20 * t),
            );
            let (p, stress) =
                fem_element_stress(f_total, &mut fp, &mut plastic, yield_stress, mu, lambda);
            assert!(p.is_finite() && stress.is_finite(), "step {step} finite");
            assert!(
                stress <= yield_stress * 1.01 + 1.0,
                "step {step}: deviatoric stress {stress} stays on the yield surface {yield_stress}"
            );
            // Applying the same total deformation again must not move the
            // plastic state or the stress: the return map is consistent.
            let mut fp_again = fp;
            let mut plastic_again = plastic;
            let (p_again, stress_again) = fem_element_stress(
                f_total,
                &mut fp_again,
                &mut plastic_again,
                yield_stress,
                mu,
                lambda,
            );
            let fp_diff = (fp_again - fp)
                .to_cols_array()
                .iter()
                .map(|v| v.abs())
                .fold(0.0f32, f32::max);
            assert!(fp_diff < 2e-2, "step {step}: fp fixed point {fp_diff}");
            assert!(
                (stress_again - stress).abs() < 2.0,
                "step {step}: stress fixed point {stress} vs {stress_again}"
            );
            let p_scale = p
                .to_cols_array()
                .iter()
                .map(|v| v.abs())
                .fold(0.0f32, f32::max)
                .max(1.0);
            let p_diff = (p_again - p)
                .to_cols_array()
                .iter()
                .map(|v| v.abs())
                .fold(0.0f32, f32::max);
            assert!(
                p_diff < 0.02 * p_scale,
                "step {step}: P fixed point {p_diff}"
            );
            assert!(
                fp.determinant() > 0.2 && fp.determinant() < 5.0,
                "step {step}: plastic volume matches the total volume: {}",
                fp.determinant()
            );
        }
        assert!(plastic > 0.01, "the path yields: {plastic}");
    }

    #[test]
    fn fem_falling_block_deforms_and_settles() {
        let mut values = fem_params("Soft");
        values.0[F_FRAME] = Value::Float(1.0);
        let start = fem_geometry(&[], &values);
        assert!(detail_text(&start, "fem_error").is_none());
        let start_bounds = start.bounds();
        let start_height = start_bounds.size().y;
        assert!(
            (start_height - 0.85).abs() < 0.02,
            "default block height {start_height}"
        );
        assert!(detail(&start, "fem_tets") > 100.0);
        assert!(detail(&start, "fem_nodes") > 20.0);
        assert_eq!(detail(&start, "fem_max_displacement"), 0.0);

        values.0[F_FRAME] = Value::Float(60.0);
        values.0[F_END] = Value::Float(60.0);
        let end = fem_geometry(&[], &values);
        assert!(detail_text(&end, "fem_error").is_none());
        assert!(end.positions.iter().all(|point| point.is_finite()));
        assert_eq!(end.positions.len(), start.positions.len());
        let end_bounds = end.bounds();
        assert!(
            end_bounds.min.y >= -1e-3,
            "the block rests on the floor: {}",
            end_bounds.min.y
        );
        assert!(
            end_bounds.min.y < 0.03,
            "the block reached the floor: {}",
            end_bounds.min.y
        );
        assert!(
            detail(&end, "fem_max_displacement") > 0.08,
            "the block deformed: {}",
            detail(&end, "fem_max_displacement")
        );
        let deformed = end_bounds.size().y;
        assert!(
            (deformed - start_height).abs() > 0.01,
            "the soft block changed shape: {deformed} vs {start_height}"
        );
        assert!(
            detail(&end, "fem_max_speed") < 0.12,
            "the soft block settled: max speed {}",
            detail(&end, "fem_max_speed")
        );
        assert!(
            detail(&end, "fem_max_plastic") > 0.01,
            "the Soft preset leaves plastic strain: {}",
            detail(&end, "fem_max_plastic")
        );
        assert_eq!(end.attributes.vectors["v"].len(), end.point_count());
        assert_eq!(end.attributes.floats["fem_stress"].len(), end.point_count());
        assert_eq!(
            end.attributes.floats["fem_plastic"].len(),
            end.point_count()
        );
        assert!(detail(&end, "fem_substeps") >= 2.0);
        assert!(detail(&end, "fem_cfl") <= 1.0);
    }

    #[test]
    fn fem_presets_and_pin_group_work() {
        // Pin the top layer of a box and let gravity sag the rest. The pinned
        // points stay at rest, the free points fall, and rubber sags less
        // than jelly.
        let mut source = crate::geometry::box_mesh(Vec3::new(0.8, 1.0, 0.8), 2);
        for point in &mut source.positions {
            point.y += 1.0;
        }
        let top: Vec<u32> = source
            .positions
            .iter()
            .enumerate()
            .filter(|(_, point)| point.y > 1.45)
            .map(|(index, _)| index as u32)
            .collect();
        assert!(top.len() >= 4, "top group has points: {}", top.len());
        source.groups.points.insert("top".to_string(), top.clone());
        let mut jelly = fem_params("Jelly");
        jelly.0[F_FRAME] = Value::Float(9.0);
        jelly.0[F_PIN] = Value::Text("top".to_string());
        let mut rubber = jelly.clone();
        rubber.0[F_YOUNGS] = Value::Float(find_fem_preset("Rubber").unwrap().youngs);
        rubber.0[F_DAMPING] = Value::Float(0.08);
        let jelly_out = fem_geometry(&[Some(&source)], &jelly);
        let rubber_out = fem_geometry(&[Some(&source)], &rubber);
        assert!(detail_text(&jelly_out, "fem_error").is_none());
        assert!(detail(&jelly_out, "fem_pinned") > 0.0);
        let pinned = &jelly_out.attributes.floats["fem_pin"];
        let v = &jelly_out.attributes.vectors["v"];
        let mut pinned_still = 0;
        let mut free_moved = 0;
        for (index, rest) in source.positions.iter().enumerate() {
            let moved = jelly_out.positions[index].distance(*rest);
            if pinned[index] > 0.5 {
                assert!(moved < 1e-4, "pinned point {index} moved {moved}");
                assert!(v[index].length() < 1e-4);
                pinned_still += 1;
            } else if moved > 0.02 {
                free_moved += 1;
            }
        }
        assert!(pinned_still >= top.len(), "pinned points {pinned_still}");
        assert!(free_moved > 10, "free points sagged: {free_moved}");
        let sag = |geometry: &Geometry| {
            let mut total = 0.0f32;
            let mut count = 0usize;
            for (index, point) in geometry.positions.iter().enumerate() {
                if pinned[index] <= 0.5 {
                    total += source.positions[index].y - point.y;
                    count += 1;
                }
            }
            total / count.max(1) as f32
        };
        let jelly_sag = sag(&jelly_out);
        let rubber_sag = sag(&rubber_out);
        assert!(
            jelly_sag > 0.02 && rubber_sag > 0.005,
            "the free points sag: jelly {jelly_sag} rubber {rubber_sag}"
        );
        assert!(
            rubber_sag < jelly_sag,
            "rubber sags less than jelly: rubber {rubber_sag} vs jelly {jelly_sag}"
        );
        // An empty pin group or a bad surface reports an error.
        let mut missing = jelly.clone();
        missing.0[F_PIN] = Value::Text("nope".to_string());
        let out = fem_geometry(&[Some(&source)], &missing);
        assert!(
            detail_text(&out, "fem_error").is_some_and(|text| text.contains("nope")),
            "a pin group with no points reports an error"
        );
        let mut points_only = Geometry::new();
        points_only.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        let out = fem_geometry(&[Some(&points_only)], &jelly);
        assert!(
            detail_text(&out, "fem_error").is_some_and(|text| text.contains("triangle")),
            "point-only input reports that a triangle surface is needed"
        );
    }

    #[test]
    fn fem_reads_colliders_from_input_2_and_reports_errors() {
        let mut sphere = Geometry::new();
        sphere.add_point(Vec3::new(0.0, 0.65, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        sphere
            .attributes
            .floats
            .insert("radius".to_string(), vec![0.4]);
        let mut values = fem_params("Jelly");
        values.0[F_FRAME] = Value::Float(36.0);
        let out = fem_geometry(&[None, Some(&sphere)], &values);
        assert!(detail_text(&out, "fem_error").is_none());
        assert!(out.positions.iter().all(|point| point.is_finite()));
        for point in &out.positions {
            assert!(
                point.distance(Vec3::new(0.0, 0.65, 0.0)) > 0.4 - 0.03,
                "surface point {point:?} stays outside the sphere"
            );
        }
        // A Collision Ground payload sets the floor height.
        let mut ground = Geometry::new();
        ground.ground = Some(crate::rigid::GroundPlane {
            height: 0.5,
            friction: 0.5,
            restitution: 0.0,
        });
        let out = fem_geometry(&[None, Some(&ground)], &values);
        assert!(
            out.bounds().min.y >= 0.5 - 1e-3,
            "floor {}",
            out.bounds().min.y
        );
        // Invalid values report a readable error.
        let mut bad = fem_params("Jelly");
        bad.0[F_POISSON] = Value::Float(0.6);
        let out = fem_geometry(&[], &bad);
        assert!(
            detail_text(&out, "fem_error").is_some_and(|text| text.contains("Poisson")),
            "Poisson ratio out of range reports an error"
        );
        let mut bad = fem_params("Jelly");
        bad.0[F_YOUNGS] = Value::Float(0.0);
        let out = fem_geometry(&[], &bad);
        assert!(
            detail_text(&out, "fem_error").is_some_and(|text| text.contains("Young's modulus")),
            "zero modulus reports an error"
        );
        // A stiff, finely resolved block needs the substep cap, which scales
        // the modulus and reports the factor.
        let mut stiff = fem_params("Rubber");
        stiff.0[F_YOUNGS] = Value::Float(190_000.0);
        stiff.0[F_POISSON] = Value::Float(0.3);
        stiff.0[F_DENSITY] = Value::Float(100.0);
        stiff.0[F_RESOLUTION] = Value::Int(10);
        stiff.0[F_CFL] = Value::Float(0.05);
        let out = fem_geometry(&[], &stiff);
        assert_eq!(detail(&out, "fem_substeps"), MAX_SUBSTEPS as f32);
        assert!(detail(&out, "fem_stiffness_scale") < 1.0);
        assert!(out.positions.iter().all(|point| point.is_finite()));
    }

    #[test]
    fn fem_is_deterministic_and_frame_clamps_to_the_range() {
        let mut values = fem_params("Jelly");
        values.0[F_FRAME] = Value::Float(20.0);
        let first = fem_geometry(&[], &values);
        let second = fem_geometry(&[], &values);
        assert_eq!(first.positions, second.positions);
        let mut clamped = values.clone();
        clamped.0[F_FRAME] = Value::Float(1000.0);
        let third = fem_geometry(&[], &clamped);
        let mut end = values.clone();
        end.0[F_FRAME] = Value::Float(48.0);
        let fourth = fem_geometry(&[], &end);
        assert_eq!(third.positions, fourth.positions);
        let mut start = values.clone();
        start.0[F_FRAME] = Value::Float(1.0);
        let rest = fem_geometry(&[], &start);
        assert!((rest.bounds().size().y - 0.85).abs() < 1e-4);
    }

    #[test]
    fn softbody_presets_are_exposed_as_builtin_node_presets() {
        use crate::nodes::NodeKind;
        let mpm = crate::recipes::builtin_presets(NodeKind::Mpm);
        let names: Vec<&str> = mpm.iter().map(|preset| preset.name.as_str()).collect();
        assert!(names.contains(&"Snow") && names.contains(&"Sand") && names.contains(&"Mud"));
        for preset in &mpm {
            let table = find_mpm_preset(&preset.name).expect("preset table");
            assert_eq!(preset.kind, NodeKind::Mpm);
            assert_eq!(preset.params.f(M_COHESION), table.cohesion);
            assert_eq!(preset.params.f(M_YOUNGS), table.youngs);
            assert_eq!(preset.params.ev(M_MATERIAL), table.material);
            assert_eq!(preset.params.f(M_DENSITY), table.density);
        }
        let fem = crate::recipes::builtin_presets(NodeKind::Fem);
        let names: Vec<&str> = fem.iter().map(|preset| preset.name.as_str()).collect();
        assert!(names.contains(&"Jelly") && names.contains(&"Rubber") && names.contains(&"Soft"));
        for preset in &fem {
            let table = find_fem_preset(&preset.name).expect("preset table");
            assert_eq!(preset.kind, NodeKind::Fem);
            assert_eq!(preset.params.f(F_YOUNGS), table.youngs);
            assert_eq!(preset.params.f(F_DAMPING), table.damping);
        }
    }
}
