//! Voronoi fracture SOP and its glue-constraint setup.
//!
//! The **Fracture** SOP splits a closed input mesh into Voronoi cells around
//! scattered seed points. Every cell is cut from the input triangles by
//! half-space clipping against the other seeds and capped into a closed solid,
//! so each piece gets a real volume and centroid. It supports:
//!
//! - cell count, seed, jitter and clustering, plus impact bias and minimum volume,
//! - a cut plane that restricts the fracture to one side of a plane,
//! - an interior surface material (`shop_materialpath` on the cut faces),
//! - repair of open or degenerate cells (slivers removed, boundary loops capped),
//! - two output modes: one merged surface, or packed fragments with one packed
//!   prim per piece carrying `name`, `piece`, `centroid`, `volume` and `pivot`.
//!
//! The **Fracture Configure** SOP reads the pieces of a fractured input and
//! writes glue constraint geometry (the same attributes the Constraint Network
//! SOP writes) with a breaking force, so RBD Solve receives the bonds directly
//! through input 2.

use std::collections::{BTreeMap, HashMap};

use glam::{Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::geometry::{Geometry, Topology, TopologyPrim};
use crate::nodes::Values;

/// Parameter indices of the Fracture SOP, in sheet order.
pub const P_COUNT: usize = 0;
pub const P_SEED: usize = 1;
pub const P_JITTER: usize = 2;
pub const P_CLUSTERING: usize = 3;
pub const P_IMPACT_POINT: usize = 4;
pub const P_IMPACT_RADIUS: usize = 5;
pub const P_IMPACT_BIAS: usize = 6;
pub const P_MIN_VOLUME: usize = 7;
pub const P_COLOR_PIECES: usize = 8;
pub const P_OUTPUT: usize = 9;
pub const P_CUT_PLANE: usize = 10;
pub const P_PLANE_ORIGIN: usize = 11;
pub const P_PLANE_NORMAL: usize = 12;
pub const P_INTERIOR_MATERIAL: usize = 13;
pub const P_REPAIR: usize = 14;

/// Parameter indices of the Fracture Configure SOP.
pub const C_BREAK_FORCE: usize = 0;
pub const C_BOND_RADIUS: usize = 1;
pub const C_STIFFNESS: usize = 2;
pub const C_DAMPING: usize = 3;
pub const C_BREAK_DISTANCE: usize = 4;
pub const C_MAX_DISTANCE: usize = 5;

/// Output mode of the Fracture SOP.
pub const OUTPUT_MERGED: usize = 0;
pub const OUTPUT_PACKED: usize = 1;

/// Fracture settings read from the Fracture node parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct FractureSopConfig {
    pub cells: usize,
    pub seed: u32,
    pub jitter: f32,
    pub clustering: f32,
    pub impact_point: Vec3,
    pub impact_radius: f32,
    pub impact_bias: f32,
    pub min_volume: f32,
    pub color_pieces: bool,
    pub packed: bool,
    pub cut_enabled: bool,
    pub cut_origin: Vec3,
    pub cut_normal: Vec3,
    pub interior_material: String,
    pub repair: bool,
}

impl FractureSopConfig {
    pub fn from_values(p: &Values) -> Self {
        let cut_normal = p.v(P_PLANE_NORMAL);
        let cut_normal = cut_normal.try_normalize().unwrap_or(Vec3::Y);
        let interior = p.string(P_INTERIOR_MATERIAL).trim();
        Self {
            cells: p.iv(P_COUNT).clamp(1, 128) as usize,
            seed: p.iv(P_SEED).max(0) as u32,
            jitter: p.f(P_JITTER).clamp(0.0, 1.0),
            clustering: p.f(P_CLUSTERING).clamp(0.0, 1.0),
            impact_point: p.v(P_IMPACT_POINT),
            impact_radius: p.f(P_IMPACT_RADIUS).clamp(0.0, 100.0),
            impact_bias: p.f(P_IMPACT_BIAS).clamp(0.0, 1.0),
            min_volume: p.f(P_MIN_VOLUME).clamp(0.0, 100.0),
            color_pieces: p.bv(P_COLOR_PIECES),
            packed: p.ev(P_OUTPUT) == OUTPUT_PACKED,
            cut_enabled: p.bv(P_CUT_PLANE),
            cut_origin: p.v(P_PLANE_ORIGIN),
            cut_normal,
            interior_material: if interior.is_empty() {
                "interior".to_string()
            } else {
                interior.to_string()
            },
            repair: p.bv(P_REPAIR),
        }
    }
}

/// One triangle of a finished cell: its corners, whether it lies on an
/// interior cut face, and the material index it carries.
#[derive(Clone, Debug)]
struct CellTri {
    tri: [Vec3; 3],
    interior: bool,
    material: u32,
    /// Source surface colour carried by this triangle. Interior cut faces use
    /// a darker tone of the cell's source colour.
    color: Vec3,
}

const PLANE_EPS: f32 = 1e-6;

/// An indexed triangle mesh used while clipping a cell. Shared edges get one
/// crossing vertex, so cut loops chain by index and every cap is exact.
#[derive(Clone, Debug, Default)]
struct CellMesh {
    verts: Vec<Vec3>,
    tris: Vec<[u32; 3]>,
    interior: Vec<bool>,
    materials: Vec<u32>,
    /// Source colour of every triangle. `INTERIOR_COLOR` marks a cut face
    /// that takes the cell's darker interior tone.
    colors: Vec<Vec3>,
}

/// Sentinel colour for triangles created by cutting or repair: they belong to
/// the cell interior and get the dark tone of its source colour.
const INTERIOR_COLOR: Vec3 = Vec3::new(-1.0, -1.0, -1.0);
/// Neutral warm stone used when the input has neither colours nor a material.
const NEUTRAL_SOURCE_COLOR: Vec3 = Vec3::new(0.80, 0.76, 0.72);

/// A readable material colour from a material name, so a fractured mesh with
/// `shop_materialpath` but no painted colours still keeps a real, distinct
/// colour per material instead of a muted grey.
fn material_color(name: &str) -> Option<Vec3> {
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("surface") {
        return None;
    }
    const PALETTE: [Vec3; 8] = [
        Vec3::new(0.80, 0.36, 0.26),
        Vec3::new(0.84, 0.68, 0.42),
        Vec3::new(0.42, 0.52, 0.64),
        Vec3::new(0.76, 0.50, 0.28),
        Vec3::new(0.32, 0.62, 0.50),
        Vec3::new(0.66, 0.34, 0.56),
        Vec3::new(0.90, 0.80, 0.62),
        Vec3::new(0.50, 0.56, 0.36),
    ];
    let mut hash = 0x811c_9dc5u32;
    for byte in name.bytes() {
        hash ^= byte as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    Some(PALETTE[(hash as usize) % PALETTE.len()])
}

/// Counters from one fracture cook, written as detail attributes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct FractureStats {
    dropped: usize,
    repaired_cells: usize,
    degenerate: usize,
    holes_filled: usize,
    open_edges: usize,
}

struct RawCell {
    tris: Vec<CellTri>,
    centroid: Vec3,
    volume: f32,
    radius: f32,
    /// Area-weighted source surface colour of the cell.
    color: Vec3,
}

fn triangle_area(tri: &[Vec3; 3]) -> f32 {
    (tri[1] - tri[0]).cross(tri[2] - tri[0]).length() * 0.5
}

fn weld_key(p: Vec3) -> (i64, i64, i64) {
    (
        (p.x * 100_000.0).round() as i64,
        (p.y * 100_000.0).round() as i64,
        (p.z * 100_000.0).round() as i64,
    )
}

/// Newell normal of a closed point loop.
fn loop_normal(verts: &[Vec3], ids: &[u32]) -> Option<Vec3> {
    let mut normal = Vec3::ZERO;
    for index in 0..ids.len() {
        let a = verts[ids[index] as usize];
        let b = verts[ids[(index + 1) % ids.len()] as usize];
        normal += a.cross(b);
    }
    normal.try_normalize()
}

/// Ear-clip a simple polygon loop in the plane whose normal should be
/// `normal_hint`. Works for convex and concave loops; falls back to a fan if
/// no ear can be found.
fn triangulate_loop(verts: &[Vec3], ids: &[u32], normal_hint: Vec3) -> Vec<[u32; 3]> {
    let mut order: Vec<u32> = Vec::with_capacity(ids.len());
    for &id in ids {
        if order.last() != Some(&id) {
            order.push(id);
        }
    }
    if order.len() > 2 && order.first() == order.last() {
        order.pop();
    }
    if order.len() < 3 {
        return Vec::new();
    }
    let n = normal_hint.try_normalize().unwrap_or(Vec3::Y);
    let u = n
        .cross(if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y })
        .normalize_or(Vec3::X);
    let v = n.cross(u);
    let project = |id: u32| -> Vec2 {
        let p = verts[id as usize];
        Vec2::new(p.dot(u), p.dot(v))
    };
    // Orient the loop so its polygon normal agrees with the hint. A zero-area
    // loop keeps the order it was given: the caller already reversed it from
    // the boundary, so its edges still close the surface.
    if loop_normal(verts, &order).is_some_and(|poly| poly.dot(n) < 0.0) {
        order.reverse();
    }
    let mut area = 0.0f32;
    for index in 0..order.len() {
        let a = project(order[index]);
        let b = project(order[(index + 1) % order.len()]);
        area += a.x * b.y - b.x * a.y;
    }
    if area.abs() < 1e-18 {
        // Zero-area loop: a fan keeps the topology closed.
        let mut out = Vec::new();
        for i in 1..order.len() - 1 {
            out.push([order[0], order[i], order[i + 1]]);
        }
        return out;
    }
    let mut remaining = order;
    let mut out: Vec<[u32; 3]> = Vec::with_capacity(remaining.len());
    let mut guard = 0usize;
    while remaining.len() > 3 && guard < remaining.len() * remaining.len() + 32 {
        guard += 1;
        let count = remaining.len();
        let mut clipped = false;
        for i in 0..count {
            let prev = remaining[(i + count - 1) % count];
            let curr = remaining[i];
            let next = remaining[(i + 1) % count];
            let (pa, pb, pc) = (project(prev), project(curr), project(next));
            if (pb - pa).perp_dot(pc - pa) <= 1e-12 {
                continue;
            }
            let mut contains = false;
            for (j, &other) in remaining.iter().enumerate() {
                if j == i || j == (i + count - 1) % count || j == (i + 1) % count {
                    continue;
                }
                let p = project(other);
                let d1 = (pb - pa).perp_dot(p - pa);
                let d2 = (pc - pb).perp_dot(p - pb);
                let d3 = (pa - pc).perp_dot(p - pa);
                if d1 >= -1e-9 && d2 >= -1e-9 && d3 >= -1e-9 {
                    contains = true;
                    break;
                }
            }
            if contains {
                continue;
            }
            out.push([prev, curr, next]);
            remaining.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if remaining.len() == 3 {
        out.push([remaining[0], remaining[1], remaining[2]]);
    } else if remaining.len() > 3 {
        for i in 1..remaining.len() - 1 {
            out.push([remaining[0], remaining[i], remaining[i + 1]]);
        }
    } else if out.is_empty() && remaining.len() >= 3 {
        // Degenerate (zero-area) loop: a fan still keeps the topology closed.
        for i in 1..remaining.len() - 1 {
            out.push([remaining[0], remaining[i], remaining[i + 1]]);
        }
    }
    out
}

fn edge_crossing(
    mesh: &mut CellMesh,
    dist: &[f32],
    cache: &mut HashMap<(u32, u32), u32>,
    ia: u32,
    ib: u32,
) -> u32 {
    let (a, b) = if ia < ib { (ia, ib) } else { (ib, ia) };
    if let Some(&id) = cache.get(&(a, b)) {
        return id;
    }
    let da = dist[a as usize];
    let db = dist[b as usize];
    let t = if (da - db).abs() < 1e-12 {
        0.5
    } else {
        (da / (da - db)).clamp(0.0, 1.0)
    };
    let point = mesh.verts[a as usize].lerp(mesh.verts[b as usize], t);
    let id = mesh.verts.len() as u32;
    mesh.verts.push(point);
    cache.insert((a, b), id);
    id
}

impl CellMesh {
    /// Build a welded mesh from the input geometry triangles, skipping
    /// degenerate triangles. Material names are interned in `materials`.
    fn from_geometry(geometry: &Geometry, materials: &mut Vec<String>) -> (CellMesh, usize) {
        let mut mesh = CellMesh::default();
        let mut weld: HashMap<(i64, i64, i64), u32> = HashMap::new();
        let mut degenerate = 0usize;
        let input_material = geometry
            .prim_attributes
            .strings
            .get("shop_materialpath")
            .cloned()
            .unwrap_or_default();
        let mut used = vec![u32::MAX; geometry.positions.len()];
        for (tri_index, tri) in geometry.indices.chunks_exact(3).enumerate() {
            let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            let (Some(&pa), Some(&pb), Some(&pc)) = (
                geometry.positions.get(a),
                geometry.positions.get(b),
                geometry.positions.get(c),
            ) else {
                continue;
            };
            if triangle_area(&[pa, pb, pc]) <= 1e-12 {
                degenerate += 1;
                continue;
            }
            let mut ids = [0u32; 3];
            for (slot, (point, geometry_index)) in [pa, pb, pc].iter().zip([a, b, c]).enumerate() {
                let id = if used[geometry_index] != u32::MAX {
                    used[geometry_index]
                } else {
                    let key = weld_key(*point);
                    let id = *weld.entry(key).or_insert_with(|| {
                        let id = mesh.verts.len() as u32;
                        mesh.verts.push(*point);
                        id
                    });
                    used[geometry_index] = id;
                    id
                };
                ids[slot] = id;
            }
            if ids[0] == ids[1] || ids[1] == ids[2] || ids[0] == ids[2] {
                degenerate += 1;
                continue;
            }
            let name = input_material
                .get(tri_index)
                .map(String::as_str)
                .unwrap_or("surface");
            let material = match materials.iter().position(|existing| existing == name) {
                Some(index) => index as u32,
                None => {
                    materials.push(name.to_string());
                    (materials.len() - 1) as u32
                }
            };
            // Keep the source surface colour: painted point colours first, then
            // the material name, then a neutral warm stone.
            let painted = |index: usize| geometry.colors.get(index).copied().unwrap_or(Vec3::ONE);
            let corner = (painted(a) + painted(b) + painted(c)) / 3.0;
            let has_painted = (painted(a) - Vec3::ONE).length_squared() > 1e-6
                || (painted(b) - Vec3::ONE).length_squared() > 1e-6
                || (painted(c) - Vec3::ONE).length_squared() > 1e-6;
            let color = if has_painted {
                corner
            } else {
                material_color(name).unwrap_or(NEUTRAL_SOURCE_COLOR)
            };
            mesh.tris.push(ids);
            mesh.interior.push(false);
            mesh.materials.push(material);
            mesh.colors.push(color);
        }
        (mesh, degenerate)
    }

    fn corner_triangles(&self) -> Vec<[Vec3; 3]> {
        self.tris
            .iter()
            .map(|tri| {
                [
                    self.verts[tri[0] as usize],
                    self.verts[tri[1] as usize],
                    self.verts[tri[2] as usize],
                ]
            })
            .collect()
    }

    fn to_cell_tris(&self) -> Vec<CellTri> {
        // The dark interior tone comes from the area-weighted source colour of
        // the cell's outer surface.
        let mut total = Vec3::ZERO;
        let mut weight = 0.0f32;
        for (index, tri) in self.tris.iter().enumerate() {
            let color = self.colors.get(index).copied().unwrap_or(INTERIOR_COLOR);
            if color.x < 0.0 {
                continue;
            }
            let corners = [
                self.verts[tri[0] as usize],
                self.verts[tri[1] as usize],
                self.verts[tri[2] as usize],
            ];
            let area = triangle_area(&corners).max(1e-9);
            total += color * area;
            weight += area;
        }
        let base = if weight > 0.0 {
            total / weight
        } else {
            NEUTRAL_SOURCE_COLOR
        };
        let interior_color = Vec3::new(base.x * 0.62, base.y * 0.55, base.z * 0.50);
        self.tris
            .iter()
            .enumerate()
            .map(|(index, tri)| {
                let stored = self.colors.get(index).copied().unwrap_or(INTERIOR_COLOR);
                let interior = self.interior[index];
                CellTri {
                    tri: [
                        self.verts[tri[0] as usize],
                        self.verts[tri[1] as usize],
                        self.verts[tri[2] as usize],
                    ],
                    interior,
                    material: self.materials[index],
                    color: if interior || stored.x < 0.0 {
                        interior_color
                    } else {
                        stored
                    },
                }
            })
            .collect()
    }

    fn prune(&mut self) {
        let mut remap = vec![u32::MAX; self.verts.len()];
        let mut verts: Vec<Vec3> = Vec::with_capacity(self.verts.len());
        for tri in &mut self.tris {
            for id in tri.iter_mut() {
                let index = *id as usize;
                if remap[index] == u32::MAX {
                    remap[index] = verts.len() as u32;
                    verts.push(self.verts[index]);
                }
                *id = remap[index];
            }
        }
        self.verts = verts;
    }

    /// Clip the mesh against the half-space `normal . p <= plane_d`. When
    /// `cap_material` is set, the cut cross-section loops are capped with
    /// interior triangles using that material.
    fn clip(&self, normal: Vec3, plane_d: f32, cap_material: Option<u32>) -> CellMesh {
        let mut out = CellMesh {
            verts: self.verts.clone(),
            tris: Vec::new(),
            interior: Vec::new(),
            materials: Vec::new(),
            colors: Vec::new(),
        };
        // Symbolic perturbation: a vertex on (or within eps of) the plane is
        // treated as slightly outside, so no triangle is pinched by the plane
        // and every cut cross-section is a closed loop.
        let dist: Vec<f32> = self
            .verts
            .iter()
            .map(|point| {
                let d = normal.dot(*point) - plane_d;
                if d.abs() <= PLANE_EPS { PLANE_EPS } else { d }
            })
            .collect();
        let mut crossing: HashMap<(u32, u32), u32> = HashMap::new();
        let mut segments: Vec<(u32, u32)> = Vec::new();
        for (index, tri) in self.tris.iter().enumerate() {
            let d = [
                dist[tri[0] as usize],
                dist[tri[1] as usize],
                dist[tri[2] as usize],
            ];
            let inside = [d[0] < 0.0, d[1] < 0.0, d[2] < 0.0];
            if inside[0] && inside[1] && inside[2] {
                out.tris.push(*tri);
                out.interior.push(self.interior[index]);
                out.materials.push(self.materials[index]);
                out.colors.push(self.colors[index]);
                continue;
            }
            if !inside[0] && !inside[1] && !inside[2] {
                continue;
            }
            let mut poly: Vec<u32> = Vec::with_capacity(4);
            let mut crossings: Vec<u32> = Vec::new();
            for k in 0..3 {
                let ia = tri[k];
                let ib = tri[(k + 1) % 3];
                let da = d[k];
                let db = d[(k + 1) % 3];
                if inside[k] {
                    poly.push(ia);
                }
                if (da < 0.0) != (db < 0.0) {
                    let id = edge_crossing(&mut out, &dist, &mut crossing, ia, ib);
                    poly.push(id);
                    crossings.push(id);
                }
            }
            let mut clean: Vec<u32> = Vec::with_capacity(poly.len());
            for id in poly {
                if clean.last() != Some(&id) {
                    clean.push(id);
                }
            }
            if clean.len() > 2 && clean.first() == clean.last() {
                clean.pop();
            }
            if clean.len() >= 3 {
                // Keep every clipped polygon, even a tiny sliver: dropping it
                // would leave the cut cross-section open.
                for corner in 1..clean.len() - 1 {
                    let next = [clean[0], clean[corner], clean[corner + 1]];
                    out.tris.push(next);
                    out.interior.push(self.interior[index]);
                    out.materials.push(self.materials[index]);
                    out.colors.push(self.colors[index]);
                }
            }
            if crossings.len() == 2 && crossings[0] != crossings[1] {
                segments.push((crossings[0], crossings[1]));
            }
        }
        if let Some(material) = cap_material
            && !segments.is_empty()
        {
            let mut adjacency: HashMap<u32, Vec<(usize, u32)>> = HashMap::new();
            for (segment, &(u, v)) in segments.iter().enumerate() {
                adjacency.entry(u).or_default().push((segment, v));
                adjacency.entry(v).or_default().push((segment, u));
            }
            let mut used = vec![false; segments.len()];
            for start in 0..segments.len() {
                if used[start] {
                    continue;
                }
                used[start] = true;
                let (u0, v0) = segments[start];
                let mut loop_ids = vec![u0, v0];
                let mut current = v0;
                let mut guard = 0usize;
                while current != u0 && guard < segments.len() + 4 {
                    guard += 1;
                    let Some(list) = adjacency.get(&current) else {
                        break;
                    };
                    let mut next = None;
                    for &(segment, other) in list {
                        if !used[segment] {
                            used[segment] = true;
                            next = Some(other);
                            break;
                        }
                    }
                    let Some(other) = next else {
                        break;
                    };
                    current = other;
                    if current != u0 {
                        loop_ids.push(current);
                    }
                }
                if current != u0 || loop_ids.len() < 3 {
                    continue;
                }
                for tri in triangulate_loop(&out.verts, &loop_ids, normal) {
                    out.tris.push(tri);
                    out.interior.push(true);
                    out.materials.push(material);
                    out.colors.push(INTERIOR_COLOR);
                }
            }
        }
        out.prune();
        out
    }

    /// Count undirected edges whose two directions are unbalanced, i.e. edges
    /// left open by a missing cap or used twice in the same direction.
    fn open_edges(&self) -> usize {
        let mut counts: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
        for tri in &self.tris {
            for k in 0..3 {
                let a = tri[k];
                let b = tri[(k + 1) % 3];
                if a == b {
                    continue;
                }
                let slot = counts.entry((a.min(b), a.max(b))).or_default();
                if a < b {
                    slot.0 += 1;
                } else {
                    slot.1 += 1;
                }
            }
        }
        counts
            .values()
            .filter(|(forward, reverse)| forward != reverse)
            .count()
    }

    /// Extract closed loops of open boundary edges. The surplus direction of
    /// each unbalanced edge is the direction the cap must close.
    fn boundary_loops(&self) -> Vec<Vec<u32>> {
        let mut counts: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
        for tri in &self.tris {
            for k in 0..3 {
                let a = tri[k];
                let b = tri[(k + 1) % 3];
                if a == b {
                    continue;
                }
                let slot = counts.entry((a.min(b), a.max(b))).or_default();
                if a < b {
                    slot.0 += 1;
                } else {
                    slot.1 += 1;
                }
            }
        }
        let mut outgoing: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (&(lo, hi), &(forward, reverse)) in &counts {
            if forward > reverse {
                for _ in 0..(forward - reverse) {
                    outgoing.entry(lo).or_default().push(hi);
                }
            } else if reverse > forward {
                for _ in 0..(reverse - forward) {
                    outgoing.entry(hi).or_default().push(lo);
                }
            }
        }
        let mut loops = Vec::new();
        let mut starts: Vec<u32> = outgoing.keys().copied().collect();
        starts.sort_unstable();
        for start in starts {
            loop {
                let Some(list) = outgoing.get_mut(&start) else {
                    break;
                };
                if list.is_empty() {
                    break;
                }
                let first = list.remove(0);
                let mut loop_ids = vec![start, first];
                let mut current = first;
                let mut guard = 0usize;
                while current != start && guard < 200_000 {
                    guard += 1;
                    let Some(next_list) = outgoing.get_mut(&current) else {
                        break;
                    };
                    let Some(&next) = next_list.first() else {
                        break;
                    };
                    next_list.remove(0);
                    current = next;
                    if current != start {
                        loop_ids.push(current);
                    }
                }
                if current == start && loop_ids.len() >= 3 {
                    loops.push(loop_ids);
                }
            }
        }
        loops
    }

    /// Remove degenerate triangles, then (when `fill_holes` is set) close every
    /// open boundary loop with an interior cap. Returns the number of removed
    /// slivers and the number of holes closed.
    fn repair(&mut self, fill_holes: bool) -> (usize, usize) {
        let mut degenerate = 0usize;
        let mut tris = Vec::with_capacity(self.tris.len());
        let mut interior = Vec::with_capacity(self.tris.len());
        let mut materials = Vec::with_capacity(self.tris.len());
        let mut colors = Vec::with_capacity(self.tris.len());
        for index in 0..self.tris.len() {
            let tri = self.tris[index];
            let corners = [
                self.verts[tri[0] as usize],
                self.verts[tri[1] as usize],
                self.verts[tri[2] as usize],
            ];
            let edges = [
                (corners[1] - corners[0]).length(),
                (corners[2] - corners[1]).length(),
                (corners[0] - corners[2]).length(),
            ];
            if tri[0] == tri[1]
                || tri[1] == tri[2]
                || tri[0] == tri[2]
                || triangle_area(&corners) <= 1e-12
                || edges.iter().any(|length| *length <= 1e-9)
            {
                degenerate += 1;
                continue;
            }
            tris.push(tri);
            interior.push(self.interior[index]);
            materials.push(self.materials[index]);
            colors.push(self.colors[index]);
        }
        self.tris = tris;
        self.interior = interior;
        self.materials = materials;
        self.colors = colors;
        let mut holes = 0usize;
        if fill_holes && !self.tris.is_empty() {
            // First pass: ear-clip each loop so the cap fills the hole shape.
            for loop_ids in self.boundary_loops() {
                let reversed: Vec<u32> = loop_ids.iter().rev().copied().collect();
                let hint = loop_normal(&self.verts, &loop_ids)
                    .map(|normal| -normal)
                    .unwrap_or(Vec3::Y);
                let caps = triangulate_loop(&self.verts, &reversed, hint);
                if caps.is_empty() {
                    continue;
                }
                for tri in caps {
                    self.tris.push(tri);
                    self.interior.push(true);
                    self.materials.push(0);
                    self.colors.push(INTERIOR_COLOR);
                }
                holes += 1;
            }
            // Fallback: any loop still open (shared pinch vertices, degenerate
            // loops) gets a fan from its centroid, which always pairs its edges.
            for _ in 0..16 {
                let loops = self.boundary_loops();
                if loops.is_empty() {
                    break;
                }
                let mut progress = false;
                for loop_ids in loops {
                    let mut center = Vec3::ZERO;
                    for &id in &loop_ids {
                        center += self.verts[id as usize];
                    }
                    center /= loop_ids.len() as f32;
                    let center_id = self.verts.len() as u32;
                    self.verts.push(center);
                    for index in 0..loop_ids.len() {
                        let a = loop_ids[index];
                        let b = loop_ids[(index + 1) % loop_ids.len()];
                        self.tris.push([center_id, b, a]);
                        self.interior.push(true);
                        self.materials.push(0);
                        self.colors.push(INTERIOR_COLOR);
                    }
                    holes += 1;
                    progress = true;
                }
                if !progress {
                    break;
                }
            }
        }
        self.prune();
        (degenerate, holes)
    }
}

fn cut_plane_triangles(
    bounds: &crate::geometry::Bounds,
    origin: Vec3,
    normal: Vec3,
) -> Vec<[Vec3; 3]> {
    // A large quad on the cut plane, facing the positive side, so the clipped
    // solid is closed for inside tests and seed sampling.
    let u = normal
        .cross(if normal.x.abs() < 0.9 {
            Vec3::X
        } else {
            Vec3::Y
        })
        .normalize_or(Vec3::X);
    let v = normal.cross(u);
    let center = (bounds.min + bounds.max) * 0.5;
    let projected = center - normal * normal.dot(center - origin);
    let extent = (bounds.size().length() + 2.0) * 0.75;
    let corner = |su: f32, sv: f32| projected + u * (su * extent) + v * (sv * extent);
    let (a, b, c, d) = (
        corner(-1.0, -1.0),
        corner(1.0, -1.0),
        corner(1.0, 1.0),
        corner(-1.0, 1.0),
    );
    if (b - a).cross(c - a).dot(normal) < 0.0 {
        vec![[a, d, c], [a, c, b]]
    } else {
        vec![[a, b, c], [a, c, d]]
    }
}

fn solid_bounds(tris: &[[Vec3; 3]]) -> crate::geometry::Bounds {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for tri in tris {
        for point in tri {
            min = min.min(*point);
            max = max.max(*point);
        }
    }
    crate::geometry::Bounds { min, max }
}

fn build_cell(
    input: &CellMesh,
    seeds: &[Vec3],
    index: usize,
    cut: Option<(Vec3, f32)>,
    config: &FractureSopConfig,
) -> (Option<RawCell>, (usize, usize, usize)) {
    let seed = seeds[index];
    let mut cell = input.clone();
    for (other_index, &other) in seeds.iter().enumerate() {
        if other_index == index || cell.tris.is_empty() {
            continue;
        }
        let normal = other - seed;
        if normal.length_squared() < 1e-10 {
            continue;
        }
        let plane_d = (other.length_squared() - seed.length_squared()) * 0.5;
        cell = cell.clip(normal, plane_d, Some(0));
    }
    if let Some((normal, d)) = cut
        && !cell.tris.is_empty()
    {
        // Keep the positive side: clip against the negated half-space.
        cell = cell.clip(-normal, -d, Some(0));
    }
    if cell.tris.len() < 4 {
        return (None, (0, 0, 0));
    }
    let (degenerate, holes) = cell.repair(config.repair);
    let open = cell.open_edges();
    if cell.tris.len() < 4 {
        return (None, (degenerate, holes, open));
    }
    let corners = cell.corner_triangles();
    let (mut signed_volume, mut centroid) = crate::fracture::mesh_properties(&corners);
    if !signed_volume.is_finite() || !centroid.is_finite() {
        return (None, (degenerate, holes, open));
    }
    if signed_volume < 0.0 {
        for tri in &mut cell.tris {
            tri.swap(1, 2);
        }
        let flipped = cell.corner_triangles();
        let (volume, center) = crate::fracture::mesh_properties(&flipped);
        signed_volume = volume;
        centroid = center;
    }
    let volume = signed_volume.abs();
    if volume < 1e-9 || volume < config.min_volume || !centroid.is_finite() {
        return (None, (degenerate, holes, open));
    }
    let mut radius = 0.0f32;
    for vert in &cell.verts {
        radius = radius.max((*vert - centroid).length());
    }
    if !radius.is_finite() || radius < 1e-5 {
        return (None, (degenerate, holes, open));
    }
    let tris = cell.to_cell_tris();
    let mut color_sum = Vec3::ZERO;
    let mut color_weight = 0.0f32;
    for cell_tri in &tris {
        if cell_tri.interior {
            continue;
        }
        let area = triangle_area(&cell_tri.tri).max(1e-9);
        color_sum += cell_tri.color * area;
        color_weight += area;
    }
    let color = if color_weight > 0.0 {
        color_sum / color_weight
    } else {
        NEUTRAL_SOURCE_COLOR
    };
    (
        Some(RawCell {
            tris,
            centroid,
            volume,
            radius,
            color,
        }),
        (degenerate, holes, open),
    )
}

/// Per-piece tone: the source colour stays, with a small deterministic shade
/// shift per piece. `Color pieces` adds a light tint from the piece palette on
/// top; it never replaces the source material colour with grey.
fn piece_tone(config: &FractureSopConfig, id: u32, source: Vec3) -> Vec3 {
    let hash = (id as u32)
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add(config.seed.wrapping_mul(0x85eb_ca6b));
    let hash = (hash ^ (hash >> 15)).wrapping_mul(0x2c1b_3c6d);
    let t = ((hash & 0xffff) as f32) / 65535.0;
    let mut color = source * (0.86 + 0.20 * t);
    if config.color_pieces {
        color = color.lerp(crate::fracture::piece_color(id, config.seed), 0.18);
    }
    color.clamp(Vec3::ZERO, Vec3::ONE)
}

/// Fracture SOP: split the input into Voronoi cells and build the chosen output.
pub fn fracture_geometry(input: Option<&Geometry>, p: &Values) -> Geometry {
    let Some(geometry) = input else {
        return Geometry::new();
    };
    if geometry.tri_count() == 0 || geometry.point_count() < 3 {
        return Geometry::new();
    }
    let config = FractureSopConfig::from_values(p);
    let mut materials = vec![config.interior_material.clone()];
    let (mut input_mesh, input_degenerate) = CellMesh::from_geometry(geometry, &mut materials);
    if input_mesh.tris.is_empty() {
        return Geometry::new();
    }
    let full_bounds = geometry.bounds();
    if !full_bounds.is_valid() {
        return Geometry::new();
    }
    let mut stats = FractureStats {
        degenerate: input_degenerate,
        ..Default::default()
    };
    if config.repair {
        // Close open input holes first so every cell is cut from a closed solid.
        let (degenerate, holes) = input_mesh.repair(true);
        stats.degenerate += degenerate;
        stats.holes_filled += holes;
    }
    let cut = if config.cut_enabled {
        let d = config.cut_normal.dot(config.cut_origin);
        // Cap the cut cross-section of the input so cells clip a closed solid.
        input_mesh = input_mesh.clip(-config.cut_normal, -d, Some(0));
        Some((config.cut_normal, d))
    } else {
        None
    };
    if input_mesh.tris.is_empty() {
        return Geometry::new();
    }
    // The closed solid used for inside tests and bounds: the kept triangles
    // plus the cut plane cap when a cut plane is active.
    let mut solid_tris = input_mesh.corner_triangles();
    if cut.is_some() {
        solid_tris.extend(cut_plane_triangles(
            &full_bounds,
            config.cut_origin,
            config.cut_normal,
        ));
    }
    let bounds = solid_bounds(&solid_tris);
    if !bounds.is_valid() {
        return Geometry::new();
    }
    let seed_config = crate::fracture::FractureConfig {
        pieces: config.cells,
        seed: config.seed,
        jitter: config.jitter,
        clustering: config.clustering,
        impact_point: config.impact_point,
        impact_radius: config.impact_radius,
        impact_bias: config.impact_bias,
        min_volume: config.min_volume,
        color_pieces: config.color_pieces,
    };
    let seeds = crate::fracture::generate_seeds(&seed_config, bounds.min, bounds.max, &solid_tris);
    let mut raw_cells: Vec<RawCell> = Vec::with_capacity(seeds.len());
    for index in 0..seeds.len() {
        let (cell, (degenerate, holes, open)) =
            build_cell(&input_mesh, &seeds, index, cut, &config);
        stats.degenerate += degenerate;
        stats.holes_filled += holes;
        stats.open_edges += open;
        if degenerate + holes > 0 {
            stats.repaired_cells += 1;
        }
        match cell {
            Some(piece) => raw_cells.push(piece),
            None => stats.dropped += 1,
        }
    }
    let material_of = |cell: &RawCell| -> Vec<String> {
        cell.tris
            .iter()
            .map(|tri| {
                if tri.interior {
                    materials
                        .first()
                        .cloned()
                        .unwrap_or_else(|| config.interior_material.clone())
                } else {
                    materials
                        .get(tri.material as usize)
                        .cloned()
                        .unwrap_or_default()
                }
            })
            .collect()
    };
    let interior_faces: usize = raw_cells
        .iter()
        .map(|cell| cell.tris.iter().filter(|tri| tri.interior).count())
        .sum();
    let mut out = if config.packed {
        build_packed(&raw_cells, &config, &material_of)
    } else {
        build_merged(&raw_cells, &config, &material_of)
    };
    let total_volume: f32 = raw_cells.iter().map(|cell| cell.volume).sum();
    let piece_count = raw_cells.len();
    out.detail_attributes
        .floats
        .insert("piece_count".to_string(), vec![piece_count as f32]);
    out.detail_attributes
        .floats
        .insert("pieces_dropped".to_string(), vec![stats.dropped as f32]);
    out.detail_attributes
        .floats
        .insert("fracture_seed".to_string(), vec![config.seed as f32]);
    out.detail_attributes
        .floats
        .insert("fracture_total_volume".to_string(), vec![total_volume]);
    out.detail_attributes.floats.insert(
        "fracture_mode".to_string(),
        vec![if config.packed { 1.0 } else { 0.0 }],
    );
    out.detail_attributes.floats.insert(
        "cut_plane".to_string(),
        vec![if cut.is_some() { 1.0 } else { 0.0 }],
    );
    out.detail_attributes
        .floats
        .insert("interior_faces".to_string(), vec![interior_faces as f32]);
    out.detail_attributes.floats.insert(
        "cells_repaired".to_string(),
        vec![stats.repaired_cells as f32],
    );
    out.detail_attributes.floats.insert(
        "degenerate_removed".to_string(),
        vec![stats.degenerate as f32],
    );
    out.detail_attributes
        .floats
        .insert("holes_filled".to_string(), vec![stats.holes_filled as f32]);
    out.detail_attributes
        .floats
        .insert("open_edges".to_string(), vec![stats.open_edges as f32]);
    out.detail_attributes
        .ints
        .insert("cells".to_string(), vec![piece_count as i32]);
    out
}

fn build_merged(
    cells: &[RawCell],
    config: &FractureSopConfig,
    material_of: &dyn Fn(&RawCell) -> Vec<String>,
) -> Geometry {
    let mut out = Geometry::new();
    let mut infos: Vec<crate::fracture::PieceInfo> = Vec::with_capacity(cells.len());
    let mut piece_ids: Vec<f32> = Vec::new();
    let mut centroids: Vec<Vec3> = Vec::new();
    let mut volumes: Vec<f32> = Vec::new();
    let mut pivots: Vec<Vec3> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut materials: Vec<String> = Vec::new();
    let mut interior_flags: Vec<f32> = Vec::new();
    for (index, cell) in cells.iter().enumerate() {
        let id = index as u32;
        let start = out.positions.len() as u32;
        let tri_start = out.tri_count() as u32;
        for cell_tri in &cell.tris {
            let tri = cell_tri.tri;
            let color = piece_tone(config, id, cell_tri.color);
            let normal = (tri[1] - tri[0])
                .cross(tri[2] - tri[0])
                .normalize_or(Vec3::Y);
            for point in tri {
                out.add_point(point, normal, color, 1.0);
                piece_ids.push(id as f32);
                centroids.push(cell.centroid);
                volumes.push(cell.volume);
                pivots.push(cell.centroid);
                names.push(format!("piece_{id}"));
            }
            let base = out.positions.len() as u32 - 3;
            out.add_tri(base, base + 1, base + 2);
            interior_flags.push(if cell_tri.interior { 1.0 } else { 0.0 });
        }
        materials.extend(material_of(cell));
        let count = out.positions.len() as u32 - start;
        let tri_count = out.tri_count() as u32 - tri_start;
        let members: Vec<u32> = (start..start + count).collect();
        out.groups.points.insert(format!("piece_{id}"), members);
        infos.push(crate::fracture::PieceInfo {
            id,
            start,
            count,
            tri_start,
            tri_count,
            centroid: cell.centroid,
            volume: cell.volume,
            radius: cell.radius,
        });
    }
    // One logical surface primitive holds the whole merged mesh.
    let point_count = out.positions.len() as u32;
    let triangles: Vec<[u32; 3]> = out
        .indices
        .chunks_exact(3)
        .map(|tri| [tri[0], tri[1], tri[2]])
        .collect();
    out.topology = Some(Topology {
        prims: vec![TopologyPrim {
            kind: "polygon".to_string(),
            points: (0..point_count).collect(),
            triangles,
        }],
    });
    out.attributes.floats.insert("piece".to_string(), piece_ids);
    out.attributes
        .vectors
        .insert("centroid".to_string(), centroids);
    out.attributes.floats.insert("volume".to_string(), volumes);
    out.attributes.vectors.insert("pivot".to_string(), pivots);
    out.attributes.strings.insert("name".to_string(), names);
    let rows = out.prim_storage_count();
    interior_flags.resize(rows, 0.0);
    materials.resize(rows, String::new());
    out.prim_attributes
        .strings
        .insert("shop_materialpath".to_string(), materials);
    out.prim_attributes
        .floats
        .insert("interior".to_string(), interior_flags);
    out.fracture = Some(crate::fracture::FractureInfo { pieces: infos });
    out
}

fn build_packed(
    cells: &[RawCell],
    config: &FractureSopConfig,
    material_of: &dyn Fn(&RawCell) -> Vec<String>,
) -> Geometry {
    let mut prims: Vec<crate::geometry_types::PackedPrim> = Vec::with_capacity(cells.len());
    let mut infos: Vec<crate::fracture::PieceInfo> = Vec::with_capacity(cells.len());
    let mut point_start = 0u32;
    let mut tri_start = 0u32;
    for (index, cell) in cells.iter().enumerate() {
        let id = index as u32;
        let mut source = Geometry::new();
        for cell_tri in &cell.tris {
            let tri = cell_tri.tri;
            let color = piece_tone(config, id, cell_tri.color);
            let normal = (tri[1] - tri[0])
                .cross(tri[2] - tri[0])
                .normalize_or(Vec3::Y);
            for point in tri {
                source.add_point(point - cell.centroid, normal, color, 1.0);
            }
            let base = source.positions.len() as u32 - 3;
            source.add_tri(base, base + 1, base + 2);
        }
        let source_points = source.positions.len() as u32;
        let source_tris = source.tri_count() as u32;
        let material_rows = material_of(cell);
        source
            .prim_attributes
            .strings
            .insert("shop_materialpath".to_string(), material_rows);
        source.topology = Some(Topology {
            prims: vec![TopologyPrim {
                kind: "polygon".to_string(),
                points: (0..source_points).collect(),
                triangles: source
                    .indices
                    .chunks_exact(3)
                    .map(|tri| [tri[0], tri[1], tri[2]])
                    .collect(),
            }],
        });
        let name = format!("piece_{id}");
        prims.push(crate::geometry_types::PackedPrim {
            name,
            source: Box::new(source),
            transform: Mat4::from_translation(cell.centroid),
        });
        infos.push(crate::fracture::PieceInfo {
            id,
            start: point_start,
            count: source_points,
            tri_start,
            tri_count: source_tris,
            centroid: cell.centroid,
            volume: cell.volume,
            radius: cell.radius,
        });
        point_start += source_points;
        tri_start += source_tris;
    }
    let mut out = crate::geometry_types::rebuild_packed(prims);
    let total_points = out.positions.len();
    let rows = out.prim_storage_count();
    let mut piece_ids = vec![0.0f32; total_points];
    let mut centroids = vec![Vec3::ZERO; total_points];
    let mut volumes = vec![0.0f32; total_points];
    let mut pivots = vec![Vec3::ZERO; total_points];
    let mut names = vec![String::new(); total_points];
    let mut prim_piece = vec![0.0f32; rows];
    let mut prim_centroid = vec![Vec3::ZERO; rows];
    let mut prim_volume = vec![0.0f32; rows];
    let mut prim_pivot = vec![Vec3::ZERO; rows];
    let mut prim_name = vec![String::new(); rows];
    let mut prim_material = vec![String::new(); rows];
    let mut prim_interior = vec![0.0f32; rows];
    for (index, (cell, info)) in cells.iter().zip(&infos).enumerate() {
        let name = format!("piece_{}", info.id);
        let material_rows = material_of(cell);
        for point in info.start..info.start + info.count {
            let slot = point as usize;
            if slot < total_points {
                piece_ids[slot] = info.id as f32;
                centroids[slot] = info.centroid;
                volumes[slot] = info.volume;
                pivots[slot] = info.centroid;
                names[slot] = name.clone();
            }
        }
        if let Some(storage_rows) = out.prim_storage_rows(index) {
            for (local_tri, row) in storage_rows.into_iter().enumerate() {
                if let Some(slot) = prim_piece.get_mut(row) {
                    *slot = info.id as f32;
                }
                if let Some(slot) = prim_centroid.get_mut(row) {
                    *slot = info.centroid;
                }
                if let Some(slot) = prim_volume.get_mut(row) {
                    *slot = info.volume;
                }
                if let Some(slot) = prim_pivot.get_mut(row) {
                    *slot = info.centroid;
                }
                if let Some(slot) = prim_name.get_mut(row) {
                    *slot = name.clone();
                }
                if let Some(slot) = prim_material.get_mut(row) {
                    *slot = material_rows.get(local_tri).cloned().unwrap_or_default();
                }
                if let Some(slot) = prim_interior.get_mut(row) {
                    *slot = if cell.tris.get(local_tri).is_some_and(|tri| tri.interior) {
                        1.0
                    } else {
                        0.0
                    };
                }
            }
        }
        out.groups.points.insert(
            name,
            (info.start..info.start + info.count).collect::<Vec<u32>>(),
        );
    }
    out.attributes.floats.insert("piece".to_string(), piece_ids);
    out.attributes
        .vectors
        .insert("centroid".to_string(), centroids);
    out.attributes.floats.insert("volume".to_string(), volumes);
    out.attributes.vectors.insert("pivot".to_string(), pivots);
    out.attributes.strings.insert("name".to_string(), names);
    out.prim_attributes
        .floats
        .insert("piece".to_string(), prim_piece);
    out.prim_attributes
        .vectors
        .insert("centroid".to_string(), prim_centroid);
    out.prim_attributes
        .floats
        .insert("volume".to_string(), prim_volume);
    out.prim_attributes
        .vectors
        .insert("pivot".to_string(), prim_pivot);
    out.prim_attributes
        .strings
        .insert("name".to_string(), prim_name);
    out.prim_attributes
        .strings
        .insert("shop_materialpath".to_string(), prim_material);
    out.prim_attributes
        .floats
        .insert("interior".to_string(), prim_interior);
    out.fracture = Some(crate::fracture::FractureInfo { pieces: infos });
    out
}

// ---- Fracture Configure ------------------------------------------------------

/// One glue bond found between two fractured pieces.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConfiguredBond {
    pub a: u32,
    pub b: u32,
    pub contact: Vec3,
    pub rest: f32,
    pub break_force: f32,
    pub break_distance: f32,
}

/// Glue constraint geometry for the pieces of a fractured input. The output is
/// Constraint Network geometry (one point per bond with `constraint_type`,
/// `constraint_a`, `constraint_b`, `constraint_breaking_impulse` and the other
/// constraint columns), so RBD Solve reads it from input 2 directly.
pub fn configure_geometry(input: Option<&Geometry>, p: &Values) -> Geometry {
    let Some(geometry) = input else {
        return Geometry::new();
    };
    let break_force = p.f(C_BREAK_FORCE).max(0.0);
    let bond_radius = p.f(C_BOND_RADIUS).clamp(0.001, 100.0);
    let stiffness = p.f(C_STIFFNESS).clamp(0.0, 10.0);
    let damping = p.f(C_DAMPING).clamp(0.0, 10.0);
    let break_distance = p.f(C_BREAK_DISTANCE).max(0.0);
    let max_distance = p.f(C_MAX_DISTANCE).max(0.0);
    let ranges = crate::fracture::piece_ranges(geometry);
    let mut bonds: Vec<ConfiguredBond> = Vec::new();
    if ranges.len() > 1 {
        let payload = geometry.fracture.as_ref();
        let centroid_of = |id: u32, indices: &[u32]| -> Vec3 {
            if let Some(piece) = payload.and_then(|info| info.pieces.iter().find(|p| p.id == id)) {
                return piece.centroid;
            }
            let sum: Vec3 = indices
                .iter()
                .filter_map(|index| geometry.positions.get(*index as usize).copied())
                .sum();
            if indices.is_empty() {
                Vec3::ZERO
            } else {
                sum / indices.len() as f32
            }
        };
        // Spatial hash of every piece vertex so only nearby points are tested.
        let cell_size = bond_radius.max(1e-4);
        let key_of = |point: Vec3| -> (i32, i32, i32) {
            (
                (point.x / cell_size).floor() as i32,
                (point.y / cell_size).floor() as i32,
                (point.z / cell_size).floor() as i32,
            )
        };
        let mut grid: HashMap<(i32, i32, i32), Vec<(u32, Vec3)>> = HashMap::new();
        for (piece, indices) in &ranges {
            for &index in indices {
                if let Some(&position) = geometry.positions.get(index as usize) {
                    grid.entry(key_of(position))
                        .or_default()
                        .push((*piece, position));
                }
            }
        }
        let limit = bond_radius * bond_radius;
        let mut closest: BTreeMap<(u32, u32), (f32, Vec3)> = BTreeMap::new();
        for (piece, indices) in &ranges {
            for &index in indices {
                let Some(&pa) = geometry.positions.get(index as usize) else {
                    continue;
                };
                let (kx, ky, kz) = key_of(pa);
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            let Some(list) = grid.get(&(kx + dx, ky + dy, kz + dz)) else {
                                continue;
                            };
                            for &(other_piece, pb) in list {
                                if other_piece == *piece {
                                    continue;
                                }
                                let distance_sq = pa.distance_squared(pb);
                                if distance_sq > limit {
                                    continue;
                                }
                                let pair = if *piece < other_piece {
                                    (*piece, other_piece)
                                } else {
                                    (other_piece, *piece)
                                };
                                let contact = (pa + pb) * 0.5;
                                match closest.get(&pair) {
                                    Some((best, _)) if *best <= distance_sq => {}
                                    _ => {
                                        closest.insert(pair, (distance_sq, contact));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let centroids: BTreeMap<u32, Vec3> = ranges
            .iter()
            .map(|(id, indices)| (*id, centroid_of(*id, indices)))
            .collect();
        for ((a, b), (_, contact)) in closest {
            if let (Some(&ca), Some(&cb)) = (centroids.get(&a), centroids.get(&b)) {
                let rest = ca.distance(cb);
                if max_distance > 0.0 && rest > max_distance {
                    continue;
                }
                bonds.push(ConfiguredBond {
                    a,
                    b,
                    contact,
                    rest,
                    break_force,
                    break_distance,
                });
            }
        }
    }

    let count = bonds.len();
    let mut out = Geometry::with_capacity(count, 0);
    let mut types = Vec::with_capacity(count);
    let mut a_values = Vec::with_capacity(count);
    let mut b_values = Vec::with_capacity(count);
    let mut goals = Vec::with_capacity(count);
    let mut axes = Vec::with_capacity(count);
    let mut rest_lengths = Vec::with_capacity(count);
    let mut stiffnesses = Vec::with_capacity(count);
    let mut dampings = Vec::with_capacity(count);
    let mut break_impulses = Vec::with_capacity(count);
    let mut break_distances = Vec::with_capacity(count);
    let mut angle_mins = Vec::with_capacity(count);
    let mut angle_maxs = Vec::with_capacity(count);
    let mut falloffs = Vec::with_capacity(count);
    let mut broken = Vec::with_capacity(count);
    let glue_color = Vec3::new(0.94, 0.44, 0.86);
    for bond in &bonds {
        out.add_point(bond.contact, Vec3::Y, glue_color, 0.09);
        types.push(crate::constraints::GLUE as f32);
        a_values.push(bond.a as f32);
        b_values.push(bond.b as f32);
        goals.push(bond.contact);
        axes.push(Vec3::Y);
        rest_lengths.push(bond.rest);
        stiffnesses.push(stiffness);
        dampings.push(damping);
        break_impulses.push(bond.break_force);
        break_distances.push(bond.break_distance);
        angle_mins.push(0.0);
        angle_maxs.push(0.0);
        falloffs.push(0.0);
        broken.push(0.0);
    }
    out.attributes
        .floats
        .insert("constraint_type".into(), types);
    out.attributes
        .floats
        .insert("constraint_a".into(), a_values);
    out.attributes
        .floats
        .insert("constraint_b".into(), b_values);
    out.attributes
        .floats
        .insert("constraint_rest_length".into(), rest_lengths);
    out.attributes
        .floats
        .insert("constraint_stiffness".into(), stiffnesses);
    out.attributes
        .floats
        .insert("constraint_damping".into(), dampings);
    out.attributes
        .floats
        .insert("constraint_breaking_impulse".into(), break_impulses);
    out.attributes
        .floats
        .insert("constraint_breaking_distance".into(), break_distances);
    out.attributes
        .floats
        .insert("constraint_angle_min".into(), angle_mins);
    out.attributes
        .floats
        .insert("constraint_angle_max".into(), angle_maxs);
    out.attributes
        .floats
        .insert("constraint_falloff".into(), falloffs);
    out.attributes.floats.insert("broken".into(), broken);
    out.attributes
        .vectors
        .insert("constraint_target".into(), goals);
    out.attributes
        .vectors
        .insert("constraint_axis".into(), axes);
    out.detail_attributes
        .floats
        .insert("constraint_count".into(), vec![count as f32]);
    out.detail_attributes
        .floats
        .insert("constraint_glue".into(), vec![count as f32]);
    out.detail_attributes
        .floats
        .insert("constraint_pin".into(), vec![0.0]);
    out.detail_attributes
        .floats
        .insert("constraint_hinge".into(), vec![0.0]);
    out.detail_attributes
        .floats
        .insert("constraint_spring".into(), vec![0.0]);
    out.detail_attributes
        .floats
        .insert("constraint_soft".into(), vec![0.0]);
    out.detail_attributes
        .floats
        .insert("glue_bonds".into(), vec![count as f32]);
    out.detail_attributes
        .floats
        .insert("glue_break_impulse".into(), vec![break_force]);
    out.detail_attributes
        .floats
        .insert("glue_bond_radius".into(), vec![bond_radius]);
    out.glue = Some(crate::rigid::GlueInfo {
        break_impulse: break_force,
        bond_radius,
        bonds: bonds
            .iter()
            .map(|bond| crate::rigid::GlueBond {
                a: bond.a,
                b: bond.b,
                threshold: bond.break_force,
                contact: bond.contact,
                rest_distance: bond.rest,
                break_distance: bond.break_distance,
            })
            .collect(),
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::{self, NodeKind, Value};

    fn box_scene(size: Vec3) -> Geometry {
        let kind = NodeKind::Box;
        let mut values = nodes::defaults(kind);
        values.0[0] = Value::Vec3(size);
        values.0[1] = Value::Int(1);
        nodes::evaluate(kind, &[], &values)
    }

    fn open_box(size: Vec3) -> Geometry {
        // A box with its bottom face removed and one degenerate sliver.
        let full = box_scene(size);
        let mut out = Geometry::new();
        let min_y = full.bounds().min.y;
        for tri in full.indices.chunks_exact(3) {
            let points: Vec<Vec3> = tri
                .iter()
                .map(|index| full.positions[*index as usize])
                .collect();
            if points.iter().all(|point| (point.y - min_y).abs() < 1e-4) {
                continue;
            }
            let base = out.positions.len() as u32;
            for point in &points {
                out.add_point(*point, Vec3::Y, Vec3::ONE, 1.0);
            }
            out.add_tri(base, base + 1, base + 2);
        }
        let base = out.positions.len() as u32;
        out.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        out.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        out.add_point(Vec3::new(0.1, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        out.add_tri(base, base + 1, base + 2);
        out
    }

    fn fracture_values(cells: i32, packed: bool) -> Values {
        let kind = NodeKind::Fracture;
        let mut values = nodes::defaults(kind);
        values.0[P_COUNT] = Value::Int(cells);
        values.0[P_SEED] = Value::Int(5);
        values.0[P_JITTER] = Value::Float(0.25);
        values.0[P_CLUSTERING] = Value::Float(0.2);
        values.0[P_OUTPUT] = Value::Enum(if packed { OUTPUT_PACKED } else { OUTPUT_MERGED });
        values.0[P_INTERIOR_MATERIAL] = Value::Text("interior".to_string());
        values.0[P_REPAIR] = Value::Bool(true);
        values
    }

    fn fracture(source: &Geometry, values: &Values) -> Geometry {
        crate::nodes::evaluate(NodeKind::Fracture, &[Some(source)], values)
    }

    #[test]
    fn fractured_box_gives_n_cells_and_pieces_fill_the_volume_within_one_percent() {
        let source = box_scene(Vec3::new(2.0, 2.0, 2.0));
        let cells = 10;
        let merged = fracture(&source, &fracture_values(cells, false));
        let info = merged.fracture.as_ref().expect("fracture payload");
        assert_eq!(info.pieces.len(), cells as usize, "one cell per seed");
        assert_eq!(
            info.pieces.len() as f32,
            merged.detail_attributes.floats["piece_count"][0]
        );
        let box_volume = 8.0f32;
        let total: f32 = info.pieces.iter().map(|piece| piece.volume).sum();
        assert!(
            (total - box_volume).abs() <= box_volume * 0.01,
            "pieces must fill the box within 1%: {total} vs {box_volume}"
        );
        assert_eq!(
            merged.detail_attributes.floats["fracture_total_volume"][0],
            total
        );
        assert_eq!(merged.detail_attributes.floats["fracture_mode"][0], 0.0);
        assert_eq!(merged.detail_attributes.floats["pieces_dropped"][0], 0.0);
        // Merged mode is one surface primitive holding every cell's triangles.
        assert!(merged.packed.is_empty());
        assert_eq!(merged.logical_prim_count(), 1);
        let prims = &merged.topology.as_ref().expect("topology").prims;
        assert_eq!(prims[0].kind, "polygon");
        assert_eq!(prims[0].triangles.len(), merged.tri_count());
        assert_eq!(prims[0].points.len(), merged.point_count());
        // Every piece is a closed solid and carries interior faces with the
        // interior material.
        let material = &merged.prim_attributes.strings["shop_materialpath"];
        let interior = &merged.prim_attributes.floats["interior"];
        assert_eq!(material.len(), merged.prim_storage_count());
        let interior_rows = interior.iter().filter(|flag| **flag >= 0.5).count();
        assert!(interior_rows > 0);
        assert!(interior_rows < merged.tri_count());
        for (row, name) in material.iter().enumerate() {
            if interior[row] >= 0.5 {
                assert_eq!(name, "interior");
            } else {
                assert_ne!(name, "interior");
            }
        }
        assert_eq!(
            merged.detail_attributes.floats["interior_faces"][0] as usize,
            interior_rows
        );
        // Point attributes and piece groups describe each piece.
        assert_eq!(
            merged.attributes.floats["piece"].len(),
            merged.point_count()
        );
        assert_eq!(
            merged.attributes.vectors["centroid"].len(),
            merged.point_count()
        );
        assert_eq!(merged.groups.points.len(), cells as usize);
        for piece in &info.pieces {
            assert!(piece.volume > 0.0);
            assert_eq!(piece.count, piece.tri_count * 3);
            let members = &merged.groups.points[&format!("piece_{}", piece.id)];
            assert_eq!(members.len(), piece.count as usize);
            for &index in members {
                assert!(
                    merged.positions[index as usize].distance(piece.centroid)
                        <= piece.radius + 1e-3,
                    "piece point sits inside its radius"
                );
            }
        }
        // Every piece is closed: no open edges remain after repair.
        assert_eq!(merged.detail_attributes.floats["open_edges"][0], 0.0);
        assert!(merged.detail_attributes.floats["holes_filled"][0] >= 0.0);
        // Deterministic and seed dependent.
        let repeat = fracture(&source, &fracture_values(cells, false));
        assert_eq!(merged.positions, repeat.positions);
        let mut other = fracture_values(cells, false);
        other.0[P_SEED] = Value::Int(19);
        assert_ne!(merged.positions, fracture(&source, &other).positions);
    }

    #[test]
    fn packed_fragments_carry_name_piece_centroid_volume_and_pivot() {
        let source = box_scene(Vec3::new(2.0, 2.0, 2.0));
        let cells = 8;
        let packed = fracture(&source, &fracture_values(cells, true));
        assert_eq!(packed.packed.len(), cells as usize);
        assert_eq!(packed.detail_attributes.floats["fracture_mode"][0], 1.0);
        let info = packed.fracture.as_ref().expect("fracture payload");
        assert_eq!(info.pieces.len(), cells as usize);
        let total: f32 = info.pieces.iter().map(|piece| piece.volume).sum();
        assert!(
            (total - 8.0).abs() <= 8.0 * 0.01,
            "packed pieces fill the box within 1%: {total}"
        );
        let prims = &packed.topology.as_ref().expect("topology").prims;
        assert_eq!(prims.len(), cells as usize);
        assert!(prims.iter().all(|prim| prim.kind == "packed"));
        // Packed prim attributes.
        let names = &packed.prim_attributes.strings["name"];
        let pieces = &packed.prim_attributes.floats["piece"];
        let centroids = &packed.prim_attributes.vectors["centroid"];
        let volumes = &packed.prim_attributes.floats["volume"];
        let pivots = &packed.prim_attributes.vectors["pivot"];
        assert_eq!(names.len(), packed.prim_storage_count());
        for (index, piece) in info.pieces.iter().enumerate() {
            let rows = packed.prim_storage_rows(index).expect("packed rows");
            assert!(!rows.is_empty());
            for row in rows {
                assert_eq!(names[row], format!("piece_{}", piece.id));
                assert_eq!(pieces[row] as u32, piece.id);
                assert_eq!(centroids[row], piece.centroid);
                assert!((volumes[row] - piece.volume).abs() < 1e-5);
                assert_eq!(pivots[row], piece.centroid);
            }
            let name = format!("piece_{}", piece.id);
            let prim = packed
                .packed
                .iter()
                .find(|prim| prim.name == name)
                .expect("packed prim by name");
            // Each packed prim is stored at its own pivot: the source is local
            // and the transform is the piece centroid.
            assert_eq!(prim.transform.w_axis.truncate(), piece.centroid);
            let bounds = prim.source.bounds();
            let reach = bounds.max.max(-bounds.min).max_element();
            assert!(
                reach <= piece.radius + 1e-3 && reach > piece.radius * 0.5,
                "packed source is local to its pivot: reach {reach} vs radius {}",
                piece.radius
            );
            // Interior material survives packing.
            let material = &prim.source.prim_attributes.strings["shop_materialpath"];
            assert!(material.iter().any(|name| name == "interior"));
            // The piece group matches the payload range.
            assert_eq!(packed.groups.points[&name].len(), piece.count as usize);
            // Cooked world positions land back on the piece.
            for point in piece.start..piece.start + piece.count {
                let world = packed.positions[point as usize];
                assert!(
                    world.distance(piece.centroid) <= piece.radius + 1e-3,
                    "packed point {point} stays in its cell"
                );
            }
        }
        // Packed fragments are still one geometry for Fracture Points and RBD.
        let centroids_node = nodes::evaluate(
            NodeKind::FracturePoints,
            &[Some(&packed)],
            &nodes::defaults(NodeKind::FracturePoints),
        );
        assert_eq!(centroids_node.point_count(), cells as usize);
        assert_eq!(crate::fracture::piece_ranges(&packed).len(), cells as usize);
    }

    #[test]
    fn cut_plane_restricts_the_fracture_to_one_side() {
        let source = box_scene(Vec3::new(2.0, 2.0, 2.0));
        let mut values = fracture_values(7, true);
        values.0[P_CUT_PLANE] = Value::Bool(true);
        values.0[P_PLANE_ORIGIN] = Value::Vec3(Vec3::new(0.0, -0.1, 0.0));
        values.0[P_PLANE_NORMAL] = Value::Vec3(Vec3::Y);
        let cut = fracture(&source, &values);
        let info = cut.fracture.as_ref().expect("cut pieces");
        assert_eq!(info.pieces.len(), 7, "no cell is lost to the cut plane");
        assert_eq!(cut.detail_attributes.floats["cut_plane"][0], 1.0);
        // The kept side is y >= -0.1: half the box plus a 0.1 slab.
        let expected = 2.0 * 2.0 * 1.1;
        let total: f32 = info.pieces.iter().map(|piece| piece.volume).sum();
        assert!(
            (total - expected).abs() <= expected * 0.01,
            "cut plane keeps only one side: {total} vs {expected}"
        );
        for point in &cut.positions {
            assert!(
                point.y >= -0.1 - 1e-3,
                "cut plane removes geometry behind the plane: {point:?}"
            );
        }
        for point in &cut.attributes.vectors["centroid"] {
            assert!(point.y >= -0.1 - 1e-3);
        }
        // Without the cut plane the same box fills twice the volume.
        let whole = fracture(&source, &fracture_values(7, true));
        let whole_volume: f32 = whole
            .fracture
            .as_ref()
            .unwrap()
            .pieces
            .iter()
            .map(|piece| piece.volume)
            .sum();
        assert!(whole_volume > total + 2.0);
    }

    #[test]
    fn repair_closes_open_cells_and_removes_degenerate_triangles() {
        let open = open_box(Vec3::new(2.0, 2.0, 2.0));
        let mut values = fracture_values(6, false);
        values.0[P_REPAIR] = Value::Bool(true);
        let repaired = fracture(&open, &values);
        let info = repaired.fracture.as_ref().expect("repaired pieces");
        assert_eq!(info.pieces.len(), 6);
        assert!(
            repaired.detail_attributes.floats["holes_filled"][0] > 0.0,
            "the open bottom is capped"
        );
        assert!(
            repaired.detail_attributes.floats["degenerate_removed"][0] > 0.0,
            "the input sliver and cell slivers are removed"
        );
        assert_eq!(
            repaired.detail_attributes.floats["open_edges"][0], 0.0,
            "repaired cells are closed"
        );
        let total: f32 = info.pieces.iter().map(|piece| piece.volume).sum();
        assert!(
            (total - 8.0).abs() <= 8.0 * 0.01,
            "repaired open box fills its volume within 1%: {total}"
        );
        // Every triangle in the result has real area.
        for tri in repaired.indices.chunks_exact(3) {
            let corners = [
                repaired.positions[tri[0] as usize],
                repaired.positions[tri[1] as usize],
                repaired.positions[tri[2] as usize],
            ];
            assert!(triangle_area(&corners) > 0.0);
        }
        // With repair off the open cells stay open.
        values.0[P_REPAIR] = Value::Bool(false);
        let raw = fracture(&open, &values);
        assert!(
            raw.detail_attributes.floats["open_edges"][0] > 0.0
                || raw.detail_attributes.floats["pieces_dropped"][0] > 0.0,
            "without repair the open cells report open edges or drop"
        );
        assert_eq!(raw.detail_attributes.floats["holes_filled"][0], 0.0);
        // A fully degenerate input gives an empty output instead of bad cells.
        let mut empty = Geometry::new();
        empty.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        empty.add_point(Vec3::X, Vec3::Y, Vec3::ONE, 1.0);
        empty.add_point(Vec3::X * 2.0, Vec3::Y, Vec3::ONE, 1.0);
        empty.add_tri(0, 1, 2);
        let none = fracture(&empty, &fracture_values(4, true));
        assert_eq!(none.point_count(), 0);
    }

    fn configure_values(force: f32) -> Values {
        let mut values = nodes::defaults(NodeKind::FractureConfigure);
        values.0[C_BREAK_FORCE] = Value::Float(force);
        values.0[C_BOND_RADIUS] = Value::Float(0.16);
        values.0[C_STIFFNESS] = Value::Float(0.9);
        values.0[C_DAMPING] = Value::Float(0.15);
        values.0[C_BREAK_DISTANCE] = Value::Float(0.0);
        values.0[C_MAX_DISTANCE] = Value::Float(0.0);
        values
    }

    fn rbd_values(frame: f32) -> Values {
        let kind = NodeKind::RbdSolve;
        let mut values = nodes::defaults(kind);
        values.0[0] = Value::Float(frame);
        values.0[1] = Value::Float(-9.8);
        values.0[2] = Value::Float(0.0);
        values.0[3] = Value::Vec3(Vec3::new(0.0, 0.0, 0.0));
        values.0[4] = Value::Float(0.0);
        values.0[5] = Value::Float(0.05);
        values.0[6] = Value::Float(0.45);
        values.0[7] = Value::Bool(false);
        values.0[8] = Value::Float(0.02);
        values.0[9] = Value::Int(3);
        values.0[10] = Value::Float(24.0);
        values.0[11] = Value::Int(1);
        values.0[12] = Value::Int(60);
        values.0[13] = Value::Int(5);
        values.0[14] = Value::Text(String::new());
        values.0[15] = Value::Bool(false);
        values.0[16] = Value::Bool(false);
        values
    }

    fn wall_fracture() -> (Geometry, Geometry) {
        // A thin wall lifted above the ground, fractured into 8 packed pieces.
        let wall = box_scene(Vec3::new(2.0, 1.6, 0.35))
            .transformed(Mat4::from_translation(Vec3::new(0.0, 0.9, 0.0)), Vec3::ONE);
        let fractured = fracture(&wall, &fracture_values(8, true));
        let configured = nodes::evaluate(
            NodeKind::FractureConfigure,
            &[Some(&fractured)],
            &configure_values(0.0),
        );
        (fractured, configured)
    }

    fn spread(geo: &Geometry) -> f32 {
        let info = geo.fracture.as_ref().expect("pieces");
        let mut total = 0.0f32;
        let mut pairs = 0usize;
        for i in 0..info.pieces.len() {
            for j in i + 1..info.pieces.len() {
                if i == j {
                    continue;
                }
                total +=
                    position_of(geo, &info.pieces[i]).distance(position_of(geo, &info.pieces[j]));
                pairs += 1;
            }
        }
        if pairs == 0 {
            0.0
        } else {
            total / pairs as f32
        }
    }

    fn position_of(geo: &Geometry, piece: &crate::fracture::PieceInfo) -> Vec3 {
        // Recover the current piece position from its point group's mean.
        let members = (piece.start..piece.start + piece.count)
            .filter_map(|index| geo.positions.get(index as usize).copied());
        let mut sum = Vec3::ZERO;
        let mut count = 0usize;
        for point in members {
            sum += point;
            count += 1;
        }
        if count == 0 {
            piece.centroid
        } else {
            sum / count as f32
        }
    }

    #[test]
    fn fracture_configure_writes_glue_constraints_with_breaking_force() {
        let (fractured, _) = wall_fracture();
        let pieces = fractured.packed.len();
        let mut values = configure_values(7.5);
        values.0[C_BREAK_DISTANCE] = Value::Float(0.6);
        let configured = nodes::evaluate(NodeKind::FractureConfigure, &[Some(&fractured)], &values);
        let parsed = crate::constraints::parse(&configured);
        assert!(!parsed.is_empty(), "neighbouring pieces get glue bonds");
        assert_eq!(
            parsed.len() as f32,
            configured.detail_attributes.floats["glue_bonds"][0]
        );
        assert_eq!(
            configured.detail_attributes.floats["constraint_glue"][0] as usize,
            parsed.len()
        );
        for constraint in &parsed {
            assert_eq!(constraint.kind, crate::constraints::GLUE);
            assert_ne!(constraint.a, constraint.b as u32);
            assert!((constraint.a as usize) < pieces && (constraint.b as usize) < pieces);
            assert!((constraint.break_impulse - 7.5).abs() < 1e-5);
            assert!((constraint.break_distance - 0.6).abs() < 1e-5);
            assert!((constraint.stiffness - 0.9).abs() < 1e-5);
            assert!(constraint.rest_length > 0.0);
        }
        // Every piece has at least one bond: the wall is one connected cluster.
        let mut seen = vec![false; pieces];
        for constraint in &parsed {
            seen[constraint.a as usize] = true;
            seen[constraint.b as usize] = true;
        }
        assert!(seen.iter().all(|flag| *flag));
        // The glue payload mirrors the constraints so the Constraint Network
        // and the Glue SOP see the same bonds.
        let glue = configured.glue.as_ref().expect("glue payload");
        assert_eq!(glue.bonds.len(), parsed.len());
        assert!((glue.break_impulse - 7.5).abs() < 1e-5);
        assert_eq!(configured.attributes.floats["broken"].len(), parsed.len());
        // No pieces: no bonds.
        let empty = nodes::evaluate(
            NodeKind::FractureConfigure,
            &[Some(&box_scene(Vec3::splat(1.0)))],
            &values,
        );
        assert_eq!(empty.point_count(), 0);
    }

    #[test]
    fn fractured_wall_dropped_on_the_ground_holds_until_the_glue_breaks() {
        let (fractured, _) = wall_fracture();
        let info = fractured.fracture.as_ref().expect("pieces").clone();
        let rest_spread = spread(&fractured);
        // Low breaking force: the wall holds in the air, then breaks on impact.
        let soft_glue = nodes::evaluate(
            NodeKind::FractureConfigure,
            &[Some(&fractured)],
            &configure_values(0.6),
        );
        let bonds = soft_glue.point_count();
        assert!(bonds >= 7, "the wall has enough glue bonds: {bonds}");
        let air = nodes::evaluate(
            NodeKind::RbdSolve,
            &[Some(&fractured), None, Some(&soft_glue)],
            &rbd_values(3.0),
        );
        assert_eq!(
            air.detail_attributes.floats["constraint_broken"][0], 0.0,
            "glue holds while the wall falls"
        );
        let air_mean_y: f32 = info
            .pieces
            .iter()
            .map(|piece| position_of(&air, piece).y)
            .sum::<f32>()
            / info.pieces.len() as f32;
        let rest_mean_y: f32 = info
            .pieces
            .iter()
            .map(|piece| piece.centroid.y)
            .sum::<f32>()
            / info.pieces.len() as f32;
        assert!(air_mean_y < rest_mean_y - 0.01, "the wall is falling");
        assert!(
            (spread(&air) - rest_spread).abs() < 0.05,
            "the wall stays one shape while falling"
        );
        let after = nodes::evaluate(
            NodeKind::RbdSolve,
            &[Some(&fractured), None, Some(&soft_glue)],
            &rbd_values(40.0),
        );
        let broken = after.detail_attributes.floats["constraint_broken"][0];
        assert!(broken > 0.0, "the glue breaks on impact: {broken}");
        assert_eq!(
            after.detail_attributes.floats["rbd_bonds"][0] as usize,
            bonds
        );
        assert!(
            spread(&after) > rest_spread + 0.05,
            "pieces separate after the break: {} vs {rest_spread}",
            spread(&after)
        );
        // High breaking force: the same drop keeps the wall glued together.
        let hard_glue = nodes::evaluate(
            NodeKind::FractureConfigure,
            &[Some(&fractured)],
            &configure_values(1.0e6),
        );
        let held = nodes::evaluate(
            NodeKind::RbdSolve,
            &[Some(&fractured), None, Some(&hard_glue)],
            &rbd_values(40.0),
        );
        assert_eq!(
            held.detail_attributes.floats["constraint_broken"][0], 0.0,
            "strong glue never breaks"
        );
        assert!(
            (spread(&held) - rest_spread).abs() < 0.08,
            "strong glue keeps the wall together: {} vs {rest_spread}",
            spread(&held)
        );
        let held_lowest = held
            .positions
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        assert!(
            held_lowest >= -0.05,
            "the wall rests on the ground: {held_lowest}"
        );
    }

    #[test]
    fn configure_node_defaults_and_scene_round_trip() {
        let scene = crate::graph::Graph::from_scene_json(
            r#"{
            "app": "stream", "version": 2,
            "nodes": [
                {"title": "box", "kind": "Box", "params": [{"Vec3": [1.0, 1.0, 1.0]}, {"Int": 1}], "pos": [0.0, 0.0]},
                {"title": "fracture", "kind": "Fracture", "params": [{"Int": 6}], "pos": [200.0, 0.0]},
                {"title": "glue", "kind": "FractureConfigure", "params": [{"Float": 4.0}, {"Float": 0.2}], "pos": [400.0, 0.0]}
            ],
            "edges": [{"from": 0, "to": 1, "slot": 0}, {"from": 1, "to": 2, "slot": 0}],
            "display": 2
        }"#,
        );
        let (graph, _) = scene.expect("scene parses");
        let fracture_node = graph
            .nodes()
            .into_iter()
            .find(|id| {
                graph
                    .node(*id)
                    .is_some_and(|n| n.kind == NodeKind::Fracture)
            })
            .expect("fracture node");
        let node = graph.node(fracture_node).unwrap();
        assert_eq!(
            node.params.0.len(),
            nodes::def(NodeKind::Fracture).params.len()
        );
        assert_eq!(node.params.ev(P_OUTPUT), OUTPUT_MERGED);
        assert_eq!(node.params.string(P_INTERIOR_MATERIAL), "interior");
        assert!(node.params.bv(P_REPAIR));
        let glue_node = graph
            .nodes()
            .into_iter()
            .find(|id| {
                graph
                    .node(*id)
                    .is_some_and(|n| n.kind == NodeKind::FractureConfigure)
            })
            .expect("configure node");
        let glue_node = graph.node(glue_node).unwrap();
        assert_eq!(glue_node.params.f(C_BREAK_FORCE), 4.0);
        assert_eq!(
            nodes::def(NodeKind::FractureConfigure).label,
            "Fracture Configure"
        );
    }

    #[test]
    fn fracture_keeps_the_source_colour_and_material_on_every_piece() {
        let teal = Vec3::new(0.16, 0.62, 0.58);
        let mut source = box_scene(Vec3::new(1.6, 1.6, 0.8));
        source.colors.iter_mut().for_each(|color| *color = teal);
        source.prim_attributes.strings.insert(
            "shop_materialpath".to_string(),
            vec!["stone".to_string(); source.tri_count()],
        );
        // Color pieces off: every surface triangle keeps the painted teal
        // (with only a small per-piece shade), never the old muted grey.
        let mut values = fracture_values(8, false);
        values.0[P_COLOR_PIECES] = Value::Bool(false);
        let merged = fracture(&source, &values);
        let mut surface = 0usize;
        let mut interior = 0usize;
        for (index, color) in merged.colors.chunks_exact(3).enumerate() {
            let _ = index;
            let color = color[0];
            let distance = color.distance(teal);
            assert!(
                color.y > color.x * 1.8 && color.y > color.z * 0.8,
                "the source teal stays teal: {color:?}"
            );
            if color.y < teal.y * 0.72 {
                // Interior cut face: the dark tone of the same source colour.
                interior += 1;
                assert!(
                    color.x < teal.x * 0.8,
                    "interior faces are darker than the source: {color:?}"
                );
            } else {
                surface += 1;
                assert!(
                    distance < 0.16,
                    "a fractured surface face drifted from the source colour: {color:?} (distance {distance})"
                );
            }
        }
        assert!(surface > 0, "surface faces keep the source colour");
        assert!(
            interior > 0,
            "interior cut faces are a darker tone of the source"
        );
        let material = &merged.prim_attributes.strings["shop_materialpath"];
        assert_eq!(material.len(), merged.tri_count());
        assert!(
            material.iter().any(|name| name == "stone"),
            "the source material survives on the outer faces"
        );
        assert!(
            material.iter().any(|name| name == "interior"),
            "cut faces keep the interior material"
        );
        // Packed output keeps the same source colour in every piece.
        let mut packed_values = fracture_values(8, true);
        packed_values.0[P_COLOR_PIECES] = Value::Bool(false);
        let packed = fracture(&source, &packed_values);
        let info = packed.fracture.as_ref().expect("packed pieces");
        let mut far = 0.0f32;
        let mut packed_surface = 0usize;
        for piece in &info.pieces {
            for index in piece.start..piece.start + piece.count {
                let color = packed.colors[index as usize];
                if color.y > teal.y * 0.72 {
                    packed_surface += 1;
                    far = far.max(color.distance(teal));
                }
            }
        }
        assert!(packed_surface > 0, "packed pieces keep surface colours");
        assert!(
            far < 0.16,
            "packed piece colours stay near the source: {far}"
        );
        // With Color pieces on, the palette tint is light: every face is still
        // much closer to the source teal than to the old muted grey.
        let tinted = fracture(&source, &fracture_values(8, false));
        let old_grey = Vec3::new(0.62, 0.58, 0.52);
        for color in tinted.colors.chunks_exact(3) {
            assert!(
                color[0].distance(teal) < color[0].distance(old_grey),
                "Color pieces tints the source instead of replacing it: {:?}",
                color[0]
            );
        }
        // A source with a material name but no painted colour takes a readable
        // material colour instead of grey.
        let mut named = box_scene(Vec3::new(1.2, 1.2, 1.2));
        named.prim_attributes.strings.insert(
            "shop_materialpath".to_string(),
            vec!["terracotta".to_string(); named.tri_count()],
        );
        let out = fracture(&named, &fracture_values(4, false));
        let base = material_color("terracotta").expect("a material colour from the name");
        let grey = Vec3::new(0.62, 0.58, 0.52);
        let mut matched = 0usize;
        for color in out.colors.chunks_exact(3) {
            let color = color[0];
            // Surface faces are the material colour with only the per-piece
            // shade (and maybe the light palette tint); interior faces are a
            // darker tone of it.
            let surface = (0..3).all(|k| {
                let ratio = color[k] / base[k];
                (0.78..=1.25).contains(&ratio)
            });
            if surface {
                matched += 1;
                assert!(color.distance(grey) > 0.04 || base.distance(grey) > 0.04);
            }
        }
        assert!(
            matched > 0,
            "surface faces take the material colour: {base:?}"
        );
        assert!(
            base.distance(grey) > 0.08,
            "material_color picks a readable colour, not the muted grey: {base:?}"
        );
    }
}
