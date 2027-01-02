//! Remesh SOP: voxel (uniform and curvature-adaptive), quadric edge collapse
//! decimation, isotropic remeshing and all-quad remeshing.
//!
//! Voxel mode rebuilds the surface from a rectilinear occupancy grid and emits
//! a shell of logical quads (closed on closed input, an open sheet following
//! the surface on open input). Adaptive mode halves the grid spacing along each
//! axis near vertices whose angle defect (curvature) is above the curvature
//! threshold. Decimate mode runs quadric error metric (Garland and Heckbert)
//! edge collapse to a target primitive count with boundary and feature-edge
//! constraints. Isotropic mode splits, collapses, flips and tangentially
//! smooths edges toward a target edge length while projecting vertices back to
//! the input surface. Quad mode runs the isotropic pass with an optional
//! curvature-adaptive edge length, then pairs triangles across smooth interior
//! edges into logical quads (unpaired triangles are split into three quads),
//! keeping hard edges and open boundaries intact.
//!
//! Symmetry on X, Y or Z remeshes one side of the symmetry plane and mirrors
//! the result so the output point set is mirrored. Point attributes (float,
//! int, vector, string, dictionary and array columns), point colours and scale,
//! UV point attributes, vertex attributes and vertex groups are transferred
//! from the nearest point (and source triangle corner) on the input surface;
//! point, primitive and detail data and primitive groups follow. Edge groups
//! and UV seam cuts cannot survive the topology change and are recorded in
//! `remesh_dropped`.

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
pub const P_HARD_PRESERVE: usize = 8;
pub const P_SYMMETRY: usize = 9;
pub const P_ADAPTIVE_DENSITY: usize = 10;
pub const P_CURVATURE_SCALE: usize = 11;

pub const MODES: &[&str] = &["Voxel", "Decimate", "Isotropic", "Quad"];
pub const SYMMETRY: &[&str] = &["Off", "X", "Y", "Z"];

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
    /// Quad mode: 1 keeps hard edges at Feature Angle, 0 ignores them so the
    /// remesh rounds creases like an organic surface.
    pub hard_preserve: f32,
    /// 0 Off, 1 X, 2 Y, 3 Z: mirror across the plane through the origin.
    pub symmetry: usize,
    /// Quad and Isotropic: shorten edges in curved regions and lengthen them on
    /// flat regions.
    pub adaptive_density: bool,
    /// How strongly Adaptive Density varies the edge length (0 disables it).
    pub curvature_scale: f32,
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
            hard_preserve: 1.0,
            symmetry: 0,
            adaptive_density: false,
            curvature_scale: 0.5,
        }
    }
}

impl RemeshOptions {
    pub fn from_values(p: &Values) -> Self {
        let defaults = Self::default();
        let float_at = |index: usize, fallback: f32| {
            if p.len() > index {
                p.f(index)
            } else {
                fallback
            }
        };
        Self {
            mode: p.ev(P_MODE).clamp(0, 3),
            voxel: p.f(P_VOXEL),
            adaptive: p.bv(P_ADAPTIVE),
            curvature: p.f(P_CURVATURE),
            target_count: p.iv(P_TARGET).max(0) as usize,
            edge_length: p.f(P_EDGE),
            iterations: p.iv(P_ITERATIONS).clamp(1, 8) as usize,
            feature_angle: float_at(P_FEATURE, defaults.feature_angle),
            hard_preserve: float_at(P_HARD_PRESERVE, defaults.hard_preserve),
            symmetry: if p.len() > P_SYMMETRY {
                p.ev(P_SYMMETRY).clamp(0, 3)
            } else {
                0
            },
            adaptive_density: p.bv(P_ADAPTIVE_DENSITY),
            curvature_scale: float_at(P_CURVATURE_SCALE, defaults.curvature_scale),
        }
    }

    /// Feature angle actually used for hard-edge tests. Hard Edge Preservation
    /// 1 keeps Feature Angle; 0 raises the threshold to 180 degrees (no hard
    /// edges); values between interpolate the angle.
    pub fn effective_feature_angle(&self) -> f32 {
        let preserve = self.hard_preserve.clamp(0.0, 1.0);
        self.feature_angle + (1.0 - preserve) * (180.0 - self.feature_angle)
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
            2 | 3 => {
                if !self.edge_length.is_finite() || self.edge_length <= 0.0 {
                    return Err("Remesh: Target Edge Length must be greater than zero.".to_string());
                }
            }
            _ => {
                return Err("Remesh: Mode must be Voxel, Decimate, Isotropic or Quad.".to_string());
            }
        }
        if !self.feature_angle.is_finite() || !(0.0..=180.0).contains(&self.feature_angle) {
            return Err("Remesh: Feature Angle must be between 0 and 180 degrees.".to_string());
        }
        if !self.hard_preserve.is_finite() || !(0.0..=1.0).contains(&self.hard_preserve) {
            return Err("Remesh: Hard Edge Preservation must be between 0 and 1.".to_string());
        }
        if !self.curvature_scale.is_finite() || self.curvature_scale < 0.0 {
            return Err("Remesh: Curvature Scale must not be negative.".to_string());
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
    let raw = if opts.symmetry != 0 && opts.mode != 0 {
        // Remesh the positive half of the symmetry plane, then mirror it.
        let axis = opts.symmetry - 1;
        let half = clip_half(source, axis)?;
        let mut half_opts = *opts;
        half_opts.symmetry = 0;
        if opts.mode == 1 {
            half_opts.target_count = (opts.target_count / 2).max(4);
        }
        let half_raw = match opts.mode {
            1 => decimate_remesh(&half, &half_opts)?,
            2 => isotropic_remesh(&half, &half_opts)?,
            3 => quad_remesh(&half, &half_opts)?,
            _ => unreachable!(),
        };
        mirror_join(half_raw, axis)
    } else {
        match opts.mode {
            0 => {
                if opts.symmetry == 0 {
                    voxel_remesh(source, opts, None)?
                } else {
                    let axis = opts.symmetry - 1;
                    let symmetric = symmetrize_geometry(source, axis)?;
                    voxel_remesh(&symmetric, opts, Some(axis))?
                }
            }
            1 => decimate_remesh(source, opts)?,
            2 => isotropic_remesh(source, opts)?,
            3 => quad_remesh(source, opts)?,
            _ => {
                return Err("Remesh: Mode must be Voxel, Decimate, Isotropic or Quad.".to_string());
            }
        }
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
    let output_angle = if opts.mode == 3 {
        opts.effective_feature_angle()
    } else {
        opts.feature_angle
    };
    let mut out = finish_geometry(source, &raw, true, output_angle);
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
    out.detail_attributes
        .ints
        .insert("remesh_quads".to_string(), vec![raw.quads.len() as i32]);
    let symmetry_name = SYMMETRY[opts.symmetry.min(SYMMETRY.len() - 1)];
    out.detail_attributes.strings.insert(
        "remesh_symmetry".to_string(),
        vec![symmetry_name.to_string()],
    );
    let mut info = format!(
        "{mode_name} · Points {} → {} · Prims {} → {}",
        source.point_count(),
        out.point_count(),
        source.prim_count(),
        out.prim_count()
    );
    if !raw.quads.is_empty() {
        info.push_str(&format!(" · Quads {}", raw.quads.len()));
    }
    if opts.symmetry != 0 {
        info.push_str(&format!(" · Symmetry {symmetry_name}"));
    }
    out.detail_attributes
        .strings
        .insert("remesh_mode".to_string(), vec![mode_name.to_string()]);
    out.detail_attributes
        .strings
        .insert("remesh_info".to_string(), vec![info]);
    out.detail_attributes.strings.insert(
        "remesh_dropped".to_string(),
        vec!["edge groups, UV seam cuts (UVs resampled across seams)".to_string()],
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
        // Sharpness of a quad edge follows the input surface crease under the
        // quad, not the coarse output dihedral: a torus stays smooth while a
        // box keeps its flat faces.
        let source_normals = if split_sharp {
            let map = ClosestSurface::new(source);
            Some(
                raw.quads
                    .iter()
                    .map(|quad| {
                        let centre = quad
                            .iter()
                            .map(|v| raw.positions[*v as usize])
                            .sum::<Vec3>()
                            / 4.0;
                        let hit = map.locate(centre);
                        let base = hit.tri * 3;
                        if base + 2 < source.indices.len() {
                            face_normal(
                                &source.positions,
                                [
                                    source.indices[base],
                                    source.indices[base + 1],
                                    source.indices[base + 2],
                                ],
                            )
                            .normalize_or(Vec3::Y)
                        } else {
                            Vec3::Y
                        }
                    })
                    .collect::<Vec<Vec3>>(),
            )
        } else {
            None
        };
        emit_quads(raw, split_sharp, feature_angle, source_normals.as_deref())
    } else {
        emit_triangles(raw, split_sharp, feature_angle)
    };
    transfer_attributes(source, &mut out, &raw_positions);
    out
}

/// Emit one logical quad per raw quad. With `split_sharp`, quads that meet at
/// a hard edge (dihedral angle above `feature_angle`) do not share output
/// points, so each side keeps its own flat normal and hard edges stay sharp.
fn emit_quads(
    raw: &RawMesh,
    split_sharp: bool,
    feature_angle: f32,
    source_normals: Option<&[Vec3]>,
) -> (Geometry, Vec<Vec3>) {
    let mut out = Geometry::new();
    if !split_sharp || raw.quads.is_empty() {
        for p in &raw.positions {
            out.add_point(*p, Vec3::Y, Vec3::ONE, 1.0);
        }
        for quad in &raw.quads {
            out.add_polygon(quad);
        }
        out.compute_normals();
        return (out, raw.positions.clone());
    }
    let quads = &raw.quads;
    let face_normals: Vec<Vec3> = quads
        .iter()
        .map(|quad| {
            let a = raw.positions[quad[0] as usize];
            let b = raw.positions[quad[1] as usize];
            let c = raw.positions[quad[2] as usize];
            let d = raw.positions[quad[3] as usize];
            (b - a).cross(c - a) + (c - a).cross(d - a)
        })
        .collect();
    let cos_f = feature_angle.to_radians().cos();
    // Edge to incident (quad, corner) pairs. Corner k is the start of the edge
    // quad[k] -> quad[(k + 1) % 4].
    let mut edge_quads: HashMap<(u32, u32), Vec<(usize, usize)>> = HashMap::new();
    for (qi, quad) in quads.iter().enumerate() {
        for k in 0..4 {
            let a = quad[k];
            let b = quad[(k + 1) % 4];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_quads.entry(key).or_default().push((qi, k));
        }
    }
    // Union-find over the 4 corners of every quad.
    let nodes = quads.len() * 4;
    let mut parent: Vec<usize> = (0..nodes).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let corner_node = |qi: usize, vertex: u32| -> Option<usize> {
        quads[qi]
            .iter()
            .position(|v| *v == vertex)
            .map(|k| qi * 4 + k)
    };
    for (&(a, b), shared) in &edge_quads {
        if shared.len() != 2 {
            continue;
        }
        let (q0, q1) = (shared[0].0, shared[1].0);
        let sharp = if let Some(source_normals) = source_normals {
            let (Some(n0), Some(n1)) = (source_normals.get(q0), source_normals.get(q1)) else {
                continue;
            };
            n0.dot(*n1) < cos_f
        } else {
            let n0 = face_normals[q0];
            let n1 = face_normals[q1];
            let lengths = n0.length() * n1.length();
            lengths <= 1e-12 || n0.dot(n1) / lengths < cos_f
        };
        if sharp {
            continue;
        }
        for vertex in [a, b] {
            if let (Some(c0), Some(c1)) = (corner_node(q0, vertex), corner_node(q1, vertex)) {
                let r0 = find(&mut parent, c0);
                let r1 = find(&mut parent, c1);
                if r0 != r1 {
                    parent[r1] = r0;
                }
            }
        }
    }
    let mut cluster_point: HashMap<usize, u32> = HashMap::new();
    let mut cluster_normal: Vec<Vec3> = Vec::new();
    let mut out_positions: Vec<Vec3> = Vec::new();
    let mut corner_point = vec![u32::MAX; nodes];
    for qi in 0..quads.len() {
        for k in 0..4 {
            let node = qi * 4 + k;
            let root = find(&mut parent, node);
            let point = *cluster_point.entry(root).or_insert_with(|| {
                let id = out_positions.len() as u32;
                out_positions.push(raw.positions[quads[qi][k] as usize]);
                cluster_normal.push(Vec3::ZERO);
                id
            });
            cluster_normal[point as usize] += face_normals[qi];
            corner_point[node] = point;
        }
    }
    for (id, position) in out_positions.iter().enumerate() {
        let normal = cluster_normal[id].normalize_or(Vec3::Y);
        out.add_point(*position, normal, Vec3::ONE, 1.0);
    }
    for qi in 0..quads.len() {
        let ring = [
            corner_point[qi * 4],
            corner_point[qi * 4 + 1],
            corner_point[qi * 4 + 2],
            corner_point[qi * 4 + 3],
        ];
        if ring.iter().all(|v| *v != u32::MAX) {
            out.add_polygon(&ring);
        }
    }
    (out, out_positions)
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
// Symmetry
// ---------------------------------------------------------------------------

fn set_component(point: Vec3, axis: usize, value: f32) -> Vec3 {
    match axis {
        0 => Vec3::new(value, point.y, point.z),
        1 => Vec3::new(point.x, value, point.z),
        _ => Vec3::new(point.x, point.y, value),
    }
}

/// Clip a convex polygon to the positive side of the symmetry plane
/// (`component >= 0`) with Sutherland-Hodgman. Points on the plane are snapped
/// to exactly zero so mirrored halves weld on the plane.
fn clip_polygon_half(points: &[Vec3], axis: usize) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = Vec::new();
    let mut push = |p: Vec3, out: &mut Vec<Vec3>| {
        if out
            .last()
            .is_none_or(|last| (*last - p).length_squared() > 1e-14)
        {
            out.push(p);
        }
    };
    let count = points.len();
    for k in 0..count {
        let a = points[k];
        let b = points[(k + 1) % count];
        let ca = component(a, axis);
        let cb = component(b, axis);
        let a_in = ca >= 0.0;
        let b_in = cb >= 0.0;
        if a_in {
            let mut p = a;
            if ca.abs() <= 1e-7 {
                p = set_component(p, axis, 0.0);
            }
            push(p, &mut out);
        }
        if a_in != b_in {
            let denom = cb - ca;
            if denom.abs() > 1e-12 {
                let t = (-ca / denom).clamp(0.0, 1.0);
                let p = set_component(a + (b - a) * t, axis, 0.0);
                push(p, &mut out);
            }
        }
    }
    if out.len() > 1 && (out[0] - out[out.len() - 1]).length_squared() <= 1e-14 {
        out.pop();
    }
    out
}

/// The half of `source` on the positive side of `axis`, clipped to the plane
/// through the origin. If nothing lies on the positive side, the negative side
/// is mirrored into the positive half instead. The result carries positions
/// and triangles only; attribute transfer still samples the full input.
fn clip_half(source: &Geometry, axis: usize) -> Result<Geometry, String> {
    let (positions, tris) = triangle_list(source)?;
    let mut out = Geometry::new();
    for tri in &tris {
        let points = [
            positions[tri[0] as usize],
            positions[tri[1] as usize],
            positions[tri[2] as usize],
        ];
        let polygon = clip_polygon_half(&points, axis);
        if polygon.len() < 3 {
            continue;
        }
        let mut ids: Vec<u32> = Vec::with_capacity(polygon.len());
        for point in &polygon {
            ids.push(out.add_point(*point, Vec3::Y, Vec3::ONE, 1.0));
        }
        for k in 1..ids.len() - 1 {
            let (a, b, c) = (ids[0], ids[k], ids[k + 1]);
            if a != b && b != c && a != c {
                out.add_tri(a, b, c);
            }
        }
    }
    if out.tri_count() == 0 {
        // The input is entirely on the negative side: mirror it so there is a
        // positive half to remesh.
        for tri in &tris {
            let mut ids = [0u32; 3];
            for k in 0..3 {
                let p = positions[tri[k] as usize];
                let mirrored = set_component(p, axis, -component(p, axis));
                ids[k] = out.add_point(mirrored, Vec3::Y, Vec3::ONE, 1.0);
            }
            out.add_tri(ids[0], ids[2], ids[1]);
        }
    }
    if out.tri_count() == 0 {
        return Err("Remesh: the input has no polygon geometry to remesh.".to_string());
    }
    Ok(out)
}

/// Mirror a half remesh across the plane and share the points on the plane.
fn mirror_join(raw: RawMesh, axis: usize) -> RawMesh {
    let epsilon = 1e-6;
    let n = raw.positions.len();
    let mut positions = raw.positions.clone();
    for p in &mut positions {
        if component(*p, axis).abs() <= epsilon {
            *p = set_component(*p, axis, 0.0);
        }
    }
    let mut mirror = vec![u32::MAX; n];
    for i in 0..n {
        let p = positions[i];
        let coord = component(p, axis);
        if coord.abs() <= epsilon {
            mirror[i] = i as u32;
        } else {
            mirror[i] = positions.len() as u32;
            positions.push(set_component(p, axis, -coord));
        }
    }
    let mut out = RawMesh {
        positions,
        tris: raw.tris.clone(),
        quads: raw.quads.clone(),
    };
    // Reflection reverses orientation, so mirrored rings are reversed.
    for tri in &raw.tris {
        out.tris.push([
            mirror[tri[2] as usize],
            mirror[tri[1] as usize],
            mirror[tri[0] as usize],
        ]);
    }
    for quad in &raw.quads {
        out.quads.push([
            mirror[quad[3] as usize],
            mirror[quad[2] as usize],
            mirror[quad[1] as usize],
            mirror[quad[0] as usize],
        ]);
    }
    out
}

/// Full symmetric surface built from the positive half and its mirror. Used by
/// Voxel mode, which samples the whole surface at once.
fn symmetrize_geometry(source: &Geometry, axis: usize) -> Result<Geometry, String> {
    let half = clip_half(source, axis)?;
    let raw = RawMesh {
        positions: half.positions.clone(),
        tris: half
            .indices
            .chunks_exact(3)
            .map(|tri| [tri[0], tri[1], tri[2]])
            .collect(),
        quads: Vec::new(),
    };
    let joined = mirror_join(raw, axis);
    let mut out = Geometry::with_capacity(joined.positions.len(), joined.tris.len());
    for p in &joined.positions {
        out.add_point(*p, Vec3::Y, Vec3::ONE, 1.0);
    }
    for tri in &joined.tris {
        out.add_tri(tri[0], tri[1], tri[2]);
    }
    Ok(out)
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

/// True when the triangle soup has an edge with only one adjacent triangle.
fn has_open_boundary(tris: &[[u32; 3]]) -> bool {
    let mut counts: HashMap<(u32, u32), u32> = HashMap::new();
    for tri in tris {
        for k in 0..3 {
            let a = tri[k];
            let b = tri[(k + 1) % 3];
            if a == b {
                continue;
            }
            *counts
                .entry(if a < b { (a, b) } else { (b, a) })
                .or_default() += 1;
        }
    }
    counts.values().any(|count| *count == 1)
}

fn push_voxel_face(
    raw: &mut RawMesh,
    corners: &mut HashMap<[usize; 3], u32>,
    xs: &[f32],
    ys: &[f32],
    zs: &[f32],
    i: usize,
    j: usize,
    k: usize,
    face: usize,
) {
    let (direction, offsets) = &FACES[face];
    let mut quad = [0u32; 4];
    for (slot, offset) in offsets.iter().enumerate() {
        let corner = [
            (i as i32 + offset[0]) as usize,
            (j as i32 + offset[1]) as usize,
            (k as i32 + offset[2]) as usize,
        ];
        quad[slot] = *corners.entry(corner).or_insert_with(|| {
            let index = raw.positions.len() as u32;
            raw.positions
                .push(Vec3::new(xs[corner[0]], ys[corner[1]], zs[corner[2]]));
            index
        });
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

fn voxel_remesh(
    source: &Geometry,
    opts: &RemeshOptions,
    symmetric_axis: Option<usize>,
) -> Result<RawMesh, String> {
    let (positions, tris) = welded_mesh(source)?;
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
    let mut vox = [opts.voxel.max(1e-4); 3];
    let mut dims = [0usize; 3];
    for axis in 0..3 {
        if symmetric_axis == Some(axis) {
            // Symmetric extent around the origin with an even cell count so
            // the grid and the voxel shell are exact mirrors.
            let extent_abs = min[axis].abs().max(max[axis].abs()).max(1e-4);
            let extent = extent_abs * 2.0;
            let mut cells = (extent / opts.voxel.max(1e-4)).ceil().max(2.0) as usize;
            if cells % 2 == 1 {
                cells += 1;
            }
            vox[axis] = extent / cells as f32;
            min[axis] = -extent_abs;
            max[axis] = extent_abs;
            dims[axis] = cells;
        } else {
            let size = (max[axis] - min[axis]).max(1e-6);
            dims[axis] = (size / vox[axis]).ceil().max(1.0) as usize;
        }
    }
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
            let ix = (((p.x - min.x) / vox[0]).floor().max(0.0) as usize).min(dims[0] - 1);
            let iy = (((p.y - min.y) / vox[1]).floor().max(0.0) as usize).min(dims[1] - 1);
            let iz = (((p.z - min.z) / vox[2]).floor().max(0.0) as usize).min(dims[2] - 1);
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
    let xs = grid_coords(min.x, dims[0], vox[0], &sub_x);
    let ys = grid_coords(min.y, dims[1], vox[1], &sub_y);
    let zs = grid_coords(min.z, dims[2], vox[2], &sub_z);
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
    // An open input gets a single-layer sheet that follows the surface (one
    // face per occupied cell along the dominant surface normal) so the open
    // boundary survives instead of becoming a closed slab. Closed input keeps
    // the closed shell of cells around the occupied band.
    let open = has_open_boundary(&tris);
    let mut cell_normals = if open {
        let mut normals = vec![Vec3::ZERO; gx * gy * gz];
        for tri in &tris {
            let a = positions[tri[0] as usize];
            let b = positions[tri[1] as usize];
            let c = positions[tri[2] as usize];
            let normal = (b - a).cross(c - a);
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
                        if !occupied[index] {
                            continue;
                        }
                        let bmin = Vec3::new(xs[i], ys[j], zs[k]);
                        let bmax = Vec3::new(xs[i + 1], ys[j + 1], zs[k + 1]);
                        if tri_box_overlap(a, b, c, bmin, bmax) {
                            normals[index] += normal;
                        }
                    }
                }
            }
        }
        normals
    } else {
        Vec::new()
    };
    let mut raw = RawMesh {
        positions: Vec::new(),
        tris: Vec::new(),
        quads: Vec::new(),
    };
    let mut corners: HashMap<[usize; 3], u32> = HashMap::new();
    for k in 0..gz {
        for j in 0..gy {
            for i in 0..gx {
                let index = cell(i, j, k);
                if !occupied[index] {
                    continue;
                }
                if open {
                    let normal = cell_normals[index];
                    let abs = normal.abs();
                    let axis = if abs.x >= abs.y && abs.x >= abs.z {
                        0
                    } else if abs.y >= abs.z {
                        1
                    } else {
                        2
                    };
                    let positive = component(normal, axis) >= 0.0;
                    let face = axis * 2 + usize::from(!positive);
                    let (direction, _) = &FACES[face];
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
                    if !filled {
                        push_voxel_face(&mut raw, &mut corners, &xs, &ys, &zs, i, j, k, face);
                    }
                    continue;
                }
                for face in 0..FACES.len() {
                    let (direction, _) = &FACES[face];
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
                    push_voxel_face(&mut raw, &mut corners, &xs, &ys, &zs, i, j, k, face);
                }
            }
        }
    }
    cell_normals.clear();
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

    // Vertex attributes and vertex groups: every output triangle corner takes
    // its value from the nearest source triangle corner (the corner with the
    // largest barycentric weight of the point's closest surface hit), so both
    // survive the topology change.
    let out_corners = out.indices.len();
    let source_corners = source.indices.len();
    if out_corners > 0 && source_corners > 0 {
        let mut corner_source: Vec<usize> = Vec::with_capacity(out_corners);
        for &point in &out.indices {
            let p = (point as usize).min(hits.len().saturating_sub(1));
            let hit = &hits[p];
            let weights = hit.weights;
            let mut dominant = 0;
            for k in 1..3 {
                if weights[k] > weights[dominant] {
                    dominant = k;
                }
            }
            let base = hit.tri * 3;
            corner_source.push((base + dominant).min(source_corners - 1));
        }
        for (name, column) in &source.vertex_attributes.floats {
            if column.len() != source_corners {
                continue;
            }
            out.vertex_attributes.floats.insert(
                name.clone(),
                corner_source
                    .iter()
                    .map(|c| column.get(*c).copied().unwrap_or(0.0))
                    .collect(),
            );
        }
        for (name, column) in &source.vertex_attributes.ints {
            if column.len() != source_corners {
                continue;
            }
            out.vertex_attributes.ints.insert(
                name.clone(),
                corner_source
                    .iter()
                    .map(|c| column.get(*c).copied().unwrap_or(0))
                    .collect(),
            );
        }
        for (name, column) in &source.vertex_attributes.vectors {
            if column.len() != source_corners {
                continue;
            }
            out.vertex_attributes.vectors.insert(
                name.clone(),
                corner_source
                    .iter()
                    .map(|c| column.get(*c).copied().unwrap_or(Vec3::ZERO))
                    .collect(),
            );
        }
        for (name, column) in &source.vertex_attributes.strings {
            if column.len() != source_corners {
                continue;
            }
            out.vertex_attributes.strings.insert(
                name.clone(),
                corner_source
                    .iter()
                    .map(|c| column.get(*c).cloned().unwrap_or_default())
                    .collect(),
            );
        }
        for (name, column) in &source.vertex_attributes.dicts {
            if column.len() != source_corners {
                continue;
            }
            out.vertex_attributes.dicts.insert(
                name.clone(),
                corner_source
                    .iter()
                    .map(|c| column.get(*c).cloned().unwrap_or_default())
                    .collect(),
            );
        }
        for (name, column) in &source.vertex_attributes.arrays {
            if column.len() != source_corners {
                continue;
            }
            out.vertex_attributes.arrays.insert(
                name.clone(),
                corner_source
                    .iter()
                    .map(|c| column.get(*c).cloned().unwrap_or_default())
                    .collect(),
            );
        }
        for (name, column) in &source.vertex_attributes.vector_arrays {
            if column.len() != source_corners {
                continue;
            }
            out.vertex_attributes.vector_arrays.insert(
                name.clone(),
                corner_source
                    .iter()
                    .map(|c| column.get(*c).cloned().unwrap_or_default())
                    .collect(),
            );
        }
        for (name, column) in &source.vertex_attributes.string_arrays {
            if column.len() != source_corners {
                continue;
            }
            out.vertex_attributes.string_arrays.insert(
                name.clone(),
                corner_source
                    .iter()
                    .map(|c| column.get(*c).cloned().unwrap_or_default())
                    .collect(),
            );
        }
        out.vertex_attributes.meta = source.vertex_attributes.meta.clone();
        for (name, members) in &source.vertex_groups.corners {
            let set: HashSet<u32> = members.iter().copied().collect();
            let kept: Vec<u32> = corner_source
                .iter()
                .enumerate()
                .filter(|(_, corner)| set.contains(&(**corner as u32)))
                .map(|(index, _)| index as u32)
                .collect();
            if !kept.is_empty() {
                out.vertex_groups.corners.insert(name.clone(), kept);
            }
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

/// Curvature-adaptive target edge length sampled from the input surface.
/// Curvature is estimated per source vertex as the largest angle between
/// neighbouring vertex normals divided by the edge length (zero on flat
/// regions, about 1/R on a sphere of radius R). Flat regions get longer
/// edges than curved ones, so curved detail keeps more polygons.
struct CurvatureDensity<'a> {
    map: ClosestSurface<'a>,
    curvature: Vec<f32>,
    base: f32,
    strength: f32,
}

impl<'a> CurvatureDensity<'a> {
    fn new(source: &'a Geometry, base: f32, strength: f32) -> Self {
        Self {
            map: ClosestSurface::new(source),
            curvature: source_curvature(source),
            base,
            strength: strength.max(0.0),
        }
    }

    fn target(&self, point: Vec3) -> f32 {
        if self.strength <= 0.0 {
            return self.base;
        }
        let hit = self.map.locate(point);
        let base = hit.tri * 3;
        let source = self.map.source;
        let Some(tri) = source.indices.get(base..base + 3) else {
            return self.base;
        };
        let tri = [tri[0], tri[1], tri[2]];
        let k = barycentric_float(&self.curvature, tri, hit.weights).max(0.0);
        let normalized = (k * self.base * 2.0).clamp(0.0, 1.0);
        // Flat regions lengthen by (1 + strength); high curvature shortens down
        // to (1 + strength) / (1 + 3 strength).
        let scale = (1.0 + self.strength) / (1.0 + 3.0 * self.strength * normalized);
        (self.base * scale).max(self.base * 0.05)
    }
}

fn source_curvature(source: &Geometry) -> Vec<f32> {
    let count = source.point_count();
    let mut out = vec![0.0f32; count];
    let Ok((positions, tris)) = welded_mesh(source) else {
        return out;
    };
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for tri in &tris {
        let n = face_normal(&positions, *tri);
        for &v in tri {
            normals[v as usize] += n;
        }
    }
    for n in &mut normals {
        *n = n.normalize_or_zero();
    }
    let mut curvature = vec![0.0f32; positions.len()];
    let mut seen: HashSet<(u32, u32)> = HashSet::new();
    for tri in &tris {
        for k in 0..3 {
            let a = tri[k];
            let b = tri[(k + 1) % 3];
            let key = if a < b { (a, b) } else { (b, a) };
            if !seen.insert(key) {
                continue;
            }
            let length = (positions[key.1 as usize] - positions[key.0 as usize]).length();
            if length <= 1e-7 {
                continue;
            }
            let angle = normals[key.0 as usize]
                .dot(normals[key.1 as usize])
                .clamp(-1.0, 1.0)
                .acos();
            let value = (angle / length).min(1e6);
            curvature[key.0 as usize] = curvature[key.0 as usize].max(value);
            curvature[key.1 as usize] = curvature[key.1 as usize].max(value);
        }
    }
    let key = |p: Vec3| -> (i64, i64, i64) {
        (
            (p.x * 1e5).round() as i64,
            (p.y * 1e5).round() as i64,
            (p.z * 1e5).round() as i64,
        )
    };
    let mut lookup: HashMap<(i64, i64, i64), f32> = HashMap::with_capacity(positions.len());
    for (index, position) in positions.iter().enumerate() {
        lookup.insert(key(*position), curvature[index]);
    }
    for (index, position) in source.positions.iter().enumerate() {
        if let Some(value) = lookup.get(&key(*position)) {
            out[index] = *value;
        }
    }
    out
}

fn isotropic_remesh(source: &Geometry, opts: &RemeshOptions) -> Result<RawMesh, String> {
    let (positions, tris) = welded_mesh(source)?;
    let mut mesh = TriMesh::from_mesh(positions, tris);
    let length = opts.edge_length;
    if length <= 0.0 || !length.is_finite() {
        return Err("Remesh: Target Edge Length must be greater than zero.".to_string());
    }
    let cos_f = opts.feature_angle.to_radians().cos();
    let map = ClosestSurface::new(source);
    let density = if opts.adaptive_density && opts.curvature_scale > 0.0 {
        Some(CurvatureDensity::new(source, length, opts.curvature_scale))
    } else {
        None
    };
    for _ in 0..opts.iterations.max(1) {
        split_long_edges(&mut mesh, length, density.as_ref())?;
        collapse_short_edges(&mut mesh, length, cos_f, density.as_ref());
        flip_edges(&mut mesh, cos_f);
        smooth_vertices(&mut mesh, &map, cos_f);
    }
    Ok(mesh.to_raw())
}

fn split_long_edges(
    mesh: &mut TriMesh,
    length: f32,
    density: Option<&CurvatureDensity>,
) -> Result<(), String> {
    let edges = mesh.unique_edges();
    for (a, b) in edges {
        if !mesh.vert_alive[a as usize] || !mesh.vert_alive[b as usize] {
            continue;
        }
        let mid = (mesh.pos[a as usize] + mesh.pos[b as usize]) * 0.5;
        let target = density.map_or(length, |field| field.target(mid));
        if (mesh.pos[a as usize] - mesh.pos[b as usize]).length() <= target * 4.0 / 3.0 {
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

fn collapse_short_edges(
    mesh: &mut TriMesh,
    length: f32,
    cos_f: f32,
    density: Option<&CurvatureDensity>,
) {
    let max_length = length * (1.0 + density.map_or(0.0, |field| field.strength));
    let max_threshold = max_length * 4.0 / 5.0;
    let mut edges: Vec<(f32, u32, u32)> = mesh
        .unique_edges()
        .into_iter()
        .map(|(a, b)| ((mesh.pos[a as usize] - mesh.pos[b as usize]).length(), a, b))
        .filter(|(len, _, _)| *len < max_threshold)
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
        let mid = (mesh.pos[a as usize] + mesh.pos[b as usize]) * 0.5;
        let target = density.map_or(length, |field| field.target(mid));
        if (mesh.pos[a as usize] - mesh.pos[b as usize]).length() >= target * 4.0 / 5.0 {
            continue;
        }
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

// ---------------------------------------------------------------------------
// Quad remeshing
// ---------------------------------------------------------------------------

/// All-quad remesh: run the isotropic split / collapse / flip / smooth passes
/// toward the target edge length (optionally curvature-adaptive), then pair
/// adjacent triangles across smooth interior edges into quads. Hard edges and
/// open boundaries are never paired across so they stay on quad boundaries;
/// triangles that cannot be paired are split into three quads so the output is
/// all quads.
fn quad_remesh(source: &Geometry, opts: &RemeshOptions) -> Result<RawMesh, String> {
    let (positions, tris) = welded_mesh(source)?;
    let mut mesh = TriMesh::from_mesh(positions, tris);
    let length = opts.edge_length;
    if length <= 0.0 || !length.is_finite() {
        return Err("Remesh: Target Edge Length must be greater than zero.".to_string());
    }
    let cos_f = opts.effective_feature_angle().to_radians().cos();
    let map = ClosestSurface::new(source);
    let density = if opts.adaptive_density && opts.curvature_scale > 0.0 {
        Some(CurvatureDensity::new(source, length, opts.curvature_scale))
    } else {
        None
    };
    for _ in 0..opts.iterations.max(1) {
        split_long_edges(&mut mesh, length, density.as_ref())?;
        collapse_short_edges(&mut mesh, length, cos_f, density.as_ref());
        flip_edges(&mut mesh, cos_f);
        smooth_vertices(&mut mesh, &map, cos_f);
    }
    remove_degenerate_triangles(&mut mesh, cos_f);
    let raw = mesh.to_raw();
    // Classify every triangle by the input face under it so hard edges of the
    // input (at Feature Angle) stay quad boundaries while smooth organic
    // surfaces pair across their curvature.
    let source_normals: Vec<Vec3> = raw
        .tris
        .iter()
        .map(|tri| {
            let centre = (raw.positions[tri[0] as usize]
                + raw.positions[tri[1] as usize]
                + raw.positions[tri[2] as usize])
                / 3.0;
            let hit = map.locate(centre);
            let base = hit.tri * 3;
            if base + 2 < source.indices.len() {
                face_normal(
                    &source.positions,
                    [
                        source.indices[base],
                        source.indices[base + 1],
                        source.indices[base + 2],
                    ],
                )
                .normalize_or(Vec3::Y)
            } else {
                Vec3::Y
            }
        })
        .collect();
    Ok(pair_triangles_into_quads(raw, cos_f, &source_normals))
}

/// Pair triangles into quads. Candidate pairs are smooth interior edges scored
/// by how square and flat the resulting quad is; a greedy pass is followed by
/// augmenting paths for unmatched triangles. Leftover triangles are split into
/// three quads (corner, edge midpoints and centroid) so every output face has
/// four corners.
/// Collapse zero-area triangles and coincident edges left by smoothing so the
/// quad pairing never builds a quad with repeated corners. A collapse that
/// would open the mesh or flip a face is skipped.
fn remove_degenerate_triangles(mesh: &mut TriMesh, cos_f: f32) -> usize {
    let mut removed = 0usize;
    for _ in 0..64 {
        let mut collapse: Option<(u32, u32, Vec3)> = None;
        'scan: for t in 0..mesh.tris.len() {
            let Some(tri) = mesh.tris[t] else { continue };
            let [a, b, c] = tri;
            let pa = mesh.pos[a as usize];
            let pb = mesh.pos[b as usize];
            let pc = mesh.pos[c as usize];
            let coincident = pa.distance_squared(pb) < 1e-12
                || pb.distance_squared(pc) < 1e-12
                || pc.distance_squared(pa) < 1e-12;
            let area = face_normal(&mesh.pos, tri).length_squared();
            if !coincident && area > 1e-12 {
                continue;
            }
            let edges = [(a, b), (b, c), (c, a)];
            let mut order: Vec<(f32, u32, u32)> = edges
                .iter()
                .map(|&(u, v)| {
                    (
                        mesh.pos[u as usize].distance_squared(mesh.pos[v as usize]),
                        u,
                        v,
                    )
                })
                .collect();
            order.sort_by(|x, y| x.0.total_cmp(&y.0));
            for (_, u, v) in order {
                if !mesh.can_collapse(u, v) {
                    continue;
                }
                // Collapse to the shorter vertex; coincident vertices share it.
                let (keep, remove) = if mesh.vertex_kind(u, cos_f) == VertexKind::Corner
                    && mesh.vertex_kind(v, cos_f) != VertexKind::Corner
                {
                    (u, v)
                } else if mesh.vertex_kind(v, cos_f) == VertexKind::Corner
                    && mesh.vertex_kind(u, cos_f) != VertexKind::Corner
                {
                    (v, u)
                } else {
                    (u, v)
                };
                collapse = Some((keep, remove, mesh.pos[keep as usize]));
                break 'scan;
            }
        }
        let Some((keep, remove, position)) = collapse else {
            break;
        };
        if mesh.collapse(keep, remove, position) {
            removed += 1;
        } else {
            break;
        }
    }
    removed
}

fn pair_triangles_into_quads(mut raw: RawMesh, cos_f: f32, source_normals: &[Vec3]) -> RawMesh {
    let tris = std::mem::take(&mut raw.tris);
    if tris.is_empty() {
        return raw;
    }
    let mut edge_tris: HashMap<(u32, u32), Vec<(usize, usize)>> = HashMap::new();
    for (ti, tri) in tris.iter().enumerate() {
        for k in 0..3 {
            let a = tri[k];
            let b = tri[(k + 1) % 3];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_tris.entry(key).or_default().push((ti, k));
        }
    }
    struct Candidate {
        score: f32,
        ti: usize,
        tj: usize,
        ring: [u32; 4],
    }
    let mut candidates: Vec<Candidate> = Vec::new();
    for shared in edge_tris.values() {
        if shared.len() != 2 {
            continue;
        }
        let (ti, ki) = shared[0];
        let (tj, _) = shared[1];
        if ti == tj {
            continue;
        }
        let ni = source_normals.get(ti).copied().unwrap_or(Vec3::Y);
        let nj = source_normals.get(tj).copied().unwrap_or(Vec3::Y);
        let align = ni.dot(nj).clamp(-1.0, 1.0);
        // Input hard edges (at Feature Angle) are never crossed: a box face
        // stays flat. Leftover triangles split into three quads inside the
        // face instead.
        let hard = align < cos_f;
        if hard {
            continue;
        }
        let tri_i = tris[ti];
        let tri_j = tris[tj];
        // Orient tri_i as a->b->c and tri_j as b->a->d.
        let a = tri_i[ki];
        let b = tri_i[(ki + 1) % 3];
        let c = tri_i[(ki + 2) % 3];
        let mut third = None;
        for &vertex in &tri_j {
            if vertex != a && vertex != b {
                third = Some(vertex);
                break;
            }
        }
        let Some(d) = third else { continue };
        if d == c {
            continue;
        }
        let pos = &raw.positions;
        let shared_len = (pos[a as usize] - pos[b as usize]).length();
        let other_len = (pos[c as usize] - pos[d as usize]).length();
        let ratio = shared_len.min(other_len) / shared_len.max(other_len).max(1e-9);
        let sides = [
            (pos[b as usize] - pos[c as usize]).length(),
            (pos[c as usize] - pos[a as usize]).length(),
            (pos[a as usize] - pos[d as usize]).length(),
            (pos[d as usize] - pos[b as usize]).length(),
        ];
        let mean = (sides.iter().sum::<f32>() / 4.0).max(1e-9);
        let deviation = sides.iter().map(|s| (s - mean).abs()).sum::<f32>() / (4.0 * mean);
        let shape = (1.0 - deviation.clamp(0.0, 1.0)).max(0.0);
        let score = (0.5 + 0.5 * align) * ratio.max(0.0) * shape + 1e-4;
        candidates.push(Candidate {
            score,
            ti,
            tj,
            ring: [b, c, a, d],
        });
    }
    candidates.sort_by(|x, y| {
        y.score
            .total_cmp(&x.score)
            .then_with(|| x.ti.cmp(&y.ti))
            .then_with(|| x.tj.cmp(&y.tj))
    });
    let count = tris.len();
    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); count];
    for candidate in &candidates {
        adjacency[candidate.ti].push(candidate.tj);
        adjacency[candidate.tj].push(candidate.ti);
    }
    for neighbours in &mut adjacency {
        neighbours.sort_unstable();
        neighbours.dedup();
    }
    let mut mate: Vec<Option<usize>> = vec![None; count];
    // Greedy pass in quality order.
    for candidate in &candidates {
        if mate[candidate.ti].is_none() && mate[candidate.tj].is_none() {
            mate[candidate.ti] = Some(candidate.tj);
            mate[candidate.tj] = Some(candidate.ti);
        }
    }
    // Augmenting paths with Edmonds blossom contraction enlarge the matching
    // on unmatched triangles, so closed organic meshes match perfectly even
    // around odd-valence vertices. The number of roots tried is capped; any
    // triangle still unmatched falls back to the three-quad split below.
    let mut match_of: Vec<i32> = mate.iter().map(|m| m.map_or(-1, |v| v as i32)).collect();
    let mut base: Vec<usize> = (0..count).collect();
    let mut parent: Vec<i32> = vec![-1; count];
    let mut used = vec![false; count];
    let mut blossom = vec![false; count];
    let mut seen_path = vec![false; count];
    fn lca(
        a_in: usize,
        b_in: usize,
        base: &[usize],
        parent: &[i32],
        match_of: &[i32],
        seen_path: &mut [bool],
    ) -> usize {
        seen_path.fill(false);
        let mut a = a_in;
        loop {
            a = base[a];
            seen_path[a] = true;
            if match_of[a] < 0 {
                break;
            }
            let m = match_of[a] as usize;
            if parent[m] < 0 {
                break;
            }
            a = parent[m] as usize;
        }
        let mut b = b_in;
        loop {
            b = base[b];
            if seen_path[b] {
                return b;
            }
            let m = match_of[b];
            if m < 0 {
                return b;
            }
            let next = parent[m as usize];
            if next < 0 {
                return b;
            }
            b = next as usize;
        }
    }
    fn mark_path(
        v_in: usize,
        blossom_base: usize,
        children_in: usize,
        base: &mut [usize],
        blossom: &mut [bool],
        parent: &mut [i32],
        match_of: &[i32],
    ) {
        let mut v = v_in;
        let mut children = children_in;
        while base[v] != blossom_base {
            let m = match_of[v];
            if m < 0 {
                break;
            }
            let m = m as usize;
            blossom[base[v]] = true;
            blossom[base[m]] = true;
            parent[v] = children as i32;
            children = m;
            match match_of[m] {
                _ if parent[m] < 0 => break,
                _ => v = parent[m] as usize,
            }
        }
    }
    fn augment(
        root: usize,
        adjacency: &[Vec<usize>],
        match_of: &mut [i32],
        base: &mut [usize],
        parent: &mut [i32],
        used: &mut [bool],
        blossom: &mut [bool],
        seen_path: &mut [bool],
    ) -> bool {
        used.fill(false);
        parent.fill(-1);
        for (i, slot) in base.iter_mut().enumerate() {
            *slot = i;
        }
        used[root] = true;
        let mut queue = std::collections::VecDeque::new();
        queue.push_back(root);
        while let Some(v) = queue.pop_front() {
            for &to in &adjacency[v] {
                if base[v] == base[to] || match_of[v] == to as i32 {
                    continue;
                }
                if to == root || (match_of[to] >= 0 && parent[match_of[to] as usize] >= 0) {
                    let cur_base = lca(v, to, base, parent, match_of, seen_path);
                    blossom.fill(false);
                    mark_path(v, cur_base, to, base, blossom, parent, match_of);
                    mark_path(to, cur_base, v, base, blossom, parent, match_of);
                    for i in 0..base.len() {
                        if blossom[base[i]] {
                            base[i] = cur_base;
                            if !used[i] {
                                used[i] = true;
                                queue.push_back(i);
                            }
                        }
                    }
                } else if parent[to] < 0 {
                    parent[to] = v as i32;
                    if match_of[to] < 0 {
                        // Flip the alternating path from `to` back to root.
                        let mut cur = to;
                        loop {
                            let pv = parent[cur];
                            if pv < 0 {
                                break;
                            }
                            let pv = pv as usize;
                            let next = match_of[pv];
                            match_of[cur] = pv as i32;
                            match_of[pv] = cur as i32;
                            if next < 0 {
                                break;
                            }
                            cur = next as usize;
                        }
                        return true;
                    } else {
                        let partner = match_of[to] as usize;
                        used[partner] = true;
                        queue.push_back(partner);
                    }
                }
            }
        }
        false
    }
    let mut roots_tried = 0usize;
    let cap = if count > 20_000 { 256 } else { count };
    loop {
        let mut progress = false;
        for t in 0..count {
            if match_of[t] >= 0 || roots_tried >= cap {
                continue;
            }
            roots_tried += 1;
            if augment(
                t,
                &adjacency,
                &mut match_of,
                &mut base,
                &mut parent,
                &mut used,
                &mut blossom,
                &mut seen_path,
            ) {
                progress = true;
            }
        }
        if !progress || roots_tried >= cap {
            break;
        }
    }
    for t in 0..count {
        mate[t] = (match_of[t] >= 0).then_some(match_of[t] as usize);
    }
    let mut ring_of: HashMap<(usize, usize), [u32; 4]> = HashMap::new();
    for candidate in &candidates {
        let key = if candidate.ti < candidate.tj {
            (candidate.ti, candidate.tj)
        } else {
            (candidate.tj, candidate.ti)
        };
        ring_of.entry(key).or_insert(candidate.ring);
    }
    let mut quads: Vec<[u32; 4]> = Vec::with_capacity(count / 2);
    let mut handled = vec![false; count];
    for t in 0..count {
        if handled[t] {
            continue;
        }
        if let Some(m) = mate[t] {
            handled[t] = true;
            handled[m] = true;
            let key = if t < m { (t, m) } else { (m, t) };
            if let Some(ring) = ring_of.get(&key) {
                quads.push(*ring);
            }
        }
    }
    // Unpaired triangles become three quads each (Catmull-Clark split).
    for (ti, tri) in tris.iter().enumerate() {
        if handled[ti] {
            continue;
        }
        let a = tri[0];
        let b = tri[1];
        let c = tri[2];
        let pa = raw.positions[a as usize];
        let pb = raw.positions[b as usize];
        let pc = raw.positions[c as usize];
        let mab = raw.positions.len() as u32;
        raw.positions.push((pa + pb) * 0.5);
        let mbc = raw.positions.len() as u32;
        raw.positions.push((pb + pc) * 0.5);
        let mca = raw.positions.len() as u32;
        raw.positions.push((pc + pa) * 0.5);
        let center = raw.positions.len() as u32;
        raw.positions.push((pa + pb + pc) / 3.0);
        quads.push([a, mab, center, mca]);
        quads.push([b, mbc, center, mab]);
        quads.push([c, mca, center, mbc]);
    }
    raw.quads = quads;
    raw.tris = Vec::new();
    raw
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

    /// Edge lengths of the logical polygons (a quad contributes four sides, not
    /// its render diagonals).
    fn polygon_edge_lengths(geo: &Geometry) -> Vec<f32> {
        let mut lengths = Vec::new();
        for polygon in geo.logical_polygons() {
            for k in 0..polygon.len() {
                let a = geo.positions[polygon[k] as usize];
                let b = geo.positions[polygon[(k + 1) % polygon.len()] as usize];
                lengths.push((a - b).length());
            }
        }
        lengths
    }

    /// Mean polygon edge length whose midpoint passes `filter`.
    fn mean_edge_where(geo: &Geometry, filter: impl Fn(Vec3) -> bool) -> (f32, usize) {
        let mut sum = 0.0f32;
        let mut count = 0usize;
        for polygon in geo.logical_polygons() {
            for k in 0..polygon.len() {
                let a = geo.positions[polygon[k] as usize];
                let b = geo.positions[polygon[(k + 1) % polygon.len()] as usize];
                if filter((a + b) * 0.5) {
                    sum += (a - b).length();
                    count += 1;
                }
            }
        }
        (sum / count.max(1) as f32, count)
    }

    fn assert_mirrored(points: &[Vec3], axis: usize) {
        for p in points {
            let mirror = set_component(*p, axis, -component(*p, axis));
            assert!(
                points.iter().any(|q| (*q - mirror).length() < 1e-4),
                "point {p:?} has no mirror on axis {axis}"
            );
        }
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
    fn remesh_transfers_uvs_point_vertex_attributes_and_groups_in_all_modes() {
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
        // Vertex attribute and vertex group on the source triangle corners.
        let corners = torus.indices.len();
        let corner_tag: Vec<f32> = (0..corners)
            .map(|c| torus.positions[torus.indices[c] as usize].y)
            .collect();
        torus
            .vertex_attributes
            .floats
            .insert("corner_y".to_string(), corner_tag);
        let tip: Vec<u32> = (0..corners)
            .filter(|c| torus.positions[torus.indices[*c] as usize].y > 0.2)
            .map(|c| c as u32)
            .collect();
        assert!(!tip.is_empty());
        torus.vertex_groups.corners.insert("tip".to_string(), tip);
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
            RemeshOptions {
                mode: 3,
                edge_length: 0.24,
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
            // Vertex attributes and vertex groups follow the nearest source
            // triangle corner, so they survive every mode.
            let out_corners = out.indices.len();
            assert!(out_corners > 0);
            let corner_y = &out.vertex_attributes.floats["corner_y"];
            assert_eq!(corner_y.len(), out_corners, "mode {}", options.mode);
            assert!(
                out.vertex_groups
                    .corners
                    .get("tip")
                    .is_some_and(|m| !m.is_empty()),
                "mode {} transferred the vertex group",
                options.mode
            );
            for &corner in &out.vertex_groups.corners["tip"] {
                let point = out.indices[corner as usize] as usize;
                assert!(out.positions[point].y > 0.1, "tip members stay on top");
                assert!(
                    corner_y[corner as usize] > 0.1,
                    "corner attribute follows the group"
                );
            }
            // Edge groups cannot survive the new topology; the dropped stamp
            // says so and keeps UV seam resampling explicit.
            assert!(out.edge_groups.edges.is_empty());
            let dropped = &out.detail_attributes.strings["remesh_dropped"][0];
            assert!(dropped.contains("edge groups"), "dropped: {dropped}");
            assert!(dropped.contains("UV seam"), "dropped: {dropped}");
        }
    }

    #[test]
    fn quad_mode_builds_an_all_quad_mesh_on_organic_shapes() {
        for source in [sphere_mesh(1.0, 24), torus_mesh(0.9, 0.4, 28, 14)] {
            let out = remesh_geometry(
                &source,
                &RemeshOptions {
                    mode: 3,
                    edge_length: 0.3,
                    iterations: 3,
                    ..RemeshOptions::default()
                },
            )
            .expect("quad remesh");
            let polygons = out.logical_polygons();
            assert!(polygons.len() > 30, "quad polygons {}", polygons.len());
            assert!(
                polygons.iter().all(|polygon| polygon.len() == 4),
                "every output face is a quad"
            );
            let lengths = polygon_edge_lengths(&out);
            let mean = lengths.iter().sum::<f32>() / lengths.len() as f32;
            assert!(
                (mean - 0.3).abs() < 0.09,
                "mean quad edge {mean} near target 0.3"
            );
            let info = out.detail_attributes.strings["remesh_info"][0].clone();
            assert!(info.starts_with("Quad · Points"), "info: {info}");
            assert!(info.contains(" · Quads "), "info: {info}");
            assert_eq!(
                out.detail_attributes.ints["remesh_quads"][0] as usize,
                polygons.len()
            );
            assert_eq!(
                out.detail_attributes.ints["remesh_before_prims"][0],
                source.prim_count() as i32
            );
            assert_eq!(
                out.detail_attributes.ints["remesh_after_prims"][0],
                out.prim_count() as i32
            );
            assert_eq!(
                out.detail_attributes.ints["remesh_before_points"][0],
                source.point_count() as i32
            );
            assert_eq!(
                out.detail_attributes.ints["remesh_after_points"][0],
                out.point_count() as i32
            );
            assert!(
                edges_shared_twice(&out),
                "smooth organic quad output stays closed"
            );
        }
    }

    #[test]
    fn quad_box_keeps_sharp_corners_and_hard_preservation_controls_them() {
        let cube = box_mesh(Vec3::ONE, 1);
        let kept = remesh_geometry(
            &cube,
            &RemeshOptions {
                mode: 3,
                edge_length: 0.25,
                iterations: 3,
                hard_preserve: 1.0,
                ..RemeshOptions::default()
            },
        )
        .expect("quad box");
        let polygons = kept.logical_polygons();
        assert!(polygons.len() >= 12, "box quads {}", polygons.len());
        assert!(polygons.iter().all(|polygon| polygon.len() == 4));
        let bounds = kept.bounds();
        assert!(
            (bounds.min - Vec3::splat(-0.5)).length() < 1e-3,
            "min corner {:?}",
            bounds.min
        );
        assert!(
            (bounds.max - Vec3::splat(0.5)).length() < 1e-3,
            "max corner {:?}",
            bounds.max
        );
        // All eight corners survive as output points.
        for sx in [-0.5f32, 0.5] {
            for sy in [-0.5f32, 0.5] {
                for sz in [-0.5f32, 0.5] {
                    let corner = Vec3::new(sx, sy, sz);
                    assert!(
                        kept.positions.iter().any(|p| (*p - corner).length() < 1e-3),
                        "corner {corner:?} survives"
                    );
                }
            }
        }
        // Hard edges are flat: every normal lies on a box axis.
        assert!(kept.normals.iter().all(|normal| {
            normal.abs().max_element() > 0.99 && normal.abs().min_element() < 0.02
        }));
        // Hard Edge Preservation 0 ignores the crease angle and rounds the
        // corners: the normals blend across the former hard edges.
        let rounded = remesh_geometry(
            &cube,
            &RemeshOptions {
                mode: 3,
                edge_length: 0.25,
                iterations: 3,
                hard_preserve: 0.0,
                ..RemeshOptions::default()
            },
        )
        .expect("rounded box");
        assert!(rounded.logical_polygons().iter().all(|p| p.len() == 4));
        let shrunk = rounded.bounds().size().max_element() < 0.995;
        let blended = rounded
            .normals
            .iter()
            .any(|normal| normal.abs().max_element() < 0.98);
        assert!(
            shrunk || blended,
            "Hard Edge Preservation 0 must round the corners: bounds {:?}, normals {:?}",
            rounded.bounds(),
            rounded.normals.iter().take(4).collect::<Vec<_>>()
        );
    }

    #[test]
    fn symmetry_mirrors_the_point_set_on_x_y_and_z() {
        // A sphere shifted off the origin: clipping keeps the positive side
        // and mirroring produces a point set symmetric about the plane.
        let mut source = sphere_mesh(0.8, 16);
        for p in &mut source.positions {
            p.x += 0.3;
            p.y += 0.1;
        }
        for (symmetry, axis) in [(1usize, 0usize), (2, 1), (3, 2)] {
            let out = remesh_geometry(
                &source,
                &RemeshOptions {
                    mode: 3,
                    edge_length: 0.28,
                    iterations: 2,
                    symmetry,
                    ..RemeshOptions::default()
                },
            )
            .expect("symmetric quad remesh");
            assert!(out.logical_polygons().iter().all(|p| p.len() == 4));
            assert_mirrored(&out.positions, axis);
            let name = SYMMETRY[symmetry];
            assert_eq!(out.detail_attributes.strings["remesh_symmetry"][0], name);
            let info = &out.detail_attributes.strings["remesh_info"][0];
            assert!(
                info.contains(&format!(" · Symmetry {name}")),
                "info: {info}"
            );
            let on_plane = out
                .positions
                .iter()
                .filter(|p| component(**p, axis).abs() < 1e-5)
                .count();
            assert!(on_plane > 0, "axis {axis}: plane vertices are shared");
        }
        // Box with X symmetry stays sharp and mirrored.
        let cube = box_mesh(Vec3::ONE, 1);
        let kept = remesh_geometry(
            &cube,
            &RemeshOptions {
                mode: 3,
                edge_length: 0.25,
                iterations: 2,
                symmetry: 1,
                ..RemeshOptions::default()
            },
        )
        .expect("symmetric box");
        assert!(kept.logical_polygons().iter().all(|p| p.len() == 4));
        assert_mirrored(&kept.positions, 0);
        let bounds = kept.bounds();
        assert!((bounds.min - Vec3::splat(-0.5)).length() < 1e-3);
        assert!((bounds.max - Vec3::splat(0.5)).length() < 1e-3);
        assert!(kept.normals.iter().all(|normal| {
            normal.abs().max_element() > 0.99 && normal.abs().min_element() < 0.02
        }));
        // Isotropic symmetry also produces a mirrored point set.
        let iso = remesh_geometry(
            &source,
            &RemeshOptions {
                mode: 2,
                edge_length: 0.3,
                iterations: 2,
                symmetry: 1,
                ..RemeshOptions::default()
            },
        )
        .expect("symmetric isotropic");
        assert_mirrored(&iso.positions, 0);
    }

    #[test]
    fn curvature_adaptive_density_keeps_more_polygons_on_curved_areas() {
        // A flat sheet with a soft bump in the middle: the bump is curved, the
        // rest of the sheet is flat.
        let mut sheet = grid_mesh(Vec2::new(2.4, 2.4), 36);
        for p in &mut sheet.positions {
            let r2 = p.x * p.x + p.z * p.z;
            p.y = 0.55 * (-r2 / (2.0 * 0.22 * 0.22)).exp();
        }
        let adaptive = remesh_geometry(
            &sheet,
            &RemeshOptions {
                mode: 3,
                edge_length: 0.15,
                iterations: 3,
                adaptive_density: true,
                curvature_scale: 0.8,
                ..RemeshOptions::default()
            },
        )
        .expect("adaptive density");
        let uniform = remesh_geometry(
            &sheet,
            &RemeshOptions {
                mode: 3,
                edge_length: 0.15,
                iterations: 3,
                adaptive_density: false,
                ..RemeshOptions::default()
            },
        )
        .expect("uniform density");
        assert!(adaptive.logical_polygons().iter().all(|p| p.len() == 4));
        assert!(uniform.logical_polygons().iter().all(|p| p.len() == 4));
        let flat = |p: Vec3| (p.x * p.x + p.z * p.z).sqrt() > 0.85;
        let bump = |p: Vec3| (p.x * p.x + p.z * p.z).sqrt() < 0.35;
        let (a_flat, a_flat_n) = mean_edge_where(&adaptive, flat);
        let (a_bump, a_bump_n) = mean_edge_where(&adaptive, bump);
        let (u_flat, _) = mean_edge_where(&uniform, flat);
        let (u_bump, _) = mean_edge_where(&uniform, bump);
        assert!(a_flat_n > 10 && a_bump_n > 10 && u_bump > 0.0);
        assert!(
            a_flat > a_bump * 1.25,
            "flat edges {a_flat} should be longer than curved edges {a_bump}"
        );
        assert!(
            a_flat > u_flat * 1.08,
            "adaptive flat edges {a_flat} longer than uniform {u_flat}"
        );
        assert!(
            a_bump < u_bump * 0.95,
            "adaptive curved edges {a_bump} shorter than uniform {u_bump}"
        );
    }

    #[test]
    fn open_boundaries_and_hard_edges_are_preserved_in_every_mode() {
        let plane = grid_mesh(Vec2::new(2.0, 2.0), 8);
        let cube = box_mesh(Vec3::ONE, 1);
        let cases = [
            (
                0usize,
                RemeshOptions {
                    mode: 0,
                    voxel: 0.25,
                    ..RemeshOptions::default()
                },
            ),
            (
                1,
                RemeshOptions {
                    mode: 1,
                    target_count: 400,
                    ..RemeshOptions::default()
                },
            ),
            (
                2,
                RemeshOptions {
                    mode: 2,
                    edge_length: 0.3,
                    iterations: 2,
                    ..RemeshOptions::default()
                },
            ),
            (
                3,
                RemeshOptions {
                    mode: 3,
                    edge_length: 0.3,
                    iterations: 2,
                    ..RemeshOptions::default()
                },
            ),
        ];
        for (mode, options) in cases {
            let open = remesh_geometry(&plane, &options)
                .unwrap_or_else(|error| panic!("mode {mode} plane: {error}"));
            let boundary = boundary_points(&open);
            assert!(!boundary.is_empty(), "mode {mode} keeps an open boundary");
            for &point in &boundary {
                let p = open.positions[point as usize];
                assert!(
                    p.x.abs() > 0.98 || p.z.abs() > 0.98,
                    "mode {mode}: boundary point {p:?} stays on the perimeter"
                );
            }
            if mode == 0 {
                // An open input gives a single-layer sheet that faces along the
                // surface, not a closed slab.
                let (low, high) = open
                    .positions
                    .iter()
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), p| {
                        (low.min(p.y), high.max(p.y))
                    });
                assert!(
                    high - low < 0.3,
                    "voxel open sheet is one layer, y {low}..{high}"
                );
                for tri in open.indices.chunks_exact(3) {
                    let normal = face_normal(&open.positions, [tri[0], tri[1], tri[2]]);
                    assert!(
                        normal.normalize_or_zero().y > 0.99,
                        "open voxel sheet faces up"
                    );
                }
            }
            // The cube keeps its bounds, its sharp corners and flat faces.
            let closed = remesh_geometry(&cube, &options)
                .unwrap_or_else(|error| panic!("mode {mode} box: {error}"));
            let bounds = closed.bounds();
            assert!(
                (bounds.min - Vec3::splat(-0.5)).length() < 1e-3,
                "mode {mode} box min {:?}",
                bounds.min
            );
            assert!(
                (bounds.max - Vec3::splat(0.5)).length() < 1e-3,
                "mode {mode} box max {:?}",
                bounds.max
            );
            assert!(
                closed.normals.iter().all(|normal| {
                    normal.abs().max_element() > 0.99 && normal.abs().min_element() < 0.02
                }),
                "mode {mode}: box faces stay flat across hard edges"
            );
            if mode == 0 || mode == 3 {
                assert!(
                    closed.logical_polygons().iter().all(|p| p.len() == 4),
                    "mode {mode} box output is quads"
                );
            }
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
        // Quad mode validates the edge length and hard-edge control.
        let mut options = opts(3);
        options.edge_length = 0.0;
        assert!(
            remesh_geometry(&cube, &options)
                .unwrap_err()
                .contains("Target Edge Length")
        );
        options = opts(3);
        options.edge_length = 0.25;
        options.hard_preserve = 1.5;
        assert!(
            remesh_geometry(&cube, &options)
                .unwrap_err()
                .contains("Hard Edge Preservation")
        );
        options = opts(3);
        options.edge_length = 0.25;
        options.curvature_scale = -1.0;
        assert!(
            remesh_geometry(&cube, &options)
                .unwrap_err()
                .contains("Curvature Scale")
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
    fn remesh_cooks_through_the_graph_with_all_four_modes() {
        use crate::graph::Graph;
        use crate::nodes::NodeKind;

        for (mode, param_index, value) in [
            (0usize, P_VOXEL, crate::nodes::Value::Float(0.25)),
            (1usize, P_TARGET, crate::nodes::Value::Int(60)),
            (2usize, P_EDGE, crate::nodes::Value::Float(0.28)),
            (3usize, P_EDGE, crate::nodes::Value::Float(0.28)),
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
            assert!(
                (node.params.f(8) - 1.0).abs() < 1e-6,
                "Hard Edge Preservation defaults to 1"
            );
            assert_eq!(node.params.ev(9), 0, "Symmetry defaults to Off");
            assert!(!node.params.bv(10), "Adaptive Density defaults to off");
            assert!((node.params.f(11) - 0.5).abs() < 1e-6);
            assert_eq!(node.params.len(), 12, "all Remesh parameters are present");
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
