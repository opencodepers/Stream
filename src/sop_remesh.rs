//! Remesh SOP: voxel (uniform and curvature-adaptive), quadric edge collapse
//! decimation and isotropic remeshing.
//!
//! Voxel mode rebuilds the surface from a rectilinear occupancy grid and emits
//! a closed shell of logical quads. Adaptive mode halves the grid spacing along
//! each axis near vertices whose angle defect (curvature) is above the
//! curvature threshold. Decimate mode runs quadric error metric (Garland and
//! Heckbert) edge collapse to a target primitive count with boundary and
//! feature-edge constraints. Isotropic mode splits, collapses, flips and
//! tangentially smooths edges toward a target edge length while projecting
//! vertices back to the input surface.
//!
//! Point attributes (float, int, vector, string, dictionary and array columns),
//! point colours and scale, UV point attributes and point/primitive groups are
//! transferred from the nearest point on the input surface. Vertex attributes,
//! vertex groups and edge groups are dropped by all three modes because the
//! remesh changes the vertex and edge topology.

use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet};

use glam::Vec3;

use crate::geometry::{Geometry, MAX_POINTS};
use crate::nodes::Values;

/// Parameter indices in the Remesh node definition.
pub const P_MODE: usize = 0;
pub const P_VOXEL: usize = 1;
pub const P_ADAPTIVE: usize = 2;
pub const P_CURVATURE: usize = 3;
pub const P_TARGET: usize = 4;
pub const P_EDGE: usize = 5;
pub const P_ITERATIONS: usize = 6;
pub const P_FEATURE: usize = 7;

pub const MODES: &[&str] = &["Voxel", "Decimate", "Isotropic"];

const MAX_VOXELS: usize = 4_000_000;
const MAX_OUTPUT_POINTS: usize = MAX_POINTS;
const MAX_REMESH_TRIS: usize = 400_000;
const BOUNDARY_WEIGHT: f64 = 80.0;

/// Options for one remesh cook.
#[derive(Clone, Copy, Debug)]
pub struct RemeshOptions {
    pub mode: usize,
    pub voxel: f32,
    pub adaptive: bool,
    pub curvature: f32,
    pub target_count: usize,
    pub edge_length: f32,
    pub iterations: usize,
    pub feature_angle: f32,
}

impl Default for RemeshOptions {
    fn default() -> Self {
        Self {
            mode: 0,
            voxel: 0.12,
            adaptive: false,
            curvature: 0.35,
            target_count: 200,
            edge_length: 0.12,
            iterations: 3,
            feature_angle: 35.0,
        }
    }
}

impl RemeshOptions {
    pub fn from_values(p: &Values) -> Self {
        Self {
            mode: p.ev(P_MODE).clamp(0, 2),
            voxel: p.f(P_VOXEL),
            adaptive: p.bv(P_ADAPTIVE),
            curvature: p.f(P_CURVATURE),
            target_count: p.iv(P_TARGET).max(0) as usize,
            edge_length: p.f(P_EDGE),
            iterations: p.iv(P_ITERATIONS).clamp(1, 8) as usize,
            feature_angle: p.f(P_FEATURE),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self.mode {
            0 => {
                if !self.voxel.is_finite() || self.voxel <= 0.0 {
                    return Err("Remesh: Voxel Size must be greater than zero.".to_string());
                }
                if !self.curvature.is_finite() || self.curvature <= 0.0 {
                    return Err(
                        "Remesh: Curvature Threshold must be greater than zero.".to_string()
                    );
                }
            }
            1 => {
                if self.target_count < 4 {
                    return Err("Remesh: Target Count must be at least 4.".to_string());
                }
                if self.target_count > 2_000_000 {
                    return Err("Remesh: Target Count must be at most 2,000,000.".to_string());
                }
            }
            2 => {
                if !self.edge_length.is_finite() || self.edge_length <= 0.0 {
                    return Err("Remesh: Target Edge Length must be greater than zero.".to_string());
                }
            }
            _ => return Err("Remesh: Mode must be Voxel, Decimate or Isotropic.".to_string()),
        }
        if !self.feature_angle.is_finite() || !(0.0..=180.0).contains(&self.feature_angle) {
            return Err("Remesh: Feature Angle must be between 0 and 180 degrees.".to_string());
        }
        Ok(())
    }
}

/// Evaluate the Remesh SOP: report a readable cook error when the input or a
/// parameter is invalid.
pub fn remesh(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(source) = inputs.first().copied().flatten() else {
        crate::cook::report_current("Remesh: input is not connected.");
        return Geometry::new();
    };
    let options = RemeshOptions::from_values(p);
    match remesh_geometry(source, &options) {
        Ok(geometry) => geometry,
        Err(message) => {
            crate::cook::report_current(message);
            Geometry::new()
        }
    }
}

/// Remesh one geometry. Returns a readable error for invalid parameters or
/// geometry without polygons.
pub fn remesh_geometry(source: &Geometry, opts: &RemeshOptions) -> Result<Geometry, String> {
    opts.validate()?;
    if source.tri_count() == 0 {
        return Err("Remesh: input has no polygon geometry to remesh.".to_string());
    }
    let raw = match opts.mode {
        0 => voxel_remesh(source, opts)?,
        1 => decimate_remesh(source, opts)?,
        2 => isotropic_remesh(source, opts)?,
        _ => return Err("Remesh: Mode must be Voxel, Decimate or Isotropic.".to_string()),
    };
    if raw.tris.is_empty() && raw.quads.is_empty() {
        return Err(
            "Remesh: the result has no polygons; relax the target or check the input.".to_string(),
        );
    }
    if raw.positions.len() > MAX_OUTPUT_POINTS {
        return Err(format!(
            "Remesh: the result would have more than {MAX_OUTPUT_POINTS} points."
        ));
    }
    let mode_name = MODES[opts.mode.min(MODES.len() - 1)];
    let split_sharp = opts.mode != 0;
    let mut out = finish_geometry(source, &raw, split_sharp, opts.feature_angle);
    out.detail_attributes.ints.insert(
        "remesh_before_points".to_string(),
        vec![source.point_count() as i32],
    );
    out.detail_attributes.ints.insert(
        "remesh_before_prims".to_string(),
        vec![source.prim_count() as i32],
    );
    out.detail_attributes.ints.insert(
        "remesh_after_points".to_string(),
        vec![out.point_count() as i32],
    );
    out.detail_attributes.ints.insert(
        "remesh_after_prims".to_string(),
        vec![out.prim_count() as i32],
    );
    let info = format!(
        "{mode_name} · Points {} → {} · Prims {} → {}",
        source.point_count(),
        out.point_count(),
        source.prim_count(),
        out.prim_count()
    );
    out.detail_attributes
        .strings
        .insert("remesh_mode".to_string(), vec![mode_name.to_string()]);
    out.detail_attributes
        .strings
        .insert("remesh_info".to_string(), vec![info]);
    out.detail_attributes.strings.insert(
        "remesh_dropped".to_string(),
        vec!["vertex attributes, vertex groups, edge groups".to_string()],
    );
    Ok(out)
}

// ---------------------------------------------------------------------------
// Raw mesh and output assembly
// ---------------------------------------------------------------------------

/// A polygon result before attributes are transferred and normals are set.
struct RawMesh {
    positions: Vec<Vec3>,
    tris: Vec<[u32; 3]>,
    quads: Vec<[u32; 4]>,
}

/// The triangulated logical polygons of the input, with source point indices.
fn triangle_list(source: &Geometry) -> Result<(Vec<Vec3>, Vec<[u32; 3]>), String> {
    let polygons = source.logical_polygons();
    let mut tris = Vec::new();
    for polygon in polygons {
        if polygon.len() < 3 {
            continue;
        }
        let mut valid = true;
        for &index in &polygon {
            if index as usize >= source.positions.len() {
                valid = false;
                break;
            }
        }
        if !valid {
            continue;
        }
        for corner in 1..polygon.len() - 1 {
            let tri = [polygon[0], polygon[corner], polygon[corner + 1]];
            if tri[0] == tri[1] || tri[1] == tri[2] || tri[0] == tri[2] {
                continue;
            }
            let a = source.positions[tri[0] as usize];
            let b = source.positions[tri[1] as usize];
            let c = source.positions[tri[2] as usize];
            if (b - a).cross(c - a).length_squared() <= 1e-16 {
                continue;
            }
            tris.push(tri);
        }
    }
    if tris.is_empty() {
        return Err("Remesh: input has no polygon geometry to remesh.".to_string());
    }
    Ok((source.positions.clone(), tris))
}

/// Weld identical positions and keep only vertices used by triangles, so
/// imported triangle soup becomes one connected manifold mesh.
fn welded_mesh(source: &Geometry) -> Result<(Vec<Vec3>, Vec<[u32; 3]>), String> {
    let (positions, tris) = triangle_list(source)?;
    let mut map: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut remap = vec![u32::MAX; positions.len()];
    let mut welded_positions = Vec::new();
    // Quantise to 1e-5 so duplicated seam and pole points that differ only by
    // float rounding (sin(2 pi) against sin(0)) weld into one vertex.
    let key = |p: Vec3| -> (i64, i64, i64) {
        (
            (p.x * 1e5).round() as i64,
            (p.y * 1e5).round() as i64,
            (p.z * 1e5).round() as i64,
        )
    };
    for &tri in &tris {
        for &corner in &tri {
            if remap[corner as usize] != u32::MAX {
                continue;
            }
            let p = positions[corner as usize];
            let id = *map.entry(key(p)).or_insert_with(|| {
                let id = welded_positions.len() as u32;
                welded_positions.push(p);
                id
            });
            remap[corner as usize] = id;
        }
    }
    let mut seen = HashSet::new();
    let mut welded_tris = Vec::with_capacity(tris.len());
    for tri in &tris {
        let a = remap[tri[0] as usize];
        let b = remap[tri[1] as usize];
        let c = remap[tri[2] as usize];
        if a == b || b == c || a == c {
            continue;
        }
        let mut sorted = [a, b, c];
        sorted.sort_unstable();
        if !seen.insert(sorted) {
            continue;
        }
        let pa = welded_positions[a as usize];
        let pb = welded_positions[b as usize];
        let pc = welded_positions[c as usize];
        if (pb - pa).cross(pc - pa).length_squared() <= 1e-16 {
            continue;
        }
        welded_tris.push([a, b, c]);
    }
    if welded_tris.is_empty() {
        return Err("Remesh: input has no polygon geometry to remesh.".to_string());
    }
    Ok((welded_positions, welded_tris))
}

/// Turn the raw result into a `Geometry` with logical polygons and normals,
/// then transfer attributes from the input.
fn finish_geometry(
    source: &Geometry,
    raw: &RawMesh,
    split_sharp: bool,
    feature_angle: f32,
) -> Geometry {
    let (mut out, raw_positions) = if !raw.quads.is_empty() {
        emit_quads(raw)
    } else {
        emit_triangles(raw, split_sharp, feature_angle)
    };
    transfer_attributes(source, &mut out, &raw_positions);
    out
}

fn emit_quads(raw: &RawMesh) -> (Geometry, Vec<Vec3>) {
    let mut out = Geometry::new();
    for p in &raw.positions {
        out.add_point(*p, Vec3::Y, Vec3::ONE, 1.0);
    }
    for quad in &raw.quads {
        let ring = [quad[0], quad[1], quad[2], quad[3]];
        out.add_polygon(&ring);
    }
    out.compute_normals();
    (out, raw.positions.clone())
}

/// Emit one logical triangle per raw triangle. With `split_sharp`, vertices on
/// hard edges are duplicated per smoothing group so the normals are flat across
/// creases and smooth across faces; each smoothing group keeps area-weighted
/// normals from the faces that share it.
fn emit_triangles(raw: &RawMesh, split_sharp: bool, feature_angle: f32) -> (Geometry, Vec<Vec3>) {
    let mut out = Geometry::new();
    if !split_sharp {
        for p in &raw.positions {
            out.add_point(*p, Vec3::Y, Vec3::ONE, 1.0);
        }
        for tri in &raw.tris {
            out.add_polygon(tri);
        }
        out.compute_normals();
        return (out, raw.positions.clone());
    }

    let n = raw.positions.len();
    let face_normals: Vec<Vec3> = raw
        .tris
        .iter()
        .map(|tri| face_normal(&raw.positions, *tri))
        .collect();
    // Edge to incident triangles.
    let mut edge_tris: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (t, tri) in raw.tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            let key = if a < b { (a, b) } else { (b, a) };
            edge_tris.entry(key).or_default().push(t);
        }
    }
    let cos_f = feature_angle.to_radians().cos();
    let mut sharp_edges: HashSet<(u32, u32)> = HashSet::new();
    for (&edge, shared) in &edge_tris {
        let sharp = if shared.len() == 2 {
            let n0 = face_normals[shared[0]];
            let n1 = face_normals[shared[1]];
            let lengths = n0.length() * n1.length();
            lengths <= 1e-12 || n0.dot(n1) / lengths < cos_f
        } else {
            shared.len() > 2
        };
        if sharp {
            sharp_edges.insert(edge);
        }
    }
    let mut vert_tris: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (t, tri) in raw.tris.iter().enumerate() {
        for &v in tri {
            vert_tris[v as usize].push(t);
        }
    }
    let mut corner_point = vec![u32::MAX; raw.tris.len() * 3];
    let mut out_positions: Vec<Vec3> = Vec::new();
    let mut out_normals: Vec<Vec3> = Vec::new();
    for v in 0..n {
        let incident = &vert_tris[v];
        if incident.is_empty() {
            continue;
        }
        let mut parent: Vec<usize> = (0..incident.len()).collect();
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        for i in 0..incident.len() {
            let ti = incident[i];
            let tri_i = raw.tris[ti];
            for j in (i + 1)..incident.len() {
                let tj = incident[j];
                let tri_j = raw.tris[tj];
                // Do the two triangles share an edge incident to v?
                let mut shared_other = None;
                for &w in &tri_i {
                    if w as usize != v && tri_j.contains(&w) {
                        shared_other = Some(w);
                        break;
                    }
                }
                if let Some(w) = shared_other {
                    let key = if (v as u32) < w {
                        (v as u32, w)
                    } else {
                        (w, v as u32)
                    };
                    if !sharp_edges.contains(&key) {
                        let ri = find(&mut parent, i);
                        let rj = find(&mut parent, j);
                        if ri != rj {
                            parent[rj] = ri;
                        }
                    }
                }
            }
        }
        let mut clusters: HashMap<usize, u32> = HashMap::new();
        for (i, &t) in incident.iter().enumerate() {
            let root = find(&mut parent, i);
            let point = *clusters.entry(root).or_insert_with(|| {
                let id = out_positions.len() as u32;
                out_positions.push(raw.positions[v]);
                out_normals.push(Vec3::ZERO);
                id
            });
            // Normal sum for this smoothing group.
            out_normals[point as usize] += face_normals[t];
            let tri = raw.tris[t];
            for corner in 0..3 {
                if tri[corner] as usize == v {
                    corner_point[t * 3 + corner] = point;
                }
            }
        }
    }
    for i in 0..out_positions.len() {
        let normal = out_normals[i].normalize_or(Vec3::Y);
        out.add_point(out_positions[i], normal, Vec3::ONE, 1.0);
    }
    for t in 0..raw.tris.len() {
        let tri = [
            corner_point[t * 3],
            corner_point[t * 3 + 1],
            corner_point[t * 3 + 2],
        ];
        if tri[0] != u32::MAX && tri[1] != u32::MAX && tri[2] != u32::MAX {
            out.add_polygon(&tri);
        }
    }
    (out, out_positions)
}

fn face_normal(positions: &[Vec3], tri: [u32; 3]) -> Vec3 {
    let a = positions[tri[0] as usize];
    let b = positions[tri[1] as usize];
    let c = positions[tri[2] as usize];
    (b - a).cross(c - a)
}

// ---------------------------------------------------------------------------
// Voxel mode
// ---------------------------------------------------------------------------

const FACES: [([i32; 3], [[i32; 3]; 4]); 6] = [
    ([1, 0, 0], [[1, 0, 0], [1, 1, 0], [1, 1, 1], [1, 0, 1]]),
    ([-1, 0, 0], [[0, 0, 0], [0, 0, 1], [0, 1, 1], [0, 1, 0]]),
    ([0, 1, 0], [[0, 1, 0], [0, 1, 1], [1, 1, 1], [1, 1, 0]]),
    ([0, -1, 0], [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]]),
    ([0, 0, 1], [[0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]]),
    ([0, 0, -1], [[0, 0, 0], [0, 1, 0], [1, 1, 0], [1, 0, 0]]),
];

fn voxel_remesh(source: &Geometry, opts: &RemeshOptions) -> Result<RawMesh, String> {
    let (positions, tris) = triangle_list(source)?;
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for tri in &tris {
        for &corner in tri {
            let p = positions[corner as usize];
            min = min.min(p);
            max = max.max(p);
        }
    }
    if !min.is_finite() || !max.is_finite() {
        return Err("Remesh: the input has no valid bounds.".to_string());
    }
    let size = (max - min).max(Vec3::splat(1e-6));
    let voxel = opts.voxel.max(1e-4);
    let dims_for = |voxel: f32| -> [usize; 3] {
        [
            (size.x / voxel).ceil().max(1.0) as usize,
            (size.y / voxel).ceil().max(1.0) as usize,
            (size.z / voxel).ceil().max(1.0) as usize,
        ]
    };
    let dims = dims_for(voxel);
    if dims[0].saturating_mul(dims[1]).saturating_mul(dims[2]) > MAX_VOXELS {
        return Err(format!(
            "Remesh: Voxel Size {:.4} makes a {} x {} x {} grid, more than {MAX_VOXELS} voxels; use a larger value.",
            opts.voxel, dims[0], dims[1], dims[2]
        ));
    }
    // Curvature marks: split the grid lines along each axis near vertices
    // whose angle defect is above the curvature threshold.
    let mut sub_x = vec![false; dims[0]];
    let mut sub_y = vec![false; dims[1]];
    let mut sub_z = vec![false; dims[2]];
    if opts.adaptive && opts.curvature.is_finite() && opts.curvature > 0.0 {
        let mut angle_sum = vec![0.0f32; positions.len()];
        for tri in &tris {
            for k in 0..3 {
                let v = tri[k];
                let a = positions[v as usize];
                let b = positions[tri[(k + 1) % 3] as usize];
                let c = positions[tri[(k + 2) % 3] as usize];
                let e1 = (b - a).normalize_or_zero();
                let e2 = (c - a).normalize_or_zero();
                let angle = e1.dot(e2).clamp(-1.0, 1.0).acos();
                angle_sum[v as usize] += angle;
            }
        }
        let mut used = vec![false; positions.len()];
        for tri in &tris {
            for &v in tri {
                used[v as usize] = true;
            }
        }
        for v in 0..positions.len() {
            if !used[v] {
                continue;
            }
            let defect = (std::f32::consts::TAU - angle_sum[v]).abs();
            if defect < opts.curvature {
                continue;
            }
            let p = positions[v];
            let local = (p - min) / voxel;
            let ix = (local.x.floor().max(0.0) as usize).min(dims[0] - 1);
            let iy = (local.y.floor().max(0.0) as usize).min(dims[1] - 1);
            let iz = (local.z.floor().max(0.0) as usize).min(dims[2] - 1);
            sub_x[ix] = true;
            sub_y[iy] = true;
            sub_z[iz] = true;
        }
        let refined_cells =
            |marks: &[bool], base: usize| -> usize { marks.iter().filter(|m| **m).count() + base };
        let cells = refined_cells(&sub_x, dims[0])
            .saturating_mul(refined_cells(&sub_y, dims[1]))
            .saturating_mul(refined_cells(&sub_z, dims[2]));
        if cells > MAX_VOXELS {
            // Too many refined cells: fall back to the uniform grid.
            sub_x.fill(false);
            sub_y.fill(false);
            sub_z.fill(false);
        }
    }
    let xs = grid_coords(min.x, dims[0], voxel, &sub_x);
    let ys = grid_coords(min.y, dims[1], voxel, &sub_y);
    let zs = grid_coords(min.z, dims[2], voxel, &sub_z);
    let (gx, gy, gz) = (xs.len() - 1, ys.len() - 1, zs.len() - 1);
    let cell = |i: usize, j: usize, k: usize| (k * gy + j) * gx + i;
    let mut occupied = vec![false; gx * gy * gz];
    for tri in &tris {
        let a = positions[tri[0] as usize];
        let b = positions[tri[1] as usize];
        let c = positions[tri[2] as usize];
        let tmin = a.min(b).min(c);
        let tmax = a.max(b).max(c);
        let (Some((x0, x1)), Some((y0, y1)), Some((z0, z1))) = (
            cell_span(&xs, tmin.x, tmax.x),
            cell_span(&ys, tmin.y, tmax.y),
            cell_span(&zs, tmin.z, tmax.z),
        ) else {
            continue;
        };
        for k in z0..=z1 {
            for j in y0..=y1 {
                for i in x0..=x1 {
                    let index = cell(i, j, k);
                    if occupied[index] {
                        continue;
                    }
                    let bmin = Vec3::new(xs[i], ys[j], zs[k]);
                    let bmax = Vec3::new(xs[i + 1], ys[j + 1], zs[k + 1]);
                    if tri_box_overlap(a, b, c, bmin, bmax) {
                        occupied[index] = true;
                    }
                }
            }
        }
    }
    let mut raw = RawMesh {
        positions: Vec::new(),
        tris: Vec::new(),
        quads: Vec::new(),
    };
    let mut corners: HashMap<[usize; 3], u32> = HashMap::new();
    let mut corner_point = |raw: &mut RawMesh, corner: [usize; 3]| -> u32 {
        *corners.entry(corner).or_insert_with(|| {
            let index = raw.positions.len() as u32;
            raw.positions
                .push(Vec3::new(xs[corner[0]], ys[corner[1]], zs[corner[2]]));
            index
        })
    };
    for k in 0..gz {
        for j in 0..gy {
            for i in 0..gx {
                if !occupied[cell(i, j, k)] {
                    continue;
                }
                for (direction, offsets) in &FACES {
                    let ni = i as i32 + direction[0];
                    let nj = j as i32 + direction[1];
                    let nk = k as i32 + direction[2];
                    let filled = ni >= 0
                        && nj >= 0
                        && nk >= 0
                        && (ni as usize) < gx
                        && (nj as usize) < gy
                        && (nk as usize) < gz
                        && occupied[cell(ni as usize, nj as usize, nk as usize)];
                    if filled {
                        continue;
                    }
                    let mut quad = [0u32; 4];
                    for (slot, offset) in offsets.iter().enumerate() {
                        quad[slot] = corner_point(
                            &mut raw,
                            [
                                (i as i32 + offset[0]) as usize,
                                (j as i32 + offset[1]) as usize,
                                (k as i32 + offset[2]) as usize,
                            ],
                        );
                    }
                    let p0 = raw.positions[quad[0] as usize];
                    let p1 = raw.positions[quad[1] as usize];
                    let p2 = raw.positions[quad[2] as usize];
                    let normal = (p1 - p0).cross(p2 - p0);
                    let facing = Vec3::new(
                        direction[0] as f32,
                        direction[1] as f32,
                        direction[2] as f32,
                    );
                    if normal.dot(facing) < 0.0 {
                        quad.reverse();
                    }
                    raw.quads.push(quad);
                }
            }
        }
    }
    Ok(raw)
}

fn grid_coords(min: f32, cells: usize, voxel: f32, subdivide: &[bool]) -> Vec<f32> {
    let mut out = Vec::with_capacity(cells * 2 + 1);
    for i in 0..cells {
        let x = min + i as f32 * voxel;
        out.push(x);
        if subdivide.get(i).copied().unwrap_or(false) {
            out.push(x + voxel * 0.5);
        }
    }
    out.push(min + cells as f32 * voxel);
    out
}

/// Cell index range overlapped by the coordinate interval `lo..=hi`.
fn cell_span(coords: &[f32], lo: f32, hi: f32) -> Option<(usize, usize)> {
    let cells = coords.len().checked_sub(1)?;
    if cells == 0 || hi < coords[0] || lo > coords[cells] {
        return None;
    }
    let lo = lo.clamp(coords[0], coords[cells]);
    let hi = hi.clamp(coords[0], coords[cells]);
    let start = coords
        .partition_point(|&v| v <= lo)
        .saturating_sub(1)
        .min(cells - 1);
    let mut end = coords.partition_point(|&v| v < hi).saturating_sub(1);
    if end >= cells {
        end = cells - 1;
    }
    if start > end {
        end = start;
    }
    Some((start, end))
}

fn component(value: Vec3, axis: usize) -> f32 {
    match axis {
        0 => value.x,
        1 => value.y,
        _ => value.z,
    }
}

/// Separating axis test between a triangle and an axis aligned box.
fn tri_box_overlap(a: Vec3, b: Vec3, c: Vec3, bmin: Vec3, bmax: Vec3) -> bool {
    let center = (bmin + bmax) * 0.5;
    let h = (bmax - bmin) * 0.5;
    let v = [a - center, b - center, c - center];
    for axis in 0..3 {
        let p0 = component(v[0], axis);
        let p1 = component(v[1], axis);
        let p2 = component(v[2], axis);
        let half = component(h, axis);
        if p0.min(p1).min(p2) > half || p0.max(p1).max(p2) < -half {
            return false;
        }
    }
    let e0 = v[1] - v[0];
    let e1 = v[2] - v[1];
    let e2 = v[0] - v[2];
    let normal = e0.cross(e1);
    let radius = h.x * normal.x.abs() + h.y * normal.y.abs() + h.z * normal.z.abs();
    if normal.dot(v[0]).abs() > radius {
        return false;
    }
    let box_axes = [Vec3::X, Vec3::Y, Vec3::Z];
    let edges = [e0, e1, e2];
    for box_axis in box_axes {
        for edge in edges {
            let sep = box_axis.cross(edge);
            if sep.length_squared() <= 1e-16 {
                continue;
            }
            let p0 = v[0].dot(sep);
            let p1 = v[1].dot(sep);
            let p2 = v[2].dot(sep);
            let radius = h.x * sep.x.abs() + h.y * sep.y.abs() + h.z * sep.z.abs();
            if p0.min(p1).min(p2) > radius || p0.max(p1).max(p2) < -radius {
                return false;
            }
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Closest surface lookup and attribute transfer
// ---------------------------------------------------------------------------

/// Closest point hit on the input surface: the render triangle, barycentric
/// weights for its three source points and the nearest source point.
struct SurfaceHit {
    tri: usize,
    weights: [f32; 3],
    point: Vec3,
    nearest: u32,
}

struct ClosestSurface<'a> {
    source: &'a Geometry,
    min: Vec3,
    cell: f32,
    dims: [i32; 3],
    cells: HashMap<(i32, i32, i32), Vec<u32>>,
}

impl<'a> ClosestSurface<'a> {
    fn new(source: &'a Geometry) -> Self {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        let mut edge_total = 0.0f32;
        let mut edge_count = 0usize;
        for tri in source.indices.chunks_exact(3) {
            if tri.iter().any(|&i| i as usize >= source.positions.len()) {
                continue;
            }
            let a = source.positions[tri[0] as usize];
            let b = source.positions[tri[1] as usize];
            let c = source.positions[tri[2] as usize];
            let tmin = a.min(b).min(c);
            let tmax = a.max(b).max(c);
            min = min.min(tmin);
            max = max.max(tmax);
            edge_total += (a - b).length() + (b - c).length() + (c - a).length();
            edge_count += 3;
        }
        let size = if min.is_finite() && max.is_finite() {
            (max - min).max(Vec3::splat(1e-4))
        } else {
            Vec3::ONE
        };
        let mut cell = if edge_count > 0 {
            (edge_total / edge_count as f32) * 1.25
        } else {
            0.1
        };
        cell = cell.max(1e-4);
        let longest = size.max_element();
        while longest / cell > 48.0 {
            cell *= 1.25;
        }
        let dims = [
            ((size.x / cell).ceil() as i32).max(1),
            ((size.y / cell).ceil() as i32).max(1),
            ((size.z / cell).ceil() as i32).max(1),
        ];
        let mut cells: HashMap<(i32, i32, i32), Vec<u32>> = HashMap::new();
        for (index, tri) in source.indices.chunks_exact(3).enumerate() {
            if tri.iter().any(|&i| i as usize >= source.positions.len()) {
                continue;
            }
            let a = source.positions[tri[0] as usize];
            let b = source.positions[tri[1] as usize];
            let c = source.positions[tri[2] as usize];
            let tmin = a.min(b).min(c);
            let tmax = a.max(b).max(c);
            let lo = [tmin.x, tmin.y, tmin.z];
            let hi = [tmax.x, tmax.y, tmax.z];
            let mut range = [(0i32, 0i32); 3];
            for axis in 0..3 {
                let start = ((lo[axis] - component(min, axis)) / cell).floor() as i32;
                let end = ((hi[axis] - component(min, axis)) / cell).floor() as i32;
                range[axis] = (start.clamp(0, dims[axis] - 1), end.clamp(0, dims[axis] - 1));
            }
            for z in range[2].0..=range[2].1 {
                for y in range[1].0..=range[1].1 {
                    for x in range[0].0..=range[0].1 {
                        cells.entry((x, y, z)).or_default().push(index as u32);
                    }
                }
            }
        }
        Self {
            source,
            min,
            cell,
            dims,
            cells,
        }
    }

    fn locate(&self, p: Vec3) -> SurfaceHit {
        let cell_of = |v: Vec3| -> (i32, i32, i32) {
            let local = (v - self.min) / self.cell;
            (
                (local.x.floor() as i32).clamp(0, self.dims[0] - 1),
                (local.y.floor() as i32).clamp(0, self.dims[1] - 1),
                (local.z.floor() as i32).clamp(0, self.dims[2] - 1),
            )
        };
        let (sx, sy, sz) = cell_of(p);
        let mut best: Option<(f32, SurfaceHit)> = None;
        let max_ring = self.dims[0].max(self.dims[1]).max(self.dims[2]) + 2;
        'rings: for ring in 0..=max_ring {
            let x0 = sx - ring;
            let x1 = sx + ring;
            let y0 = sy - ring;
            let y1 = sy + ring;
            let z0 = sz - ring;
            let z1 = sz + ring;
            for z in z0..=z1 {
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        if ring > 0
                            && !(x == x0 || x == x1 || y == y0 || y == y1 || z == z0 || z == z1)
                        {
                            continue;
                        }
                        if x < 0
                            || y < 0
                            || z < 0
                            || x >= self.dims[0]
                            || y >= self.dims[1]
                            || z >= self.dims[2]
                        {
                            continue;
                        }
                        let Some(list) = self.cells.get(&(x, y, z)) else {
                            continue;
                        };
                        for &tri_index in list {
                            let tri = &self.source.indices[tri_index as usize * 3..][..3];
                            let a = self.source.positions[tri[0] as usize];
                            let b = self.source.positions[tri[1] as usize];
                            let c = self.source.positions[tri[2] as usize];
                            let (point, weights) = closest_on_triangle(p, a, b, c);
                            let dist = (point - p).length_squared();
                            if best.as_ref().is_none_or(|(d, _)| dist < *d) {
                                let mut nearest_corner = 0;
                                for k in 1..3 {
                                    if weights[k] > weights[nearest_corner] {
                                        nearest_corner = k;
                                    }
                                }
                                best = Some((
                                    dist,
                                    SurfaceHit {
                                        tri: tri_index as usize,
                                        weights,
                                        point,
                                        nearest: tri[nearest_corner],
                                    },
                                ));
                            }
                        }
                    }
                }
            }
            if let Some((dist, _)) = &best {
                if ring >= 1 && dist.sqrt() <= ring as f32 * self.cell {
                    break 'rings;
                }
            }
        }
        if let Some((_, hit)) = best {
            return hit;
        }
        // Guaranteed fallback: brute force over every source triangle.
        let mut best: Option<(f32, SurfaceHit)> = None;
        for (index, tri) in self.source.indices.chunks_exact(3).enumerate() {
            if tri
                .iter()
                .any(|&i| i as usize >= self.source.positions.len())
            {
                continue;
            }
            let a = self.source.positions[tri[0] as usize];
            let b = self.source.positions[tri[1] as usize];
            let c = self.source.positions[tri[2] as usize];
            let (point, weights) = closest_on_triangle(p, a, b, c);
            let dist = (point - p).length_squared();
            if best.as_ref().is_none_or(|(d, _)| dist < *d) {
                let mut nearest_corner = 0;
                for k in 1..3 {
                    if weights[k] > weights[nearest_corner] {
                        nearest_corner = k;
                    }
                }
                best = Some((
                    dist,
                    SurfaceHit {
                        tri: index,
                        weights,
                        point,
                        nearest: tri[nearest_corner],
                    },
                ));
            }
        }
        match best {
            Some((_, hit)) => hit,
            None => SurfaceHit {
                tri: 0,
                weights: [1.0, 0.0, 0.0],
                point: p,
                nearest: 0,
            },
        }
    }
}

/// Closest point on triangle `a, b, c` (Ericson, Real-Time Collision
/// Detection) and its barycentric weights.
fn closest_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f32; 3]) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = va + vb + vc;
    if denom.abs() <= 1e-20 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let inv = 1.0 / denom;
    let v = vb * inv;
    let w = vc * inv;
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

fn barycentric_float(values: &[f32], tri: [u32; 3], w: [f32; 3]) -> f32 {
    let a = values.get(tri[0] as usize).copied().unwrap_or(0.0);
    let b = values.get(tri[1] as usize).copied().unwrap_or(0.0);
    let c = values.get(tri[2] as usize).copied().unwrap_or(0.0);
    a * w[0] + b * w[1] + c * w[2]
}

fn barycentric_vec3(values: &[Vec3], tri: [u32; 3], w: [f32; 3]) -> Vec3 {
    let a = values.get(tri[0] as usize).copied().unwrap_or(Vec3::ZERO);
    let b = values.get(tri[1] as usize).copied().unwrap_or(Vec3::ZERO);
    let c = values.get(tri[2] as usize).copied().unwrap_or(Vec3::ZERO);
    a * w[0] + b * w[1] + c * w[2]
}

/// Copy point attributes, UVs, colours, scale, groups, primitive attributes
/// and detail attributes from `source` onto the remeshed `out`.
fn transfer_attributes(source: &Geometry, out: &mut Geometry, raw_positions: &[Vec3]) {
    let n = out.positions.len();
    let count = source.point_count();
    let map = ClosestSurface::new(source);
    let hits: Vec<SurfaceHit> = raw_positions.iter().map(|&p| map.locate(p)).collect();
    let tri_points: Vec<[u32; 3]> = hits
        .iter()
        .map(|hit| {
            let base = hit.tri * 3;
            [
                source.indices[base],
                source.indices[base + 1],
                source.indices[base + 2],
            ]
        })
        .collect();

    out.colors = vec![Vec3::ONE; n];
    if source.colors.len() == count && count > 0 {
        for i in 0..n {
            out.colors[i] = barycentric_vec3(&source.colors, tri_points[i], hits[i].weights);
        }
    }
    out.pscale = vec![1.0; n];
    if source.pscale.len() == count && count > 0 {
        for i in 0..n {
            out.pscale[i] = source
                .pscale
                .get(hits[i].nearest as usize)
                .copied()
                .unwrap_or(1.0);
        }
    }
    let attr = &mut out.attributes;
    for (name, column) in &source.attributes.floats {
        if column.len() != count || count == 0 {
            continue;
        }
        attr.floats.insert(
            name.clone(),
            (0..n)
                .map(|i| barycentric_float(column, tri_points[i], hits[i].weights))
                .collect(),
        );
    }
    for (name, column) in &source.attributes.ints {
        if column.len() != count || count == 0 {
            continue;
        }
        attr.ints.insert(
            name.clone(),
            (0..n)
                .map(|i| column.get(hits[i].nearest as usize).copied().unwrap_or(0))
                .collect(),
        );
    }
    for (name, column) in &source.attributes.vectors {
        if column.len() != count || count == 0 {
            continue;
        }
        attr.vectors.insert(
            name.clone(),
            (0..n)
                .map(|i| barycentric_vec3(column, tri_points[i], hits[i].weights))
                .collect(),
        );
    }
    for (name, column) in &source.attributes.strings {
        if column.len() != count || count == 0 {
            continue;
        }
        attr.strings.insert(
            name.clone(),
            (0..n)
                .map(|i| {
                    column
                        .get(hits[i].nearest as usize)
                        .cloned()
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    for (name, column) in &source.attributes.dicts {
        if column.len() != count || count == 0 {
            continue;
        }
        attr.dicts.insert(
            name.clone(),
            (0..n)
                .map(|i| {
                    column
                        .get(hits[i].nearest as usize)
                        .cloned()
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    for (name, column) in &source.attributes.arrays {
        if column.len() != count || count == 0 {
            continue;
        }
        attr.arrays.insert(
            name.clone(),
            (0..n)
                .map(|i| {
                    column
                        .get(hits[i].nearest as usize)
                        .cloned()
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    for (name, column) in &source.attributes.vector_arrays {
        if column.len() != count || count == 0 {
            continue;
        }
        attr.vector_arrays.insert(
            name.clone(),
            (0..n)
                .map(|i| {
                    column
                        .get(hits[i].nearest as usize)
                        .cloned()
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    for (name, column) in &source.attributes.string_arrays {
        if column.len() != count || count == 0 {
            continue;
        }
        attr.string_arrays.insert(
            name.clone(),
            (0..n)
                .map(|i| {
                    column
                        .get(hits[i].nearest as usize)
                        .cloned()
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    attr.meta = source.attributes.meta.clone();

    // Point groups: a new point belongs to a group when its nearest source
    // point belongs to it.
    for (name, members) in &source.groups.points {
        let set: HashSet<u32> = members.iter().copied().collect();
        let kept: Vec<u32> = (0..n)
            .filter(|&i| set.contains(&hits[i].nearest))
            .map(|i| i as u32)
            .collect();
        if !kept.is_empty() {
            out.groups.points.insert(name.clone(), kept);
        }
    }

    let source_prim_rows = source.prim_storage_count();
    let out_prim_rows = out.prim_storage_count();
    let out_prims = out.prim_count();
    let source_logical = source.triangle_to_prim();
    // For each output logical primitive, find its nearest source logical
    // primitive from the primitive centroid.
    let mut source_prim_of_out: Vec<usize> = Vec::with_capacity(out_prims);
    for prim in 0..out_prims {
        let Some(points) = out.logical_prim_points(prim) else {
            source_prim_of_out.push(0);
            continue;
        };
        let mut center = Vec3::ZERO;
        let mut total = 0usize;
        for &point in &points {
            if let Some(position) = out.positions.get(point as usize) {
                center += *position;
                total += 1;
            }
        }
        let center = if total > 0 {
            center / total as f32
        } else {
            Vec3::ZERO
        };
        let hit = map.locate(center);
        let src_prim = source_logical
            .get(hit.tri)
            .copied()
            .unwrap_or(hit.tri.min(source_logical.len().saturating_sub(1)));
        source_prim_of_out.push(src_prim);
    }
    for (name, members) in &source.prim_groups {
        let set: HashSet<usize> = members.iter().map(|m| *m as usize).collect();
        let kept: Vec<u32> = source_prim_of_out
            .iter()
            .enumerate()
            .filter(|(_, src)| set.contains(src))
            .map(|(prim, _)| prim as u32)
            .collect();
        if !kept.is_empty() {
            out.prim_groups.insert(name.clone(), kept);
        }
    }
    if source_prim_rows > 0 && out_prim_rows > 0 {
        let src_rows: Vec<Option<usize>> = source_prim_of_out
            .iter()
            .map(|src| {
                if *src < source.prim_count() {
                    source.prim_storage_row(*src).or(Some(*src))
                } else {
                    None
                }
            })
            .collect();
        let out_rows: Vec<Vec<usize>> = (0..out_prims)
            .map(|prim| out.prim_storage_rows(prim).unwrap_or_default())
            .collect();
        for (name, column) in &source.prim_attributes.floats {
            if column.len() != source_prim_rows {
                continue;
            }
            let mut target = vec![0.0f32; out_prim_rows];
            for prim in 0..out_prims {
                let Some(Some(row)) = src_rows.get(prim) else {
                    continue;
                };
                let value = column.get(*row).copied().unwrap_or(0.0);
                for &slot in &out_rows[prim] {
                    if slot < target.len() {
                        target[slot] = value;
                    }
                }
            }
            out.prim_attributes.floats.insert(name.clone(), target);
        }
        for (name, column) in &source.prim_attributes.ints {
            if column.len() != source_prim_rows {
                continue;
            }
            let mut target = vec![0i32; out_prim_rows];
            for prim in 0..out_prims {
                let Some(Some(row)) = src_rows.get(prim) else {
                    continue;
                };
                let value = column.get(*row).copied().unwrap_or(0);
                for &slot in &out_rows[prim] {
                    if slot < target.len() {
                        target[slot] = value;
                    }
                }
            }
            out.prim_attributes.ints.insert(name.clone(), target);
        }
        for (name, column) in &source.prim_attributes.vectors {
            if column.len() != source_prim_rows {
                continue;
            }
            let mut target = vec![Vec3::ZERO; out_prim_rows];
            for prim in 0..out_prims {
                let Some(Some(row)) = src_rows.get(prim) else {
                    continue;
                };
                let value = column.get(*row).copied().unwrap_or(Vec3::ZERO);
                for &slot in &out_rows[prim] {
                    if slot < target.len() {
                        target[slot] = value;
                    }
                }
            }
            out.prim_attributes.vectors.insert(name.clone(), target);
        }
        for (name, column) in &source.prim_attributes.strings {
            if column.len() != source_prim_rows {
                continue;
            }
            let mut target = vec![String::new(); out_prim_rows];
            for prim in 0..out_prims {
                let Some(Some(row)) = src_rows.get(prim) else {
                    continue;
                };
                let value = column.get(*row).cloned().unwrap_or_default();
                for &slot in &out_rows[prim] {
                    if slot < target.len() {
                        target[slot] = value.clone();
                    }
                }
            }
            out.prim_attributes.strings.insert(name.clone(), target);
        }
    }

    // Detail attributes travel unchanged; the info stamps are added after.
    out.detail_attributes = source.detail_attributes.clone();
}

// ---------------------------------------------------------------------------
// Shared triangle mesh for decimation and isotropic remeshing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum VertexKind {
    Interior,
    Boundary,
    Feature,
    Corner,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EdgeKind {
    Smooth,
    Boundary,
    Feature,
}

#[derive(Clone)]
struct TriMesh {
    pos: Vec<Vec3>,
    tris: Vec<Option<[u32; 3]>>,
    vert_alive: Vec<bool>,
    vert_tris: Vec<BTreeSet<usize>>,
}

impl TriMesh {
    fn from_mesh(pos: Vec<Vec3>, tris: Vec<[u32; 3]>) -> Self {
        let mut vert_tris = vec![BTreeSet::new(); pos.len()];
        let mut stored = Vec::with_capacity(tris.len());
        for (index, tri) in tris.into_iter().enumerate() {
            for &v in &tri {
                vert_tris[v as usize].insert(index);
            }
            stored.push(Some(tri));
        }
        Self {
            vert_alive: vec![true; pos.len()],
            pos,
            tris: stored,
            vert_tris,
        }
    }

    fn tri_alive_count(&self) -> usize {
        self.tris.iter().filter(|tri| tri.is_some()).count()
    }

    fn face_normal(&self, t: usize) -> Vec3 {
        match self.tris[t] {
            Some(tri) => face_normal(&self.pos, tri),
            None => Vec3::ZERO,
        }
    }

    fn edge_tris(&self, a: u32, b: u32) -> Vec<usize> {
        if !self.vert_alive[a as usize] || !self.vert_alive[b as usize] {
            return Vec::new();
        }
        let set_a = &self.vert_tris[a as usize];
        let set_b = &self.vert_tris[b as usize];
        let (small, large) = if set_a.len() <= set_b.len() {
            (set_a, set_b)
        } else {
            (set_b, set_a)
        };
        small
            .iter()
            .copied()
            .filter(|t| large.contains(t) && self.tris[*t].is_some())
            .collect()
    }

    fn neighbours(&self, v: u32) -> BTreeSet<u32> {
        let mut out = BTreeSet::new();
        if !self.vert_alive[v as usize] {
            return out;
        }
        for &t in &self.vert_tris[v as usize] {
            if let Some(tri) = self.tris[t] {
                for &u in &tri {
                    if u != v && self.vert_alive[u as usize] {
                        out.insert(u);
                    }
                }
            }
        }
        out
    }

    fn edge_kind(&self, a: u32, b: u32, feature_cos: f32) -> EdgeKind {
        let shared = self.edge_tris(a, b);
        match shared.len() {
            1 => EdgeKind::Boundary,
            2 => {
                let n0 = self.face_normal(shared[0]);
                let n1 = self.face_normal(shared[1]);
                let lengths = n0.length() * n1.length();
                if lengths <= 1e-12 || n0.dot(n1) / lengths < feature_cos {
                    EdgeKind::Feature
                } else {
                    EdgeKind::Smooth
                }
            }
            _ => EdgeKind::Feature,
        }
    }

    fn vertex_kind(&self, v: u32, feature_cos: f32) -> VertexKind {
        if !self.vert_alive[v as usize] {
            return VertexKind::Corner;
        }
        let mut boundary_neighbours = Vec::new();
        let mut feature_edges = 0usize;
        for u in self.neighbours(v) {
            match self.edge_kind(v, u, feature_cos) {
                EdgeKind::Boundary => boundary_neighbours.push(u),
                EdgeKind::Feature => feature_edges += 1,
                EdgeKind::Smooth => {}
            }
        }
        if boundary_neighbours.len() == 1 || boundary_neighbours.len() > 2 {
            return VertexKind::Corner;
        }
        if boundary_neighbours.len() == 2 {
            let a = (self.pos[boundary_neighbours[0] as usize] - self.pos[v as usize])
                .normalize_or_zero();
            let b = (self.pos[boundary_neighbours[1] as usize] - self.pos[v as usize])
                .normalize_or_zero();
            // Straight boundary vertices have opposite directions (dot -1). A
            // sharp turn above the feature angle is a boundary corner.
            if a.dot(b) > -feature_cos {
                return VertexKind::Corner;
            }
            return VertexKind::Boundary;
        }
        if feature_edges >= 3 {
            return VertexKind::Corner;
        }
        if feature_edges >= 1 {
            return VertexKind::Feature;
        }
        VertexKind::Interior
    }

    fn add_vertex(&mut self, p: Vec3) -> u32 {
        let id = self.pos.len() as u32;
        self.pos.push(p);
        self.vert_alive.push(true);
        self.vert_tris.push(BTreeSet::new());
        id
    }

    fn insert_tri(&mut self, tri: [u32; 3]) -> usize {
        let index = self.tris.len();
        self.tris.push(Some(tri));
        for &v in &tri {
            self.vert_tris[v as usize].insert(index);
        }
        index
    }

    fn remove_tri(&mut self, t: usize) {
        if let Some(tri) = self.tris[t].take() {
            for &v in &tri {
                self.vert_tris[v as usize].remove(&t);
            }
        }
    }

    fn replace_tri(&mut self, t: usize, tri: [u32; 3]) {
        if let Some(old) = self.tris[t] {
            for &v in &old {
                self.vert_tris[v as usize].remove(&t);
            }
        }
        self.tris[t] = Some(tri);
        for &v in &tri {
            self.vert_tris[v as usize].insert(t);
        }
    }

    /// Link condition: the common neighbours of the two endpoints must be
    /// exactly the opposite vertices of the triangles sharing the edge.
    fn can_collapse(&self, keep: u32, remove: u32) -> bool {
        if keep == remove || !self.vert_alive[keep as usize] || !self.vert_alive[remove as usize] {
            return false;
        }
        let shared = self.edge_tris(keep, remove);
        if shared.is_empty() || shared.len() > 2 {
            return false;
        }
        let mut opposite = BTreeSet::new();
        for &t in &shared {
            if let Some(tri) = self.tris[t] {
                for &v in &tri {
                    if v != keep && v != remove {
                        opposite.insert(v);
                    }
                }
            }
        }
        let na: BTreeSet<u32> = self
            .neighbours(keep)
            .into_iter()
            .filter(|v| *v != remove)
            .collect();
        let nb: BTreeSet<u32> = self
            .neighbours(remove)
            .into_iter()
            .filter(|v| *v != keep)
            .collect();
        let common: BTreeSet<u32> = na.intersection(&nb).copied().collect();
        common == opposite
    }

    /// Choose which vertex survives and where it goes. Interior edges may move
    /// to `interior_pos`; boundary, feature and corner vertices stay at their
    /// own positions so open boundaries and hard creases keep their shape.
    fn collapse_plan(
        &self,
        a: u32,
        b: u32,
        feature_cos: f32,
        interior_pos: Vec3,
    ) -> Option<(u32, u32, Vec3)> {
        let ka = self.vertex_kind(a, feature_cos);
        let kb = self.vertex_kind(b, feature_cos);
        if ka == VertexKind::Corner || kb == VertexKind::Corner {
            return match (ka, kb) {
                (VertexKind::Corner, VertexKind::Interior) => Some((a, b, self.pos[a as usize])),
                (VertexKind::Interior, VertexKind::Corner) => Some((b, a, self.pos[b as usize])),
                _ => None,
            };
        }
        match (ka, kb) {
            (VertexKind::Interior, VertexKind::Interior) => Some((a, b, interior_pos)),
            (VertexKind::Interior, VertexKind::Boundary) => Some((b, a, self.pos[b as usize])),
            (VertexKind::Boundary, VertexKind::Interior) => Some((a, b, self.pos[a as usize])),
            (VertexKind::Interior, VertexKind::Feature) => Some((b, a, self.pos[b as usize])),
            (VertexKind::Feature, VertexKind::Interior) => Some((a, b, self.pos[a as usize])),
            (VertexKind::Boundary, VertexKind::Boundary)
                if self.edge_kind(a, b, feature_cos) == EdgeKind::Boundary =>
            {
                let (keep, remove) = if a <= b { (a, b) } else { (b, a) };
                Some((keep, remove, self.pos[keep as usize]))
            }
            (VertexKind::Feature, VertexKind::Feature)
                if self.edge_kind(a, b, feature_cos) == EdgeKind::Feature =>
            {
                let (keep, remove) = if a <= b { (a, b) } else { (b, a) };
                Some((keep, remove, self.pos[keep as usize]))
            }
            _ => None,
        }
    }

    /// Collapse `remove` into `keep` at `position`. Rejects any collapse that
    /// would flip or degenerate a surviving triangle.
    fn collapse(&mut self, keep: u32, remove: u32, position: Vec3) -> bool {
        if keep == remove || !self.vert_alive[keep as usize] || !self.vert_alive[remove as usize] {
            return false;
        }
        let mut affected: BTreeSet<usize> = self.vert_tris[keep as usize].clone();
        affected.extend(self.vert_tris[remove as usize].iter().copied());
        // Plan the new triangles and check for normal flips first.
        let mut changes: Vec<(Option<usize>, Option<[u32; 3]>)> = Vec::new();
        for &t in &affected {
            let Some(tri) = self.tris[t] else { continue };
            let has_keep = tri.contains(&keep);
            let has_remove = tri.contains(&remove);
            if has_keep && has_remove {
                changes.push((Some(t), None));
                continue;
            }
            if !has_remove {
                continue;
            }
            let new_tri = [
                if tri[0] == remove { keep } else { tri[0] },
                if tri[1] == remove { keep } else { tri[1] },
                if tri[2] == remove { keep } else { tri[2] },
            ];
            if new_tri[0] == new_tri[1] || new_tri[1] == new_tri[2] || new_tri[0] == new_tri[2] {
                return false;
            }
            let old_normal = face_normal(&self.pos, tri);
            let mut new_pos = self.pos.clone();
            new_pos[keep as usize] = position;
            let new_normal = face_normal(&new_pos, new_tri);
            // A surviving triangle must keep real area; removing it instead
            // would open a hole in a closed mesh.
            if new_normal.length_squared() <= 1e-16 {
                return false;
            }
            let old_len = old_normal.length();
            let new_len = new_normal.length();
            if old_len > 1e-12
                && new_len > 1e-12
                && old_normal.dot(new_normal) / (old_len * new_len) < 0.05
            {
                return false;
            }
            changes.push((Some(t), Some(new_tri)));
        }
        // Commit.
        self.pos[keep as usize] = position;
        for (slot, new_tri) in changes {
            let t = slot.unwrap();
            match new_tri {
                Some(tri) => self.replace_tri(t, tri),
                None => self.remove_tri(t),
            }
        }
        self.vert_alive[remove as usize] = false;
        self.vert_tris[remove as usize].clear();
        true
    }

    fn unique_edges(&self) -> Vec<(u32, u32)> {
        let mut edges = BTreeSet::new();
        for tri in self.tris.iter().flatten() {
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                if a != b {
                    edges.insert(if a < b { (a, b) } else { (b, a) });
                }
            }
        }
        edges.into_iter().collect()
    }

    fn to_raw(&self) -> RawMesh {
        let mut remap = vec![u32::MAX; self.pos.len()];
        let mut positions = Vec::new();
        let mut tris = Vec::new();
        for tri in self.tris.iter().flatten() {
            let mut mapped = [0u32; 3];
            for (slot, &v) in tri.iter().enumerate() {
                if remap[v as usize] == u32::MAX {
                    remap[v as usize] = positions.len() as u32;
                    positions.push(self.pos[v as usize]);
                }
                mapped[slot] = remap[v as usize];
            }
            if mapped[0] != mapped[1] && mapped[1] != mapped[2] && mapped[0] != mapped[2] {
                tris.push(mapped);
            }
        }
        RawMesh {
            positions,
            tris,
            quads: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Quadric error metric decimation
// ---------------------------------------------------------------------------

/// Symmetric 4x4 quadric stored as the upper triangle: q00, q01, q02, q03,
/// q11, q12, q13, q22, q23, q33.
#[derive(Clone, Copy, Default, Debug)]
struct Quadric([f64; 10]);

impl Quadric {
    fn plane(normal: Vec3, offset: f32, weight: f64) -> Self {
        let a = normal.x as f64;
        let b = normal.y as f64;
        let c = normal.z as f64;
        let d = offset as f64;
        Quadric([
            a * a * weight,
            a * b * weight,
            a * c * weight,
            a * d * weight,
            b * b * weight,
            b * c * weight,
            b * d * weight,
            c * c * weight,
            c * d * weight,
            d * d * weight,
        ])
    }

    fn add(&mut self, other: &Quadric) {
        for i in 0..10 {
            self.0[i] += other.0[i];
        }
    }

    fn sum(&self, other: &Quadric) -> Quadric {
        let mut out = *self;
        out.add(other);
        out
    }

    fn eval(&self, p: Vec3) -> f64 {
        let x = p.x as f64;
        let y = p.y as f64;
        let z = p.z as f64;
        let q = self.0;
        q[0] * x * x
            + 2.0 * q[1] * x * y
            + 2.0 * q[2] * x * z
            + 2.0 * q[3] * x
            + q[4] * y * y
            + 2.0 * q[5] * y * z
            + 2.0 * q[6] * y
            + q[7] * z * z
            + 2.0 * q[8] * z
            + q[9]
    }

    /// Solve the 3x3 system for the quadric minimiser, if it is well
    /// conditioned.
    fn optimal(&self) -> Option<Vec3> {
        let q = self.0;
        let mut matrix = [
            [q[0], q[1], q[2], -q[3]],
            [q[1], q[4], q[5], -q[6]],
            [q[2], q[5], q[7], -q[8]],
        ];
        let mut scale = 0.0f64;
        for row in &matrix {
            for value in &row[..3] {
                scale = scale.max(value.abs());
            }
        }
        if scale <= 1e-14 {
            return None;
        }
        for col in 0..3 {
            let mut pivot = col;
            for row in (col + 1)..3 {
                if matrix[row][col].abs() > matrix[pivot][col].abs() {
                    pivot = row;
                }
            }
            if matrix[pivot][col].abs() <= 1e-10 * scale {
                return None;
            }
            matrix.swap(col, pivot);
            let divisor = matrix[col][col];
            for k in col..4 {
                matrix[col][k] /= divisor;
            }
            for row in 0..3 {
                if row == col {
                    continue;
                }
                let factor = matrix[row][col];
                if factor == 0.0 {
                    continue;
                }
                for k in col..4 {
                    matrix[row][k] -= factor * matrix[col][k];
                }
            }
        }
        let out = Vec3::new(
            matrix[0][3] as f32,
            matrix[1][3] as f32,
            matrix[2][3] as f32,
        );
        out.is_finite().then_some(out)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Cost(f64);

impl Eq for Cost {}

impl PartialOrd for Cost {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Cost {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct HeapEntry {
    cost: Cost,
    a: u32,
    b: u32,
    version_a: u32,
    version_b: u32,
}

fn face_quadric(pos: &[Vec3], tri: [u32; 3]) -> Quadric {
    let normal = face_normal(pos, tri);
    let area2 = normal.length();
    if area2 <= 1e-12 {
        return Quadric::default();
    }
    let unit = normal / area2;
    let d = -unit.dot(pos[tri[0] as usize]);
    Quadric::plane(unit, d, (area2 * 0.5) as f64)
}

fn optimal_position(q: &Quadric, a: Vec3, b: Vec3) -> Vec3 {
    let mid = (a + b) * 0.5;
    let edge_len = (a - b).length().max(1e-6);
    let mut best = mid;
    let mut best_cost = q.eval(mid);
    for candidate in [a, b] {
        let cost = q.eval(candidate);
        if cost < best_cost {
            best = candidate;
            best_cost = cost;
        }
    }
    if let Some(opt) = q.optimal() {
        if opt.distance(mid) <= 2.5 * edge_len {
            let cost = q.eval(opt);
            if cost < best_cost {
                best = opt;
            }
        }
    }
    best
}

fn decimate_remesh(source: &Geometry, opts: &RemeshOptions) -> Result<RawMesh, String> {
    let (positions, tris) = welded_mesh(source)?;
    let mut mesh = TriMesh::from_mesh(positions, tris);
    let target = opts.target_count.max(4);
    if mesh.tri_alive_count() <= target {
        return Ok(mesh.to_raw());
    }
    let cos_f = opts.feature_angle.to_radians().cos();
    let n = mesh.pos.len();
    let mut quadrics = vec![Quadric::default(); n];
    for t in 0..mesh.tris.len() {
        if let Some(tri) = mesh.tris[t] {
            let q = face_quadric(&mesh.pos, tri);
            for &v in &tri {
                quadrics[v as usize].add(&q);
            }
        }
    }
    // Boundary and hard-edge constraint quadrics keep open borders on their
    // border line and sharp creases on their crease line.
    for (a, b) in mesh.unique_edges() {
        let pa = mesh.pos[a as usize];
        let pb = mesh.pos[b as usize];
        let edge = pb - pa;
        let length = edge.length();
        if length <= 1e-9 {
            continue;
        }
        match mesh.edge_kind(a, b, cos_f) {
            EdgeKind::Boundary => {
                let shared = mesh.edge_tris(a, b);
                if let Some(&t) = shared.first() {
                    let normal = mesh.face_normal(t).normalize_or_zero();
                    let plane_normal = edge.cross(normal).normalize_or_zero();
                    if plane_normal.length_squared() > 0.0 {
                        let q = Quadric::plane(
                            plane_normal,
                            -plane_normal.dot(pa),
                            BOUNDARY_WEIGHT * length as f64,
                        );
                        quadrics[a as usize].add(&q);
                        quadrics[b as usize].add(&q);
                    }
                }
            }
            EdgeKind::Feature => {
                for &t in &mesh.edge_tris(a, b) {
                    let normal = mesh.face_normal(t).normalize_or_zero();
                    let plane_normal = edge.cross(normal).normalize_or_zero();
                    if plane_normal.length_squared() > 0.0 {
                        let q = Quadric::plane(
                            plane_normal,
                            -plane_normal.dot(pa),
                            BOUNDARY_WEIGHT * 0.5 * length as f64,
                        );
                        quadrics[a as usize].add(&q);
                        quadrics[b as usize].add(&q);
                    }
                }
            }
            EdgeKind::Smooth => {}
        }
    }
    let mut version = vec![0u32; n];
    let mut heap: BinaryHeap<std::cmp::Reverse<HeapEntry>> = BinaryHeap::new();
    let edge_plan =
        |mesh: &TriMesh, quadrics: &[Quadric], a: u32, b: u32| -> Option<(u32, u32, Vec3, f64)> {
            let pa = mesh.pos[a as usize];
            let pb = mesh.pos[b as usize];
            let combined = quadrics[a as usize].sum(&quadrics[b as usize]);
            let interior_pos = optimal_position(&combined, pa, pb);
            let (keep, remove, pos) = mesh.collapse_plan(a, b, cos_f, interior_pos)?;
            let mut cost = combined.eval(pos);
            if !cost.is_finite() || cost < 0.0 {
                cost = 0.0;
            }
            Some((keep, remove, pos, cost))
        };
    for (a, b) in mesh.unique_edges() {
        if let Some((_, _, _, cost)) = edge_plan(&mesh, &quadrics, a, b) {
            heap.push(std::cmp::Reverse(HeapEntry {
                cost: Cost(cost),
                a,
                b,
                version_a: version[a as usize],
                version_b: version[b as usize],
            }));
        }
    }
    while mesh.tri_alive_count() > target {
        let Some(std::cmp::Reverse(entry)) = heap.pop() else {
            break;
        };
        let (a, b) = (entry.a, entry.b);
        if !mesh.vert_alive[a as usize] || !mesh.vert_alive[b as usize] {
            continue;
        }
        if entry.version_a != version[a as usize] || entry.version_b != version[b as usize] {
            continue;
        }
        if mesh.edge_tris(a, b).is_empty() {
            continue;
        }
        let Some((keep, remove, pos, _)) = edge_plan(&mesh, &quadrics, a, b) else {
            continue;
        };
        if !mesh.can_collapse(keep, remove) {
            continue;
        }
        if !mesh.collapse(keep, remove, pos) {
            continue;
        }
        let removed_quadric = quadrics[remove as usize];
        quadrics[keep as usize].add(&removed_quadric);
        version[keep as usize] = version[keep as usize].wrapping_add(1);
        version[remove as usize] = version[remove as usize].wrapping_add(1);
        let neighbours: Vec<u32> = mesh.neighbours(keep).into_iter().collect();
        for u in neighbours {
            if let Some((_, _, _, cost)) = edge_plan(&mesh, &quadrics, keep, u) {
                heap.push(std::cmp::Reverse(HeapEntry {
                    cost: Cost(cost),
                    a: keep,
                    b: u,
                    version_a: version[keep as usize],
                    version_b: version[u as usize],
                }));
            }
            // Keep the other direction too when `u` sorts before `keep`; the
            // edge plan is symmetric for ordering purposes.
            if u < keep
                && let Some((_, _, _, cost)) = edge_plan(&mesh, &quadrics, u, keep)
            {
                heap.push(std::cmp::Reverse(HeapEntry {
                    cost: Cost(cost),
                    a: u,
                    b: keep,
                    version_a: version[u as usize],
                    version_b: version[keep as usize],
                }));
            }
        }
    }
    Ok(mesh.to_raw())
}

// ---------------------------------------------------------------------------
// Isotropic remeshing
// ---------------------------------------------------------------------------

fn isotropic_remesh(source: &Geometry, opts: &RemeshOptions) -> Result<RawMesh, String> {
    let (positions, tris) = welded_mesh(source)?;
    let mut mesh = TriMesh::from_mesh(positions, tris);
    let length = opts.edge_length;
    if length <= 0.0 || !length.is_finite() {
        return Err("Remesh: Target Edge Length must be greater than zero.".to_string());
    }
    let cos_f = opts.feature_angle.to_radians().cos();
    let map = ClosestSurface::new(source);
    for _ in 0..opts.iterations.max(1) {
        split_long_edges(&mut mesh, length)?;
        collapse_short_edges(&mut mesh, length, cos_f);
        flip_edges(&mut mesh, cos_f);
        smooth_vertices(&mut mesh, &map, cos_f);
    }
    Ok(mesh.to_raw())
}

fn split_long_edges(mesh: &mut TriMesh, length: f32) -> Result<(), String> {
    let threshold = length * 4.0 / 3.0;
    let edges = mesh.unique_edges();
    for (a, b) in edges {
        if !mesh.vert_alive[a as usize] || !mesh.vert_alive[b as usize] {
            continue;
        }
        if (mesh.pos[a as usize] - mesh.pos[b as usize]).length() <= threshold {
            continue;
        }
        let shared = mesh.edge_tris(a, b);
        if shared.len() != 1 && shared.len() != 2 {
            continue;
        }
        if mesh.tri_alive_count() + shared.len() > MAX_REMESH_TRIS {
            return Err(format!(
                "Remesh: Target Edge Length {length} would create more than {MAX_REMESH_TRIS} triangles; use a larger value."
            ));
        }
        let mid = (mesh.pos[a as usize] + mesh.pos[b as usize]) * 0.5;
        let m = mesh.add_vertex(mid);
        for t in shared {
            let Some(tri) = mesh.tris[t] else { continue };
            // Find the directed edge a->b or b->a in the triangle ring.
            let mut directed = None;
            for k in 0..3 {
                let u = tri[k];
                let v = tri[(k + 1) % 3];
                if (u == a && v == b) || (u == b && v == a) {
                    directed = Some((u, v, tri[(k + 2) % 3]));
                    break;
                }
            }
            let Some((u, v, w)) = directed else { continue };
            mesh.replace_tri(t, [u, m, w]);
            mesh.insert_tri([m, v, w]);
        }
    }
    Ok(())
}

fn collapse_short_edges(mesh: &mut TriMesh, length: f32, cos_f: f32) {
    let threshold = length * 4.0 / 5.0;
    let mut edges: Vec<(f32, u32, u32)> = mesh
        .unique_edges()
        .into_iter()
        .map(|(a, b)| ((mesh.pos[a as usize] - mesh.pos[b as usize]).length(), a, b))
        .filter(|(len, _, _)| *len < threshold)
        .collect();
    edges.sort_by(|x, y| {
        x.0.total_cmp(&y.0)
            .then_with(|| x.1.cmp(&y.1))
            .then_with(|| x.2.cmp(&y.2))
    });
    for (_, a, b) in edges {
        if !mesh.vert_alive[a as usize] || !mesh.vert_alive[b as usize] {
            continue;
        }
        if (mesh.pos[a as usize] - mesh.pos[b as usize]).length() >= threshold {
            continue;
        }
        let mid = (mesh.pos[a as usize] + mesh.pos[b as usize]) * 0.5;
        let Some((keep, remove, pos)) = mesh.collapse_plan(a, b, cos_f, mid) else {
            continue;
        };
        if !mesh.can_collapse(keep, remove) {
            continue;
        }
        mesh.collapse(keep, remove, pos);
    }
}

fn flip_edges(mesh: &mut TriMesh, cos_f: f32) {
    let edges = mesh.unique_edges();
    for (a, b) in edges {
        if !mesh.vert_alive[a as usize] || !mesh.vert_alive[b as usize] {
            continue;
        }
        if mesh.edge_kind(a, b, cos_f) != EdgeKind::Smooth {
            continue;
        }
        if mesh.vertex_kind(a, cos_f) != VertexKind::Interior
            || mesh.vertex_kind(b, cos_f) != VertexKind::Interior
        {
            continue;
        }
        let shared = mesh.edge_tris(a, b);
        if shared.len() != 2 {
            continue;
        }
        // Normalise so the first triangle has directed edge a->b and the
        // second b->a.
        let mut t_ab = None;
        let mut t_ba = None;
        let mut third_c = None;
        let mut third_d = None;
        for &t in &shared {
            let Some(tri) = mesh.tris[t] else { continue };
            for k in 0..3 {
                let u = tri[k];
                let v = tri[(k + 1) % 3];
                let w = tri[(k + 2) % 3];
                if u == a && v == b {
                    t_ab = Some(t);
                    third_c = Some(w);
                } else if u == b && v == a {
                    t_ba = Some(t);
                    third_d = Some(w);
                }
            }
        }
        let (Some(t_ab), Some(t_ba), Some(c), Some(d)) = (t_ab, t_ba, third_c, third_d) else {
            continue;
        };
        if c == d {
            continue;
        }
        if !mesh.edge_tris(c, d).is_empty() {
            continue;
        }
        if mesh.vertex_kind(c, cos_f) != VertexKind::Interior
            || mesh.vertex_kind(d, cos_f) != VertexKind::Interior
        {
            continue;
        }
        let deg = |v: u32| mesh.neighbours(v).len() as i32;
        let (da, db, dc, dd) = (deg(a), deg(b), deg(c), deg(d));
        let before = (da - 6).abs() + (db - 6).abs() + (dc - 6).abs() + (dd - 6).abs();
        let after =
            (da - 1 - 6).abs() + (db - 1 - 6).abs() + (dc + 1 - 6).abs() + (dd + 1 - 6).abs();
        if after >= before {
            continue;
        }
        let new_ab = [a, d, c];
        let new_ba = [b, c, d];
        let n0 = mesh.face_normal(t_ab);
        let n1 = mesh.face_normal(t_ba);
        let m0 = face_normal(&mesh.pos, new_ab);
        let m1 = face_normal(&mesh.pos, new_ba);
        if m0.length_squared() <= 1e-16 || m1.length_squared() <= 1e-16 {
            continue;
        }
        if m0.normalize().dot(n0.normalize_or_zero()) < 0.1
            || m1.normalize().dot(n1.normalize_or_zero()) < 0.1
        {
            continue;
        }
        mesh.replace_tri(t_ab, new_ab);
        mesh.replace_tri(t_ba, new_ba);
    }
}

fn smooth_vertices(mesh: &mut TriMesh, map: &ClosestSurface, cos_f: f32) {
    let mut updates = Vec::new();
    for v in 0..mesh.pos.len() {
        if !mesh.vert_alive[v] {
            continue;
        }
        if mesh.vertex_kind(v as u32, cos_f) != VertexKind::Interior {
            continue;
        }
        let neighbours = mesh.neighbours(v as u32);
        if neighbours.is_empty() {
            continue;
        }
        let mut average = Vec3::ZERO;
        for &u in &neighbours {
            average += mesh.pos[u as usize];
        }
        average /= neighbours.len() as f32;
        let moved = mesh.pos[v] + (average - mesh.pos[v]) * 0.5;
        let hit = map.locate(moved);
        updates.push((v, hit.point));
    }
    for (v, p) in updates {
        mesh.pos[v] = p;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{box_mesh, grid_mesh, sphere_mesh, torus_mesh};
    use glam::Vec2;

    fn opts(mode: usize) -> RemeshOptions {
        RemeshOptions {
            mode,
            ..RemeshOptions::default()
        }
    }

    /// Edge watertightness by position: normal-split vertices at hard edges
    /// duplicate a point, so compare welded positions rather than point ids.
    fn edges_shared_twice(geo: &Geometry) -> bool {
        let mut ids: HashMap<(i64, i64, i64), u32> = HashMap::new();
        let mut remap = Vec::with_capacity(geo.positions.len());
        for p in &geo.positions {
            let key = (
                (p.x * 1e5).round() as i64,
                (p.y * 1e5).round() as i64,
                (p.z * 1e5).round() as i64,
            );
            let next = ids.len() as u32;
            remap.push(*ids.entry(key).or_insert(next));
        }
        let mut counts: HashMap<(u32, u32), usize> = HashMap::new();
        for tri in geo.indices.chunks_exact(3) {
            for k in 0..3 {
                let a = remap[tri[k] as usize];
                let b = remap[tri[(k + 1) % 3] as usize];
                if a != b {
                    *counts
                        .entry(if a < b { (a, b) } else { (b, a) })
                        .or_default() += 1;
                }
            }
        }
        counts.values().all(|count| *count == 2)
    }

    fn boundary_points(geo: &Geometry) -> Vec<u32> {
        let mut counts: HashMap<(u32, u32), usize> = HashMap::new();
        for tri in geo.indices.chunks_exact(3) {
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                *counts
                    .entry(if a < b { (a, b) } else { (b, a) })
                    .or_default() += 1;
            }
        }
        let mut set = BTreeSet::new();
        for ((a, b), count) in counts {
            if count == 1 {
                set.insert(a);
                set.insert(b);
            }
        }
        set.into_iter().collect()
    }

    fn edge_lengths(geo: &Geometry) -> Vec<f32> {
        let mut lengths = Vec::new();
        for tri in geo.indices.chunks_exact(3) {
            for k in 0..3 {
                let a = geo.positions[tri[k] as usize];
                let b = geo.positions[tri[(k + 1) % 3] as usize];
                lengths.push((a - b).length());
            }
        }
        lengths
    }

    #[test]
    fn voxel_mode_builds_a_closed_quad_shell_and_reports_counts() {
        let cube = box_mesh(Vec3::ONE, 1);
        let out = remesh_geometry(&cube, &opts(0)).expect("voxel remesh");
        assert!(!out.is_empty());
        assert_eq!(
            out.tri_count() % 2,
            0,
            "every quad arrives as two triangles"
        );
        let polygons = out.logical_polygons();
        assert!(
            polygons.iter().all(|polygon| polygon.len() == 4),
            "voxel output is quads"
        );
        assert!(edges_shared_twice(&out), "the voxel shell is closed");
        let before = cube.bounds();
        let after = out.bounds();
        assert!((after.min - before.min).length() <= 0.5);
        assert!((after.max - before.max).length() <= 0.5);
        let info = out.detail_attributes.strings["remesh_info"][0].clone();
        assert!(info.starts_with("Voxel · Points"));
        assert_eq!(
            out.detail_attributes.ints["remesh_before_points"][0],
            cube.point_count() as i32
        );
        assert_eq!(
            out.detail_attributes.ints["remesh_after_points"][0],
            out.point_count() as i32
        );
        assert_eq!(
            out.detail_attributes.ints["remesh_after_prims"][0],
            out.prim_count() as i32
        );
        assert!(
            out.prim_count() > 20 && out.prim_count() < 1500,
            "a 1 m cube at 0.12 voxel is a small grid, got {}",
            out.prim_count()
        );
    }

    #[test]
    fn adaptive_voxel_refines_near_curvature_and_adds_faces() {
        // A coarse cube has curvature only at its corners.
        let cube = box_mesh(Vec3::ONE, 1);
        let uniform = remesh_geometry(
            &cube,
            &RemeshOptions {
                mode: 0,
                voxel: 0.34,
                adaptive: false,
                ..RemeshOptions::default()
            },
        )
        .expect("uniform");
        let adaptive = remesh_geometry(
            &cube,
            &RemeshOptions {
                mode: 0,
                voxel: 0.34,
                adaptive: true,
                curvature: 0.5,
                ..RemeshOptions::default()
            },
        )
        .expect("adaptive");
        assert!(
            adaptive.tri_count() > uniform.tri_count(),
            "adaptive {} vs uniform {}",
            adaptive.tri_count(),
            uniform.tri_count()
        );
        // Adaptive faces come in two sizes: base voxels and half-size voxels.
        let mut lengths: Vec<f32> = edge_lengths(&adaptive);
        lengths.sort_by(|a, b| a.total_cmp(b));
        lengths.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        assert!(
            lengths.len() >= 2,
            "adaptive grid has refined and base cells: {lengths:?}"
        );
        assert!(lengths.iter().any(|len| (*len - 0.17).abs() < 1e-3));
    }

    #[test]
    fn voxel_mode_keeps_uvs_and_point_attributes() {
        let mut cube = box_mesh(Vec3::ONE, 2);
        cube.attributes.vectors.insert(
            "uv".to_string(),
            vec![Vec3::new(0.25, 0.75, 0.0); cube.point_count()],
        );
        cube.attributes
            .floats
            .insert("mask".to_string(), vec![0.7; cube.point_count()]);
        let out = remesh_geometry(&cube, &opt_voxel(0.25)).expect("voxel");
        assert_eq!(out.attributes.vectors["uv"].len(), out.point_count());
        assert!(
            out.attributes.vectors["uv"]
                .iter()
                .all(|uv| (uv.x - 0.25).abs() < 0.05 && (uv.y - 0.75).abs() < 0.05)
        );
        assert!(
            out.attributes.floats["mask"]
                .iter()
                .all(|mask| (mask - 0.7).abs() < 0.05)
        );
    }

    fn opt_voxel(voxel: f32) -> RemeshOptions {
        RemeshOptions {
            mode: 0,
            voxel,
            ..RemeshOptions::default()
        }
    }

    #[test]
    fn decimate_reaches_the_target_count_and_keeps_the_shape() {
        let sphere = sphere_mesh(1.0, 24);
        let before = sphere.tri_count();
        let out = remesh_geometry(
            &sphere,
            &RemeshOptions {
                mode: 1,
                target_count: 300,
                ..RemeshOptions::default()
            },
        )
        .expect("decimate");
        assert!(out.tri_count() < before, "{} < {}", out.tri_count(), before);
        assert!(
            (out.tri_count() as i32 - 300).abs() <= 2,
            "decimated to {}",
            out.tri_count()
        );
        let bounds = out.bounds();
        assert!(
            bounds.min.x > -1.12
                && bounds.max.x < 1.12
                && bounds.min.y > -1.12
                && bounds.max.y < 1.12,
            "bounds kept: {:?} {:?}",
            bounds.min,
            bounds.max
        );
        assert!(edges_shared_twice(&out), "closed after decimation");
        let info = out.detail_attributes.strings["remesh_info"][0].clone();
        assert!(info.starts_with("Decimate · Points"));
    }

    #[test]
    fn decimate_preserves_open_boundaries_and_hard_edges() {
        // Open plane: the boundary must stay a closed border on the perimeter
        // and the four corners must survive.
        let plane = grid_mesh(Vec2::new(2.0, 2.0), 10);
        let decimated = remesh_geometry(
            &plane,
            &RemeshOptions {
                mode: 1,
                target_count: 40,
                ..RemeshOptions::default()
            },
        )
        .expect("decimate plane");
        assert!(decimated.tri_count() < plane.tri_count());
        let boundary = boundary_points(&decimated);
        assert!(!boundary.is_empty(), "open plane keeps its boundary");
        for &point in &boundary {
            let p = decimated.positions[point as usize];
            let on_edge = p.x.abs() > 0.999 || p.z.abs() > 0.999;
            assert!(on_edge, "boundary point {p:?} stayed on the perimeter");
        }
        // All four corners remain.
        let bounds = decimated.bounds();
        assert!((bounds.min - Vec3::new(-1.0, 0.0, -1.0)).length() < 1e-3);
        assert!((bounds.max - Vec3::new(1.0, 0.0, 1.0)).length() < 1e-3);

        // Subdivided cube: hard edges (90 degrees) stay sharp where they
        // survive, and the cube silhouette does not round off.
        let cube = box_mesh(Vec3::ONE, 6);
        let decimated = remesh_geometry(
            &cube,
            &RemeshOptions {
                mode: 1,
                target_count: 120,
                ..RemeshOptions::default()
            },
        )
        .expect("decimate cube");
        assert!(decimated.tri_count() < cube.tri_count());
        assert!((decimated.bounds().min - Vec3::splat(-0.5)).length() < 1e-3);
        assert!((decimated.bounds().max - Vec3::splat(0.5)).length() < 1e-3);
        // Every output vertex normal lies on a cube face axis, proving flat
        // faces and hard edges were kept through the vertex split.
        assert!(decimated.normals.iter().all(|normal| {
            normal.abs().max_element() > 0.99 && normal.abs().min_element() < 0.01
        }));
    }

    #[test]
    fn isotropic_reaches_the_target_edge_length_and_keeps_the_boundary() {
        let sphere = sphere_mesh(1.0, 24);
        let out = remesh_geometry(
            &sphere,
            &RemeshOptions {
                mode: 2,
                edge_length: 0.24,
                iterations: 3,
                ..RemeshOptions::default()
            },
        )
        .expect("isotropic");
        assert!(out.tri_count() > 100);
        let lengths = edge_lengths(&out);
        let mean = lengths.iter().sum::<f32>() / lengths.len() as f32;
        assert!(
            (mean - 0.24).abs() < 0.04,
            "mean edge {mean} near target 0.24"
        );
        assert!(edges_shared_twice(&out), "closed sphere stays closed");
        // Points stay on the input sphere surface.
        for p in &out.positions {
            assert!(
                (p.length() - 1.0).abs() < 0.05,
                "point {p:?} off the sphere"
            );
        }
        let info = out.detail_attributes.strings["remesh_info"][0].clone();
        assert!(info.starts_with("Isotropic · Points"));
    }

    #[test]
    fn isotropic_keeps_open_plane_boundary_on_the_perimeter() {
        let plane = grid_mesh(Vec2::new(2.0, 2.0), 6);
        let out = remesh_geometry(
            &plane,
            &RemeshOptions {
                mode: 2,
                edge_length: 0.2,
                iterations: 2,
                ..RemeshOptions::default()
            },
        )
        .expect("isotropic plane");
        let boundary = boundary_points(&out);
        assert!(!boundary.is_empty());
        for &point in &boundary {
            let p = out.positions[point as usize];
            let on_edge = p.x.abs() > 0.999 || p.z.abs() > 0.999;
            assert!(on_edge, "boundary point {p:?} moved off the perimeter");
        }
        let bounds = out.bounds();
        assert!((bounds.min - Vec3::new(-1.0, 0.0, -1.0)).length() < 1e-3);
        assert!((bounds.max - Vec3::new(1.0, 0.0, 1.0)).length() < 1e-3);
    }

    #[test]
    fn remesh_transfers_uvs_and_point_attributes_in_all_modes() {
        let mut torus = torus_mesh(1.0, 0.35, 24, 12);
        let count = torus.point_count();
        torus.attributes.vectors.insert(
            "uv".to_string(),
            torus
                .positions
                .iter()
                .map(|p| Vec3::new(0.5 + p.x * 0.2, 0.5 + p.z * 0.2, 0.0))
                .collect(),
        );
        torus.attributes.floats.insert(
            "height".to_string(),
            torus.positions.iter().map(|p| p.y).collect(),
        );
        torus
            .attributes
            .ints
            .insert("tag".to_string(), vec![7; count]);
        torus
            .attributes
            .strings
            .insert("mat".to_string(), vec!["gold".to_string(); count]);
        torus.groups.points.insert(
            "top".to_string(),
            (0..count as u32)
                .filter(|&i| torus.positions[i as usize].y > 0.1)
                .collect(),
        );
        let cases = [
            RemeshOptions {
                mode: 0,
                voxel: 0.25,
                ..RemeshOptions::default()
            },
            RemeshOptions {
                mode: 1,
                target_count: 120,
                ..RemeshOptions::default()
            },
            RemeshOptions {
                mode: 2,
                edge_length: 0.22,
                iterations: 2,
                ..RemeshOptions::default()
            },
        ];
        for options in cases {
            let out = remesh_geometry(&torus, &options).expect("remesh");
            let n = out.point_count();
            assert_eq!(out.attributes.vectors["uv"].len(), n);
            assert_eq!(out.attributes.floats["height"].len(), n);
            assert_eq!(out.attributes.ints["tag"], vec![7; n]);
            assert_eq!(out.attributes.strings["mat"], vec!["gold".to_string(); n]);
            // UV and height values agree with the nearest source surface.
            let map = ClosestSurface::new(&torus);
            for (i, p) in out.positions.iter().enumerate() {
                let hit = map.locate(*p);
                let base = hit.tri * 3;
                let tri = [
                    torus.indices[base],
                    torus.indices[base + 1],
                    torus.indices[base + 2],
                ];
                let expected_uv =
                    barycentric_vec3(&torus.attributes.vectors["uv"], tri, hit.weights);
                let got = out.attributes.vectors["uv"][i];
                assert!(
                    (got - expected_uv).length() < 1e-4,
                    "mode {} uv mismatch",
                    options.mode
                );
                let expected_h =
                    barycentric_float(&torus.attributes.floats["height"], tri, hit.weights);
                assert!((out.attributes.floats["height"][i] - expected_h).abs() < 1e-4);
            }
            // Vertex and edge groups are dropped and the fact is recorded.
            assert!(out.vertex_groups.corners.is_empty());
            assert!(out.edge_groups.edges.is_empty());
            assert!(out.detail_attributes.strings["remesh_dropped"][0].contains("vertex groups"));
        }
    }

    #[test]
    fn remesh_reports_errors_for_bad_parameters_and_missing_input() {
        let cube = box_mesh(Vec3::ONE, 1);
        let values = |params: Vec<crate::nodes::Value>| Values(params);
        let empty: [Option<&Geometry>; 1] = [None];
        crate::cook::clear_all();
        let missing = remesh(&empty, &Values::default());
        assert!(missing.is_empty());
        // Zero voxel size.
        let mut options = opt_voxel(0.0);
        assert!(
            remesh_geometry(&cube, &options)
                .unwrap_err()
                .contains("Voxel Size")
        );
        options = opt_voxel(0.0001);
        assert!(
            remesh_geometry(&box_mesh(Vec3::ONE, 1), &options)
                .unwrap_err()
                .contains("voxels"),
            "too fine a voxel size reports the grid size"
        );
        // Target below four.
        let mut options = opts(1);
        options.target_count = 3;
        assert!(
            remesh_geometry(&cube, &options)
                .unwrap_err()
                .contains("Target Count")
        );
        // Zero edge length.
        let mut options = opts(2);
        options.edge_length = 0.0;
        assert!(
            remesh_geometry(&cube, &options)
                .unwrap_err()
                .contains("Target Edge Length")
        );
        // Bad feature angle.
        let mut options = opt_voxel(0.3);
        options.feature_angle = 200.0;
        assert!(
            remesh_geometry(&cube, &options)
                .unwrap_err()
                .contains("Feature Angle")
        );
        // Empty geometry.
        let empty_geo = Geometry::new();
        assert!(
            remesh_geometry(&empty_geo, &opt_voxel(0.3))
                .unwrap_err()
                .contains("no polygon")
        );
        // Parameters are read from the node parameter list.
        assert_eq!(RemeshOptions::from_values(&Values::default()).mode, 0);
        // The `no input` path reports through the cook error channel for the
        // current node title.
        crate::cook::clear_all();
        crate::cook::begin("remesh1");
        let empty = remesh(&empty, &values(vec![]));
        crate::cook::end();
        assert!(empty.is_empty());
        assert_eq!(
            crate::cook::error_for("remesh1").as_deref(),
            Some("Remesh: input is not connected.")
        );
    }

    #[test]
    fn remesh_cooks_through_the_graph_with_all_three_modes() {
        use crate::graph::Graph;
        use crate::nodes::NodeKind;

        for (mode, param_index, value) in [
            (0usize, P_VOXEL, crate::nodes::Value::Float(0.25)),
            (1usize, P_TARGET, crate::nodes::Value::Int(60)),
            (2usize, P_EDGE, crate::nodes::Value::Float(0.28)),
        ] {
            let mut graph = Graph::new();
            let sphere = graph.add_node(NodeKind::Sphere, [0.0, 0.0]);
            let remesh_node = graph.add_node(NodeKind::Remesh, [200.0, 0.0]);
            graph.connect(sphere, remesh_node, 0);
            if let Some(node) = graph.node_mut(remesh_node) {
                node.params.0[P_MODE] = crate::nodes::Value::Enum(mode);
                node.params.0[param_index] = value;
            }
            graph.touch(remesh_node);
            graph.set_display(Some(remesh_node));
            let geometry = graph.evaluate().expect("remesh cooks");
            assert!(!geometry.is_empty());
            let info = &geometry.detail_attributes.strings["remesh_info"][0];
            assert!(info.starts_with(MODES[mode]), "mode {mode} info: {info}");
            assert_eq!(
                geometry.detail_attributes.ints["remesh_after_prims"][0],
                geometry.prim_count() as i32
            );
        }
    }

    #[test]
    fn old_remesh_scenes_migrate_the_voxel_size_parameter() {
        let scene = r#"{
            "app": "stream",
            "version": 3,
            "nodes": [
                {"title": "box1", "kind": "Box", "params": [{"Vec3": [1.0, 1.0, 1.0]}, {"Int": 1}], "pos": [0.0, 0.0]},
                {"title": "remesh1", "kind": "Remesh", "params": [{"Float": 0.3}], "pos": [180.0, 0.0]}
            ],
            "edges": [{"from": 0, "to": 1, "slot": 0}],
            "display": 1
        }"#;
        let (mut graph, _) = crate::graph::Graph::from_scene_json(scene).expect("old scene loads");
        let remesh_node = graph
            .nodes()
            .into_iter()
            .find(|id| graph.node(*id).is_some_and(|node| node.title == "remesh1"))
            .expect("remesh node");
        {
            let node = graph.node(remesh_node).unwrap();
            assert_eq!(node.kind, crate::nodes::NodeKind::Remesh);
            assert_eq!(node.params.ev(0), 0, "old scene opens in Voxel mode");
            assert!(
                (node.params.f(1) - 0.3).abs() < 1e-6,
                "voxel size moved to index 1"
            );
            assert_eq!(node.params.iv(4), 200, "new parameters get their defaults");
        }
        graph.set_display(Some(remesh_node));
        let geometry = graph.evaluate().expect("migrated scene cooks");
        assert_eq!(
            geometry.detail_attributes.strings["remesh_mode"][0],
            "Voxel"
        );
        assert!(geometry.prim_count() > 20);
    }
}
