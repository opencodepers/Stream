//! Impulse-based rigid body solver for fractured pieces.
//!
//! Every piece gets a mass from its volume, a small isotropic inertia, and
//! contact impulses at its vertices against a ground plane and a sphere.
//! Different pieces collide through their real shape: a convex hull per piece
//! (GJK/EPA) or the piece triangle mesh (vertex against triangle), chosen by
//! the Piece collision menu. Glue bonds keep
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
    /// Rest-pose world position of the bond contact, used to draw the glue.
    #[serde(default)]
    pub contact: Vec3,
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
    /// Piece-to-piece collision shape: convex hull or triangle mesh.
    pub collision_mode: CollisionMode,
    /// Draw intact glue bonds as markers in the output geometry.
    pub show_glue: bool,
    /// Constraint geometry passed to the solver next to the glue payload.
    pub constraints: Vec<crate::constraints::Constraint>,
}

/// Piece-to-piece collision shape selected on the RBD Solve node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollisionMode {
    /// Each piece collides as its convex hull (GJK/EPA).
    Hull,
    /// Each piece collides as its triangle mesh (vertex against triangle).
    Mesh,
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
            collision_mode: if p.ev(17) == 1 {
                CollisionMode::Mesh
            } else {
                CollisionMode::Hull
            },
            show_glue: p.bv(18),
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
    /// Largest contact impulse of the last stepped frame, an impact readout.
    #[serde(default)]
    pub impact: f32,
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
    /// Unique piece vertices in piece-local space, used for ground and sphere
    /// contacts and for mesh-mode collision.
    pub collision: Vec<Vec3>,
    /// Convex hull of the piece in piece-local space.
    pub hull: ConvexHull,
    /// Triangulated surface in piece-local space (mesh collision mode).
    pub triangles: Vec<[Vec3; 3]>,
    /// Mesh-mode probe points: vertices, edge midpoints and triangle
    /// centroids, so face-to-face overlaps without a vertex inside the other
    /// mesh are still found.
    pub probes: Vec<Vec3>,
    /// Bounding radius for the broad phase.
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
        // Piece triangles in local space: every triangle whose three points
        // belong to this piece.
        let members: std::collections::HashSet<u32> = indices.iter().copied().collect();
        let mut triangles: Vec<[Vec3; 3]> = Vec::new();
        for tri in geometry.indices.chunks_exact(3) {
            if members.contains(&tri[0]) && members.contains(&tri[1]) && members.contains(&tri[2]) {
                let (Some(&a), Some(&b), Some(&c)) = (
                    geometry.positions.get(tri[0] as usize),
                    geometry.positions.get(tri[1] as usize),
                    geometry.positions.get(tri[2] as usize),
                ) else {
                    continue;
                };
                let tri = [a - center, b - center, c - center];
                let area = (tri[1] - tri[0]).cross(tri[2] - tri[0]).length_squared();
                if area > 1e-14 {
                    triangles.push(tri);
                }
            }
        }
        let mut probes = collision.clone();
        for tri in &triangles {
            probes.push((tri[0] + tri[1] + tri[2]) / 3.0);
            probes.push((tri[0] + tri[1]) * 0.5);
            probes.push((tri[1] + tri[2]) * 0.5);
            probes.push((tri[2] + tri[0]) * 0.5);
        }
        let hull = ConvexHull::from_points(&collision);
        let mass = volume.abs().max(1e-4);
        let inertia = (0.24 * mass * radius * radius).max(1e-5);
        // Broad-phase radius: the bounding sphere is only a cheap rejection
        // test; the real contact test uses the hull or the mesh.
        let contact_radius = (radius * 1.02).max(0.02);
        pieces.push(RigidPiece {
            id,
            indices,
            center,
            local,
            collision,
            hull,
            triangles,
            probes,
            contact_radius,
            mass,
            inv_inertia: 1.0 / inertia,
        });
    }
    pieces
}

// ---- piece collision shapes ---------------------------------------------------

/// Convex hull of one piece in piece-local space.
#[derive(Clone, Debug, Default)]
pub struct ConvexHull {
    pub vertices: Vec<Vec3>,
    pub faces: Vec<[u32; 3]>,
    pub normals: Vec<Vec3>,
    pub edges: Vec<(u32, u32)>,
}

fn face_normal(points: &[Vec3], face: &[u32; 3]) -> Vec3 {
    let a = points[face[0] as usize];
    let b = points[face[1] as usize];
    let c = points[face[2] as usize];
    (b - a).cross(c - a).normalize_or_zero()
}

fn orient_face(points: &[Vec3], face: &mut [u32; 3], inside: Vec3) {
    let a = points[face[0] as usize];
    let normal = face_normal(points, face);
    if normal.length_squared() < 1e-14 {
        face.swap(1, 2);
        return;
    }
    if normal.dot(inside - a) > 0.0 {
        face.swap(1, 2);
    }
}

fn support(points: &[Vec3], direction: Vec3) -> Vec3 {
    let mut best = points[0];
    let mut best_dot = best.dot(direction);
    for &point in &points[1..] {
        let dot = point.dot(direction);
        if dot > best_dot {
            best_dot = dot;
            best = point;
        }
    }
    best
}

fn support_difference(a: &[Vec3], b: &[Vec3], direction: Vec3) -> Vec3 {
    support(a, direction) - support(b, -direction)
}

impl ConvexHull {
    /// Incremental 3D hull. Degenerate (flat or tiny) point sets fall back to
    /// the axis-aligned box around them.
    pub fn from_points(points: &[Vec3]) -> Self {
        let mut pts: Vec<Vec3> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for point in points {
            if point.is_finite() && seen.insert(point_key(*point)) {
                pts.push(*point);
            }
        }
        if pts.len() < 4 {
            return Self::box_hull(&pts);
        }
        let mut i0 = 0usize;
        for (index, point) in pts.iter().enumerate() {
            if point.x < pts[i0].x {
                i0 = index;
            }
        }
        let p0 = pts[i0];
        let mut i1 = usize::MAX;
        let mut best = 0.0f32;
        for (index, point) in pts.iter().enumerate() {
            let d = point.distance_squared(p0);
            if d > best {
                best = d;
                i1 = index;
            }
        }
        if i1 == usize::MAX || best < 1e-12 {
            return Self::box_hull(&pts);
        }
        let line = (pts[i1] - p0).normalize();
        let mut i2 = usize::MAX;
        let mut best = 0.0f32;
        for (index, point) in pts.iter().enumerate() {
            let d = (*point - p0).cross(line).length_squared();
            if d > best {
                best = d;
                i2 = index;
            }
        }
        if i2 == usize::MAX || best < 1e-12 {
            return Self::box_hull(&pts);
        }
        let plane = (pts[i1] - p0).cross(pts[i2] - p0).normalize();
        let mut i3 = usize::MAX;
        let mut best = 0.0f32;
        for (index, point) in pts.iter().enumerate() {
            let d = (*point - p0).dot(plane).abs();
            if d > best {
                best = d;
                i3 = index;
            }
        }
        if i3 == usize::MAX || best < 1e-9 {
            return Self::box_hull(&pts);
        }
        let tet = [i0, i1, i2, i3];
        let inside = (pts[i0] + pts[i1] + pts[i2] + pts[i3]) * 0.25;
        let mut faces: Vec<[u32; 3]> = vec![
            [tet[0] as u32, tet[1] as u32, tet[2] as u32],
            [tet[0] as u32, tet[3] as u32, tet[1] as u32],
            [tet[0] as u32, tet[2] as u32, tet[3] as u32],
            [tet[1] as u32, tet[3] as u32, tet[2] as u32],
        ];
        for face in &mut faces {
            orient_face(&pts, face, inside);
        }
        for index in 0..pts.len() {
            if tet.contains(&index) {
                continue;
            }
            let point = pts[index];
            let visible: Vec<usize> = faces
                .iter()
                .enumerate()
                .filter(|(_, face)| {
                    face_normal(&pts, face).dot(point - pts[face[0] as usize]) > 1e-6
                })
                .map(|(face_index, _)| face_index)
                .collect();
            if visible.is_empty() {
                continue;
            }
            let mut directed: Vec<(u32, u32)> = Vec::new();
            for &face_index in &visible {
                let face = faces[face_index];
                for k in 0..3 {
                    directed.push((face[k], face[(k + 1) % 3]));
                }
            }
            let horizon: Vec<(u32, u32)> = directed
                .iter()
                .filter(|(a, b)| !directed.iter().any(|(c, d)| c == b && d == a))
                .copied()
                .collect();
            let mut next: Vec<[u32; 3]> = faces
                .iter()
                .enumerate()
                .filter(|(face_index, _)| !visible.contains(face_index))
                .map(|(_, face)| *face)
                .collect();
            for (a, b) in horizon {
                let mut face = [a, b, index as u32];
                orient_face(&pts, &mut face, inside);
                if face_normal(&pts, &face).length_squared() > 1e-14 {
                    next.push(face);
                }
            }
            faces = next;
            if faces.len() > 2048 {
                break;
            }
        }
        let mut remap: HashMap<u32, u32> = HashMap::new();
        let mut vertices: Vec<Vec3> = Vec::new();
        let mut out_faces: Vec<[u32; 3]> = Vec::with_capacity(faces.len());
        for face in &faces {
            let mut tri = [0u32; 3];
            for k in 0..3 {
                let old = face[k];
                let id = *remap.entry(old).or_insert_with(|| {
                    let id = vertices.len() as u32;
                    vertices.push(pts[old as usize]);
                    id
                });
                tri[k] = id;
            }
            if tri[0] != tri[1] && tri[1] != tri[2] && tri[0] != tri[2] {
                out_faces.push(tri);
            }
        }
        if out_faces.len() < 4 || vertices.len() < 4 {
            return Self::box_hull(&pts);
        }
        let normals: Vec<Vec3> = out_faces
            .iter()
            .map(|face| face_normal(&vertices, face))
            .collect();
        let mut edge_set: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::new();
        let mut edges = Vec::new();
        for face in &out_faces {
            for k in 0..3 {
                let a = face[k];
                let b = face[(k + 1) % 3];
                let key = if a < b { (a, b) } else { (b, a) };
                if edge_set.insert(key) {
                    edges.push(key);
                }
            }
        }
        Self {
            vertices,
            faces: out_faces,
            normals,
            edges,
        }
    }

    /// Conservative box hull for flat or tiny point sets.
    fn box_hull(points: &[Vec3]) -> Self {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for point in points {
            min = min.min(*point);
            max = max.max(*point);
        }
        if !min.is_finite() || !max.is_finite() {
            min = Vec3::splat(-0.05);
            max = Vec3::splat(0.05);
        }
        let pad = Vec3::splat(((max - min).max_element() * 0.02).max(0.002));
        let min = min - pad;
        let max = max + pad;
        let vertices = vec![
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(max.x, max.y, min.z),
            Vec3::new(min.x, max.y, min.z),
            Vec3::new(min.x, min.y, max.z),
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(max.x, max.y, max.z),
            Vec3::new(min.x, max.y, max.z),
        ];
        let faces: Vec<[u32; 3]> = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [2, 3, 7],
            [2, 7, 6],
            [0, 4, 7],
            [0, 7, 3],
            [1, 2, 6],
            [1, 6, 5],
        ];
        let normals = faces
            .iter()
            .map(|face| face_normal(&vertices, face))
            .collect();
        let mut edges = Vec::new();
        for face in &faces {
            for k in 0..3 {
                let a = face[k];
                let b = face[(k + 1) % 3];
                let key = if a < b { (a, b) } else { (b, a) };
                if !edges.contains(&key) {
                    edges.push(key);
                }
            }
        }
        Self {
            vertices,
            faces,
            normals,
            edges,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Contact {
    /// Unit normal pushing piece A away from piece B.
    normal: Vec3,
    penetration: f32,
    point: Vec3,
}

/// Closest point on the triangle `abc` to `p`, with barycentric weights
/// (Ericson, Real-Time Collision Detection).
fn closest_on_triangle(a: Vec3, b: Vec3, c: Vec3, p: Vec3) -> (Vec3, f32, f32, f32) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, 1.0, 0.0, 0.0);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, 0.0, 1.0, 0.0);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, 1.0 - v, v, 0.0);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, 0.0, 0.0, 1.0);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, 1.0 - w, 0.0, w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, 0.0, 1.0 - w, w);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, 1.0 - v - w, v, w)
}

fn origin_in_tetra(t: &[Vec3; 4]) -> bool {
    for skip in 0..4 {
        let face: Vec<Vec3> = (0..4).filter(|i| *i != skip).map(|i| t[i]).collect();
        let mut normal = (face[1] - face[0]).cross(face[2] - face[0]);
        if normal.length_squared() < 1e-20 {
            continue;
        }
        let opposite = t[skip];
        if normal.dot(opposite - face[0]) > 0.0 {
            normal = -normal;
        }
        if normal.dot(-face[0]) > 1e-7 {
            return false;
        }
    }
    true
}

/// Reduce the simplex to the feature closest to the origin. Returns the new
/// search direction, or `None` when the origin is inside the four-point
/// simplex (or the simplex is degenerate).
fn reduce_simplex(simplex: &mut Vec<Vec3>) -> Option<Vec3> {
    match simplex.len() {
        1 => {
            if simplex[0].length_squared() < 1e-14 {
                return None;
            }
            Some(-simplex[0])
        }
        2 => {
            let (a, b) = (simplex[0], simplex[1]);
            let ab = b - a;
            let denom = ab.length_squared();
            let t = if denom > 1e-16 {
                (-a).dot(ab) / denom
            } else {
                0.0
            };
            let t = t.clamp(0.0, 1.0);
            let q = a + ab * t;
            if q.length_squared() < 1e-14 {
                // The origin lies on the segment: continue perpendicular to
                // it so the simplex can grow into a tetrahedron.
                let mut d = ab.cross(Vec3::X);
                if d.length_squared() < 1e-10 {
                    d = ab.cross(Vec3::Y);
                }
                return Some(d);
            }
            if t <= 1e-6 {
                simplex.clear();
                simplex.push(a);
            } else if t >= 1.0 - 1e-6 {
                simplex.clear();
                simplex.push(b);
            }
            Some(-q)
        }
        3 => {
            let (q, wa, wb, wc) =
                closest_on_triangle(simplex[0], simplex[1], simplex[2], Vec3::ZERO);
            if q.length_squared() < 1e-14 {
                // The origin lies on the triangle: search perpendicular to
                // its plane for the fourth point.
                let normal = (simplex[1] - simplex[0]).cross(simplex[2] - simplex[0]);
                if normal.length_squared() < 1e-20 {
                    return None;
                }
                return Some(normal.normalize());
            }
            let old = [simplex[0], simplex[1], simplex[2]];
            let weights = [wa, wb, wc];
            simplex.clear();
            for (index, weight) in weights.iter().enumerate() {
                if *weight > 1e-6 {
                    simplex.push(old[index]);
                }
            }
            if simplex.is_empty() {
                simplex.push(old[0]);
            }
            Some(-q)
        }
        _ => {
            let tetra = [simplex[0], simplex[1], simplex[2], simplex[3]];
            if origin_in_tetra(&tetra) {
                return None;
            }
            // Closest point on one of the four faces.
            let mut best: Option<(f32, [usize; 3])> = None;
            const FACES: [[usize; 3]; 4] = [[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]];
            for face in FACES {
                let (q, _, _, _) =
                    closest_on_triangle(tetra[face[0]], tetra[face[1]], tetra[face[2]], Vec3::ZERO);
                let distance = q.length_squared();
                if best.is_none_or(|(best_distance, _)| distance < best_distance) {
                    best = Some((distance, face));
                }
            }
            let Some((_, face)) = best else {
                return None;
            };
            let old = tetra;
            simplex.clear();
            for index in face {
                simplex.push(old[index]);
            }
            reduce_simplex(simplex)
        }
    }
}

/// GJK boolean intersection: returns a tetrahedron of the Minkowski difference
/// that contains the origin, or `None` when the hulls do not overlap.
fn gjk_intersect(wa: &[Vec3], wb: &[Vec3], ca: Vec3, cb: Vec3) -> Option<[Vec3; 4]> {
    if wa.is_empty() || wb.is_empty() {
        return None;
    }
    let mut direction = cb - ca;
    if direction.length_squared() < 1e-12 {
        direction = Vec3::X;
    }
    let first = support_difference(wa, wb, direction);
    if first.dot(direction) < 0.0 {
        return None;
    }
    let mut simplex: Vec<Vec3> = vec![first];
    direction = -first;
    for _ in 0..64 {
        if direction.length_squared() < 1e-16 {
            return None;
        }
        let point = support_difference(wa, wb, direction);
        if point.dot(direction) <= 1e-8 {
            return None;
        }
        if simplex.iter().any(|q| q.distance_squared(point) < 1e-14) {
            return None;
        }
        simplex.push(point);
        match reduce_simplex(&mut simplex) {
            Some(next) => direction = next,
            None => {
                if simplex.len() == 4 {
                    return Some([simplex[0], simplex[1], simplex[2], simplex[3]]);
                }
                return None;
            }
        }
    }
    None
}

/// Expanding polytope: minimum translation vector from a tetrahedron that
/// contains the origin. Returns the unit normal (pushing A away from B) and
/// the penetration depth.
fn epa(wa: &[Vec3], wb: &[Vec3], tetra: [Vec3; 4]) -> Option<(Vec3, f32)> {
    let mut vertices: Vec<Vec3> = tetra.to_vec();
    // Faces are (i, j, k, outward normal, distance from origin).
    let mut faces: Vec<(usize, usize, usize, Vec3, f32)> = Vec::new();
    // Build a face with outward CCW winding (seen from outside), so shared
    // horizon edges appear in opposite directions and cancel correctly.
    let make_face = |vertices: &[Vec3],
                     i: usize,
                     j: usize,
                     k: usize|
     -> Option<(usize, usize, usize, Vec3, f32)> {
        let a = vertices[i];
        let b = vertices[j];
        let c = vertices[k];
        let mut normal = (b - a).cross(c - a);
        if normal.length_squared() < 1e-20 {
            return None;
        }
        normal = normal.normalize();
        if normal.dot(a) < 0.0 {
            normal = -normal;
            Some((i, k, j, normal, a.dot(normal)))
        } else {
            Some((i, j, k, normal, a.dot(normal)))
        }
    };
    for (i, j, k) in [(0, 1, 2), (0, 2, 3), (0, 3, 1), (1, 3, 2)] {
        if let Some(face) = make_face(&vertices, i, j, k) {
            faces.push(face);
        }
    }
    let mut best = (Vec3::Y, 0.0f32);
    for _ in 0..64 {
        if faces.is_empty() {
            break;
        }
        let mut closest = 0usize;
        for index in 1..faces.len() {
            if faces[index].4 < faces[closest].4 {
                closest = index;
            }
        }
        let (_, _, _, normal, distance) = faces[closest];
        let point = support_difference(wa, wb, normal);
        let reach = point.dot(normal);
        best = (normal, distance);
        if reach - distance < 1e-4 {
            break;
        }
        let mut visible = vec![false; faces.len()];
        let mut removed: Vec<usize> = Vec::new();
        for (index, face) in faces.iter().enumerate() {
            if face.3.dot(point - vertices[face.0]) > 1e-6 {
                visible[index] = true;
                removed.push(index);
            }
        }
        if removed.is_empty() {
            break;
        }
        let mut edge_count: HashMap<(usize, usize), usize> = HashMap::new();
        for &index in &removed {
            let face = faces[index];
            for edge in [(face.0, face.1), (face.1, face.2), (face.2, face.0)] {
                *edge_count.entry(edge).or_default() += 1;
            }
        }
        let mut horizon: Vec<(usize, usize)> = Vec::new();
        for &index in &removed {
            let face = faces[index];
            for (a, b) in [(face.0, face.1), (face.1, face.2), (face.2, face.0)] {
                if !edge_count.contains_key(&(b, a)) {
                    horizon.push((a, b));
                }
            }
        }
        let new_index = vertices.len();
        vertices.push(point);
        let mut next: Vec<(usize, usize, usize, Vec3, f32)> = faces
            .iter()
            .enumerate()
            .filter(|(index, _)| !visible[*index])
            .map(|(_, face)| *face)
            .collect();
        for (a, b) in horizon {
            if let Some(face) = make_face(&vertices, a, b, new_index) {
                next.push(face);
            }
        }
        if next.len() > 512 {
            break;
        }
        faces = next;
    }
    if best.1 > 1e-6 && best.1.is_finite() && best.0.is_finite() {
        Some(best)
    } else {
        None
    }
}

/// Convex hull contact between two world-space hulls (GJK for the overlap,
/// EPA for the penetration depth and normal).
fn hull_contact(wa: &[Vec3], wb: &[Vec3], ca: Vec3, cb: Vec3) -> Option<Contact> {
    let tetra = gjk_intersect(wa, wb, ca, cb)?;
    let (outward, depth) = epa(wa, wb, tetra)?;
    if depth <= 1e-5 || !outward.is_finite() {
        return None;
    }
    // EPA's vector points from the origin to the nearest face of A - B;
    // moving A by the opposite vector separates the hulls.
    let normal = -outward;
    let point = (support(wa, normal) + support(wb, -normal)) * 0.5;
    Some(Contact {
        normal,
        penetration: depth,
        point,
    })
}

/// Mesh-mode contact: every vertex of one piece tested against the triangles
/// of the other (a point inside the mesh behind its outward face), in both
/// directions.
fn mesh_contact(va: &[Vec3], ta: &[[Vec3; 3]], vb: &[Vec3], tb: &[[Vec3; 3]]) -> Option<Contact> {
    let mut best: Option<Contact> = None;
    let mut probe =
        |vertices: &[Vec3], triangles: &[[Vec3; 3]], sign: f32, best: &mut Option<Contact>| {
            for &vertex in vertices {
                // A vertex inside a closed mesh is behind several face planes;
                // the nearest face (smallest penetration) is the exit contact.
                let mut nearest: Option<Contact> = None;
                for tri in triangles {
                    let a = tri[0];
                    let normal = (tri[1] - a).cross(tri[2] - a);
                    if normal.length_squared() < 1e-14 {
                        continue;
                    }
                    let normal = normal.normalize();
                    let signed = (vertex - a).dot(normal);
                    if signed >= -1e-5 || signed < -0.4 {
                        continue;
                    }
                    // The perpendicular projection must land inside the
                    // triangle: all three barycentric weights positive.
                    let (_, wa, wb, wc) = closest_on_triangle(tri[0], tri[1], tri[2], vertex);
                    if wa <= 1e-4 || wb <= 1e-4 || wc <= 1e-4 {
                        continue;
                    }
                    let penetration = -signed;
                    if nearest
                        .as_ref()
                        .is_none_or(|contact| penetration < contact.penetration)
                    {
                        nearest = Some(Contact {
                            normal: normal * sign,
                            penetration,
                            point: vertex,
                        });
                    }
                }
                if let Some(contact) = nearest
                    && best
                        .as_ref()
                        .is_none_or(|current| contact.penetration > current.penetration)
                {
                    *best = Some(contact);
                }
            }
        };
    probe(va, tb, 1.0, &mut best);
    probe(vb, ta, -1.0, &mut best);
    best
}

struct WorldShape {
    hull: Vec<Vec3>,
    vertices: Vec<Vec3>,
    triangles: Vec<[Vec3; 3]>,
}

impl WorldShape {
    fn new(piece: &RigidPiece, position: Vec3, rotation: Quat, mode: CollisionMode) -> Self {
        let hull = piece
            .hull
            .vertices
            .iter()
            .map(|vertex| position + rotation * *vertex)
            .collect();
        let vertices = if mode == CollisionMode::Mesh {
            piece
                .probes
                .iter()
                .map(|vertex| position + rotation * *vertex)
                .collect()
        } else {
            Vec::new()
        };
        let triangles = if mode == CollisionMode::Mesh {
            piece
                .triangles
                .iter()
                .map(|tri| {
                    [
                        position + rotation * tri[0],
                        position + rotation * tri[1],
                        position + rotation * tri[2],
                    ]
                })
                .collect()
        } else {
            Vec::new()
        };
        Self {
            hull,
            vertices,
            triangles,
        }
    }
}

fn resolve_pair_contact(
    ca: &mut WorkCluster,
    cb: &mut WorkCluster,
    contact: &Contact,
    restitution: f32,
    friction: f32,
) -> f32 {
    let normal = contact.normal;
    let ra = contact.point - ca.c;
    let rb = contact.point - cb.c;
    let va = ca.v + ca.w.cross(ra);
    let vb = cb.v + cb.w.cross(rb);
    let relative = va - vb;
    let vn = relative.dot(normal);
    if vn >= 0.0 {
        return 0.0;
    }
    let bounce = if vn < -0.8 { restitution } else { 0.0 };
    let inv = inverse_effective_mass(ca, ra, normal) + inverse_effective_mass(cb, rb, normal);
    if inv <= 1e-9 {
        return 0.0;
    }
    let jn = -(1.0 + bounce) * vn / inv;
    if jn <= 0.0 {
        return 0.0;
    }
    apply_impulse(ca, ra, normal * jn);
    apply_impulse(cb, rb, -normal * jn);
    ca.impulse += jn * 0.5;
    cb.impulse += jn * 0.5;
    let va = ca.v + ca.w.cross(ra);
    let vb = cb.v + cb.w.cross(rb);
    let relative = va - vb;
    let tangential = relative - normal * relative.dot(normal);
    let speed = tangential.length();
    if speed > 1e-5 {
        let tangent = tangential / speed;
        let inv_t =
            inverse_effective_mass(ca, ra, tangent) + inverse_effective_mass(cb, rb, tangent);
        if inv_t > 1e-9 {
            let jt = (-speed / inv_t).clamp(-friction * jn, friction * jn);
            apply_impulse(ca, ra, tangent * jt);
            apply_impulse(cb, rb, -tangent * jt);
        }
    }
    jn
}

/// Append one octahedron marker (8 triangles) at `center`.
fn push_glue_marker(out: &mut Geometry, center: Vec3, size: f32, color: Vec3) {
    let axes = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ];
    let base = out.positions.len() as u32;
    for axis in axes {
        out.add_point(center + axis * size, axis, color, size.max(0.01));
    }
    // Corners: +X, -X, +Y, -Y, +Z, -Z.
    let faces = [
        [0, 2, 4],
        [2, 1, 4],
        [1, 3, 4],
        [3, 0, 4],
        [2, 0, 5],
        [1, 2, 5],
        [3, 1, 5],
        [0, 3, 5],
    ];
    for face in faces {
        out.add_polygon(&[base + face[0], base + face[1], base + face[2]]);
    }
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
        impact: 0.0,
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
    let mode = config.collision_mode;
    let mut frame_impact = 0.0f32;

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

        // Piece-to-piece contacts between different clusters: each piece uses
        // its real shape (convex hull or mesh), with the bounding sphere only
        // as a cheap broad-phase reject.
        let cluster_count = clusters.len();
        if cluster_count > 1 {
            let mut world: Vec<Option<WorldShape>> = (0..pieces.len()).map(|_| None).collect();
            for cluster in &clusters {
                for (member, &(piece_index, _, _)) in cluster.members.iter().enumerate() {
                    let (position, rotation) = cluster.world[member];
                    world[piece_index] = Some(WorldShape::new(
                        &pieces[piece_index],
                        position,
                        rotation,
                        mode,
                    ));
                }
            }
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
                            let sum = radius_a + radius_b;
                            if delta.length_squared() >= sum * sum {
                                continue;
                            }
                            let (Some(shape_a), Some(shape_b)) =
                                (world[piece_a].as_ref(), world[piece_b].as_ref())
                            else {
                                continue;
                            };
                            let contact = match mode {
                                CollisionMode::Hull => {
                                    hull_contact(&shape_a.hull, &shape_b.hull, center_a, center_b)
                                }
                                CollisionMode::Mesh => mesh_contact(
                                    &shape_a.vertices,
                                    &shape_a.triangles,
                                    &shape_b.vertices,
                                    &shape_b.triangles,
                                ),
                            };
                            let Some(contact) = contact else {
                                continue;
                            };
                            let penetration = contact.penetration.min(0.25);
                            resolve_pair_contact(ca, cb, &contact, restitution, friction);
                            let weight_a = ca.inv_mass / (ca.inv_mass + cb.inv_mass);
                            let weight_b = 1.0 - weight_a;
                            ca.correction += contact.normal * penetration * weight_a;
                            cb.correction -= contact.normal * penetration * weight_b;
                        }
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
        // Pair corrections can push a piece down into the floor; lift each
        // cluster so its lowest vertex stays on or above the ground plane.
        for cluster in &mut clusters {
            let mut deepest = 0.0f32;
            for member in 0..cluster.members.len() {
                let piece_index = cluster.members[member].0;
                let (world_position, world_rotation) = cluster.world[member];
                for local in &pieces[piece_index].collision {
                    let point = world_position + world_rotation * *local;
                    deepest = deepest.max(ground - point.y);
                }
            }
            if deepest > 0.0 {
                cluster.c.y += deepest;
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
                // Real glue is not perfectly uniform: each bond has a small
                // deterministic strength variation around the node's breaking
                // force, so an impact breaks the weak bonds first and leaves
                // the stronger ones holding.
                let jitter = 0.75 + 0.5 * hash01(config.seed, bond_index as u32 * 7 + 3);
                if ca == cb && clusters[ca].impulse > bond.threshold * jitter {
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
        let substep_impact = clusters
            .iter()
            .map(|cluster| cluster.impulse)
            .fold(0.0f32, f32::max);
        frame_impact = frame_impact.max(substep_impact);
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
    state.impact = frame_impact;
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
            let mut nearest = f32::MAX;
            let mut contact = Vec3::ZERO;
            'search: for &a in &ranges[i].1 {
                let Some(&pa) = geometry.positions.get(a as usize) else {
                    continue;
                };
                for &b in &ranges[j].1 {
                    let Some(&pb) = geometry.positions.get(b as usize) else {
                        continue;
                    };
                    let distance = pa.distance_squared(pb);
                    if distance <= limit {
                        touching = true;
                        if distance < nearest {
                            nearest = distance;
                            contact = (pa + pb) * 0.5;
                        }
                    }
                }
            }
            if touching {
                bonds.push(GlueBond {
                    a: ranges[i].0,
                    b: ranges[j].0,
                    threshold: break_impulse,
                    contact,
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
                contact: constraint.target,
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
            // Glue display: every intact bond draws a bright magenta marker
            // sized by its strength; broken bonds lose their marker, so the
            // viewport and the render show where the glue still holds and
            // where the impact separated the pieces.
            let bond_strength = |index: usize, bond: &GlueBond| -> f32 {
                let jitter = 0.75 + 0.5 * hash01(config.seed, index as u32 * 7 + 3);
                bond.threshold * jitter
            };
            let max_threshold = bonds
                .iter()
                .enumerate()
                .map(|(index, bond)| bond_strength(index, bond))
                .fold(0.0f32, f32::max);
            let mut markers = 0usize;
            let mut strength_sum = 0.0f32;
            let mut remaining = 0usize;
            for (index, bond) in bonds.iter().enumerate() {
                if bond.threshold <= 0.0 {
                    continue;
                }
                let broken = result.state.broken.get(index).copied().unwrap_or(false);
                if broken {
                    continue;
                }
                remaining += 1;
                let strength = if max_threshold > 1e-6 {
                    (bond_strength(index, bond) / max_threshold).clamp(0.05, 1.0)
                } else {
                    0.5
                };
                strength_sum += strength;
                if !config.show_glue {
                    continue;
                }
                let Some(piece) = pieces.iter().find(|piece| piece.id == bond.a) else {
                    continue;
                };
                let Some(piece_index) = pieces.iter().position(|piece| piece.id == bond.a) else {
                    continue;
                };
                let Some(body) = result.state.bodies.get(piece_index) else {
                    continue;
                };
                let local = bond.contact - piece.center;
                let center = body.position + body.rotation * local;
                let size = 0.022 + 0.055 * strength;
                // Keep the glue bead sitting on the ground, not under it.
                let center = Vec3::new(center.x, center.y.max(config.ground + size), center.z);
                let color = Vec3::new(0.75, 0.20, 0.72).lerp(Vec3::new(1.0, 0.66, 0.94), strength);
                push_glue_marker(&mut out, center, size, color);
                markers += 1;
            }
            let broken_flag = result.state.broken.iter().filter(|flag| **flag).count();
            let mut broken_flags = crate::constraints::broken_points(geometry, &broken_links);
            broken_flags.resize(out.positions.len(), 0.0);
            out.attributes
                .floats
                .insert("broken".to_string(), broken_flags);
            out.detail_attributes
                .floats
                .insert("rbd_glue_remaining".to_string(), vec![remaining as f32]);
            out.detail_attributes
                .floats
                .insert("rbd_glue_broken".to_string(), vec![broken_flag as f32]);
            out.detail_attributes
                .floats
                .insert("rbd_glue_markers".to_string(), vec![markers as f32]);
            out.detail_attributes.floats.insert(
                "rbd_glue_strength".to_string(),
                vec![if remaining > 0 {
                    strength_sum / remaining as f32
                } else {
                    0.0
                }],
            );
            out.detail_attributes
                .floats
                .insert("rbd_impact".to_string(), vec![result.state.impact]);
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
        let mut pieces = extract_pieces(&fractured);
        assert!(!pieces.is_empty());
        // One isolated piece: the neighbouring pieces that touch it would
        // rightly resist the rotation through hull contact.
        pieces.truncate(1);
        let mut config = RbdConfig::from_values(&rbd_values(1.0, 0.0, Vec3::ZERO, 0.0, false));
        // Free spin in the air: the test checks the hinge limit, not floor
        // friction.
        config.gravity = 0.0;
        let mut state = initial_state(&config, &pieces, 0);
        state.bodies[0].position.y += 3.0;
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

    /// Eight corners and twelve outward triangles of a unit cube centred on
    /// `center`.
    fn cube_points(center: Vec3) -> Vec<Vec3> {
        let mut points = Vec::with_capacity(8);
        for &(x, y, z) in &[
            (-0.5f32, -0.5f32, -0.5f32),
            (0.5, -0.5, -0.5),
            (0.5, 0.5, -0.5),
            (-0.5, 0.5, -0.5),
            (-0.5, -0.5, 0.5),
            (0.5, -0.5, 0.5),
            (0.5, 0.5, 0.5),
            (-0.5, 0.5, 0.5),
        ] {
            points.push(center + Vec3::new(x, y, z));
        }
        points
    }

    const CUBE_TRIS: [[u32; 3]; 12] = [
        [0, 3, 2],
        [0, 2, 1],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 7, 6],
        [3, 6, 2],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];

    /// A geometry of two unit-cube pieces centred at (-offset, 0.5, 0) and
    /// (+offset, 0.5, 0), with the fracture payload extract_pieces reads.
    fn two_cube_pieces(offset: f32) -> Geometry {
        let mut geometry = Geometry::new();
        let mut pieces = Vec::new();
        for (index, cx) in [-offset, offset].iter().enumerate() {
            let center = Vec3::new(*cx, 0.5, 0.0);
            let base = geometry.positions.len() as u32;
            for point in cube_points(center) {
                geometry.add_point(point, Vec3::Y, Vec3::new(0.3, 0.55, 0.75), 1.0);
            }
            for tri in CUBE_TRIS {
                geometry.add_tri(base + tri[0], base + tri[1], base + tri[2]);
            }
            pieces.push(crate::fracture::PieceInfo {
                id: index as u32,
                start: base,
                count: 8,
                tri_start: index as u32 * 12,
                tri_count: 12,
                centroid: center,
                volume: 1.0,
                radius: 0.866_025_4,
            });
        }
        geometry.fracture = Some(crate::fracture::FractureInfo { pieces });
        geometry
    }

    #[test]
    fn hull_collision_rejects_sphere_overlap_and_reports_the_real_hull_contact() {
        let a = cube_points(Vec3::ZERO);
        let hull_a = ConvexHull::from_points(&a);
        assert_eq!(hull_a.vertices.len(), 8, "a cube hull has eight corners");
        assert_eq!(hull_a.faces.len(), 12, "a cube hull has twelve faces");
        // Two cubes with a 0.05 gap: the bounding spheres overlap heavily, the
        // hulls do not touch.
        let gap = cube_points(Vec3::new(1.05, 0.0, 0.0));
        let hull_gap = ConvexHull::from_points(&gap);
        assert!(
            0.866 * 2.0 > 1.05,
            "the old bounding spheres would have pushed these pieces apart"
        );
        assert!(
            hull_contact(
                &hull_a.vertices,
                &hull_gap.vertices,
                Vec3::ZERO,
                Vec3::new(1.05, 0.0, 0.0)
            )
            .is_none(),
            "separated hulls report no contact"
        );
        // Sliding B 0.10 into A gives a contact along -X with depth 0.10.
        let overlap = cube_points(Vec3::new(0.90, 0.0, 0.0));
        let hull_overlap = ConvexHull::from_points(&overlap);
        let contact = hull_contact(
            &hull_a.vertices,
            &hull_overlap.vertices,
            Vec3::ZERO,
            Vec3::new(0.90, 0.0, 0.0),
        )
        .expect("overlapping hulls touch");
        assert!(
            contact.normal.x < -0.99,
            "the normal pushes A away from B: {:?}",
            contact.normal
        );
        assert!(
            (contact.penetration - 0.10).abs() < 0.02,
            "penetration depth {}",
            contact.penetration
        );
        // A rotated cube still collides through its real hull: turn B 45
        // degrees about Y, its corners reach farther and the contact depth
        // changes from the axis-aligned case.
        let rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_4);
        let turned: Vec<Vec3> = gap
            .iter()
            .map(|point| rotation * (*point - Vec3::new(1.05, 0.0, 0.0)))
            .collect();
        let hull_turned = ConvexHull::from_points(&turned);
        let turned_contact = hull_contact(
            &hull_a.vertices,
            &hull_turned.vertices,
            Vec3::ZERO,
            Vec3::new(1.05, 0.0, 0.0),
        )
        .expect("the turned corner touches at 45 degrees");
        assert!(
            turned_contact.penetration > 0.1,
            "the diagonal corner reaches deeper than a flat face: {}",
            turned_contact.penetration
        );
    }

    #[test]
    fn mesh_collision_finds_a_vertex_piercing_a_triangle_mesh() {
        let a = cube_points(Vec3::ZERO);
        let b = cube_points(Vec3::new(0.98, 0.07, 0.11));
        let triangles = |points: &[Vec3]| -> Vec<[Vec3; 3]> {
            CUBE_TRIS
                .iter()
                .map(|tri| {
                    [
                        points[tri[0] as usize],
                        points[tri[1] as usize],
                        points[tri[2] as usize],
                    ]
                })
                .collect()
        };
        let ta = triangles(&a);
        let tb = triangles(&b);
        // B's left face sits 0.02 inside A's right face; the bounding spheres
        // overlap far more than the mesh does.
        let contact = mesh_contact(&a, &ta, &b, &tb).expect("a vertex of B pierces A");
        assert!(
            contact.normal.x < -0.9,
            "the normal pushes A away from B: {:?}",
            contact.normal
        );
        assert!(
            (contact.penetration - 0.02).abs() < 0.005,
            "mesh penetration depth {}",
            contact.penetration
        );
        // Pull B out until the meshes are disjoint (gap 0.05): no contact
        // even though the bounding spheres still overlap.
        let c = cube_points(Vec3::new(1.05, 0.1, 0.1));
        let tc = triangles(&c);
        assert!(
            mesh_contact(&a, &ta, &c, &tc).is_none(),
            "a 0.05 gap has no mesh contact"
        );
    }

    #[test]
    fn rbd_hull_and_mesh_modes_do_not_repel_touching_free_pieces_or_let_them_overlap() {
        for mode in [CollisionMode::Hull, CollisionMode::Mesh] {
            // Gap 0.12: hulls and meshes are apart, bounding spheres overlap.
            // The pieces must stay where they are, resting on the floor.
            let source = two_cube_pieces(0.56);
            let pieces = extract_pieces(&source);
            assert_eq!(pieces.len(), 2);
            let mut values = rbd_values(1.0, 0.0, Vec3::ZERO, 0.0, false);
            values.0[17] = Value::Enum(if mode == CollisionMode::Mesh { 1 } else { 0 });
            let mut config = RbdConfig::from_values(&values);
            config.gravity = 0.0;
            config.damping = 0.0;
            let mut state = initial_state(&config, &pieces, 0);
            for body in &mut state.bodies {
                body.angular = Vec3::ZERO;
                body.linear = Vec3::ZERO;
            }
            let before: Vec<Vec3> = state.bodies.iter().map(|body| body.position).collect();
            for _ in 0..20 {
                step_frame(&config, &pieces, &[], &[], &mut state);
            }
            let after: Vec<Vec3> = state.bodies.iter().map(|body| body.position).collect();
            let drift = (after[0] - before[0])
                .length()
                .max((after[1] - before[1]).length());
            assert!(
                drift < 0.01,
                "{mode:?}: free pieces 0.12 apart must not be pushed by the broad phase: drifted {drift}"
            );
            assert!(
                (after[0].x - after[1].x).abs() > 1.0,
                "the real shapes do not touch at a 0.12 gap"
            );

            // Overlap 0.14: the real shapes push the pieces apart to at least
            // their touching distance (1.0 for cubes) instead of the old
            // bounding-sphere distance (1.73).
            let source = two_cube_pieces(0.43);
            let pieces = extract_pieces(&source);
            let mut state = initial_state(&config, &pieces, 0);
            for body in &mut state.bodies {
                body.angular = Vec3::ZERO;
                body.linear = Vec3::ZERO;
            }
            let start_gap = (state.bodies[0].position.x - state.bodies[1].position.x).abs();
            for _ in 0..30 {
                step_frame(&config, &pieces, &[], &[], &mut state);
            }
            let end_gap = (state.bodies[0].position.x - state.bodies[1].position.x).abs();
            assert!(
                end_gap > start_gap + 0.05,
                "{mode:?}: overlapping pieces separate: {start_gap} -> {end_gap}"
            );
            assert!(
                end_gap <= 1.05,
                "{mode:?}: hull contact resolves at the surface (1.0), not the 1.73 bounding sphere: {end_gap}"
            );
            // Vertex-vs-triangle and hull contacts both keep every vertex out
            // of the other cube: no face of one cube is inside the other.
            let x_gap = end_gap;
            assert!(
                x_gap > 0.94,
                "{mode:?}: pieces never interpenetrate: {x_gap}"
            );
        }
    }

    #[test]
    fn rbd_reports_impact_and_draws_glue_markers_that_disappear_when_bonds_break() {
        let source = box_scene(Vec3::new(1.4, 1.4, 1.4), 2.0);
        let fractured =
            crate::nodes::evaluate(NodeKind::Fracture, &[Some(&source)], &fracture_params(6, 2));
        let kind = NodeKind::Glue;
        let mut glue_values = crate::nodes::defaults(kind);
        glue_values.0[0] = Value::Float(0.6);
        glue_values.0[1] = Value::Float(0.2);
        let glued = crate::nodes::evaluate(kind, &[Some(&fractured)], &glue_values);
        let kind = NodeKind::RbdSolve;
        let early = rbd_values(2.0, 0.0, Vec3::ZERO, 0.0, false);
        let settled = rbd_values(40.0, 0.0, Vec3::ZERO, 0.0, false);
        let held = crate::nodes::evaluate(kind, &[Some(&glued), None, Some(&glued)], &early);
        let scattered = crate::nodes::evaluate(kind, &[Some(&glued), None, Some(&glued)], &settled);
        let detail = |geometry: &Geometry, name: &str| geometry.detail_attributes.floats[name][0];
        let bonds = detail(&held, "rbd_bonds");
        assert!(bonds >= 2.0, "the fractured box has glue bonds: {bonds}");
        // Every intact bond draws one marker of six points and eight triangles.
        let base_points = glued.point_count();
        assert_eq!(detail(&held, "rbd_glue_remaining"), bonds);
        assert_eq!(detail(&held, "rbd_glue_markers"), bonds);
        assert_eq!(held.point_count(), base_points + bonds as usize * 6);
        let marker_colours = &held.colors[base_points..];
        assert_eq!(marker_colours.len(), bonds as usize * 6);
        assert!(
            marker_colours
                .iter()
                .all(|color| color.x > 0.7 && color.z > 0.6 && color.y < 0.7),
            "glue markers are bright magenta points: {:?}",
            marker_colours[0]
        );
        assert!(
            held.tri_count() > glued.tri_count(),
            "glue markers add triangles to the render output"
        );
        // Before the impact the glue still holds, at rest.
        assert_eq!(detail(&held, "rbd_glue_broken"), 0.0);
        // After the impact the impulse readout is live, bonds break, and the
        // broken bonds lose their markers so the separation shows.
        let broken = detail(&scattered, "rbd_broken");
        assert!(broken > 0.0, "the impact breaks glue: {broken}");
        assert_eq!(detail(&scattered, "rbd_glue_broken"), broken);
        assert_eq!(
            detail(&scattered, "rbd_glue_remaining") + broken,
            bonds,
            "intact plus broken bonds add up"
        );
        assert!(
            detail(&scattered, "rbd_glue_markers") < bonds,
            "broken bonds lose their markers"
        );
        assert!(
            detail(&scattered, "rbd_impact") > 0.1,
            "the impact impulse is reported: {}",
            detail(&scattered, "rbd_impact")
        );
        assert_eq!(
            scattered.point_count(),
            base_points + detail(&scattered, "rbd_glue_markers") as usize * 6
        );
        // Hiding the glue markers keeps the data attributes but adds no points.
        let mut hidden_values = rbd_values(2.0, 0.0, Vec3::ZERO, 0.0, false);
        hidden_values.0[18] = Value::Bool(false);
        let hidden =
            crate::nodes::evaluate(kind, &[Some(&glued), None, Some(&glued)], &hidden_values);
        assert_eq!(hidden.point_count(), base_points);
        assert_eq!(detail(&hidden, "rbd_glue_markers"), 0.0);
        assert_eq!(detail(&hidden, "rbd_glue_remaining"), bonds);
    }
}
