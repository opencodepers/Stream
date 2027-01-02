//! NURBS and Bezier curves, dense scalar volumes and packed primitives.
//!
//! Curves and volumes keep their logical primitive in the existing topology
//! sidecar, so attributes, groups and component selection keep working. Each
//! type also carries a small typed payload that saves and loads with the
//! geometry and drives the viewport and offline previews.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::geometry::{Geometry, MAX_POINTS, Topology, TopologyPrim};

/// Sidecar for a NURBS or Bezier curve primitive.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurvePrim {
    /// `nurbs` or `bezier`.
    pub kind: String,
    /// Point indices of the control handles.
    pub handles: Vec<u32>,
    /// Point indices of the sampled curve polyline, in order.
    pub points: Vec<u32>,
    /// NURBS order or Bezier span order.
    #[serde(default)]
    pub order: u32,
    #[serde(default)]
    pub closed: bool,
}

/// A dense scalar field sampled on a regular grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VolumeData {
    pub name: String,
    /// `Box` or `Sphere`.
    #[serde(default)]
    pub shape: String,
    /// World position of voxel `(0, 0, 0)`.
    pub origin: Vec3,
    /// World size of one voxel.
    pub voxel_size: Vec3,
    /// Number of voxels along X, Y and Z.
    pub resolution: [u32; 3],
    /// Row-major scalar samples, `(z * res_y + y) * res_x + x`.
    pub values: Vec<f32>,
    /// `Slice` or `Box` viewport preview.
    #[serde(default = "default_display")]
    pub display: String,
}

fn default_display() -> String {
    "Slice".to_string()
}

impl VolumeData {
    pub fn node_count(&self) -> [usize; 3] {
        [
            self.resolution[0] as usize + 1,
            self.resolution[1] as usize + 1,
            self.resolution[2] as usize + 1,
        ]
    }

    pub fn world_min(&self) -> Vec3 {
        self.origin
    }

    /// Far corner of the sampled grid in world space.
    pub fn world_max(&self) -> Vec3 {
        self.origin + self.voxel_size * Vec3::from_array(self.resolution.map(|v| v as f32))
    }

    pub fn value(&self, x: usize, y: usize, z: usize) -> f32 {
        let [nx, ny, nz] = self.node_count();
        if x >= nx || y >= ny || z >= nz {
            return 0.0;
        }
        self.values
            .get((z * ny + y) * nx + x)
            .copied()
            .unwrap_or(0.0)
    }

    /// Trilinear sample in world space. Outside the grid reads as zero.
    pub fn sample(&self, position: Vec3) -> f32 {
        let [nx, ny, nz] = self.node_count();
        if nx == 0 || ny == 0 || nz == 0 || self.voxel_size.min_element() <= 0.0 {
            return 0.0;
        }
        let local = (position - self.origin) / self.voxel_size;
        if local.x < 0.0
            || local.y < 0.0
            || local.z < 0.0
            || local.x > (nx - 1) as f32
            || local.y > (ny - 1) as f32
            || local.z > (nz - 1) as f32
        {
            return 0.0;
        }
        let x0 = (local.x.floor() as usize).min(nx.saturating_sub(2));
        let y0 = (local.y.floor() as usize).min(ny.saturating_sub(2));
        let z0 = (local.z.floor() as usize).min(nz.saturating_sub(2));
        let x1 = (x0 + 1).min(nx - 1);
        let y1 = (y0 + 1).min(ny - 1);
        let z1 = (z0 + 1).min(nz - 1);
        let fx = local.x - x0 as f32;
        let fy = local.y - y0 as f32;
        let fz = local.z - z0 as f32;
        let c00 = self.value(x0, y0, z0) * (1.0 - fx) + self.value(x1, y0, z0) * fx;
        let c10 = self.value(x0, y1, z0) * (1.0 - fx) + self.value(x1, y1, z0) * fx;
        let c01 = self.value(x0, y0, z1) * (1.0 - fx) + self.value(x1, y0, z1) * fx;
        let c11 = self.value(x0, y1, z1) * (1.0 - fx) + self.value(x1, y1, z1) * fx;
        let c0 = c00 * (1.0 - fy) + c10 * fy;
        let c1 = c01 * (1.0 - fy) + c11 * fy;
        c0 * (1.0 - fz) + c1 * fz
    }
}

/// One packed primitive: a source geometry and its instance transform.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackedPrim {
    pub name: String,
    /// The source geometry in its own local space.
    pub source: Box<Geometry>,
    /// Instance transform in the packed geometry's object space.
    pub transform: Mat4,
}

// ---- curves --------------------------------------------------------------------

/// Standard clamped or wrapped NURBS basis evaluation.
fn nurbs_basis(index: usize, degree: usize, u: f32, knots: &[f32]) -> f32 {
    if degree == 0 {
        let lo = knots[index];
        let hi = knots[index + 1];
        return if u >= lo && u < hi { 1.0 } else { 0.0 };
    }
    let d1 = knots[index + degree] - knots[index];
    let d2 = knots[index + degree + 1] - knots[index + 1];
    let mut sum = 0.0;
    if d1.abs() > 1e-9 {
        sum += (u - knots[index]) / d1 * nurbs_basis(index, degree - 1, u, knots);
    }
    if d2.abs() > 1e-9 {
        sum += (knots[index + degree + 1] - u) / d2 * nurbs_basis(index + 1, degree - 1, u, knots);
    }
    sum
}

fn push_unique(out: &mut Vec<Vec3>, point: Vec3) {
    if out
        .last()
        .is_none_or(|last| last.distance_squared(point) > 1e-12)
    {
        out.push(point);
    }
}

fn sample_nurbs(controls: &[Vec3], order: usize, closed: bool, divisions: usize) -> Vec<Vec3> {
    if controls.is_empty() {
        return Vec::new();
    }
    if controls.len() == 1 {
        return vec![controls[0]];
    }
    let n = controls.len();
    let mut ctrl = controls.to_vec();
    if closed {
        let degree = order.clamp(2, n).saturating_sub(1);
        for i in 0..degree {
            ctrl.push(controls[i % n]);
        }
    }
    let count = ctrl.len();
    let degree = order.clamp(2, count.min(n.max(2))).saturating_sub(1);
    let degree = degree.min(count.saturating_sub(1));
    let spans = count.saturating_sub(degree);
    let steps = divisions.clamp(4, 128);
    if spans.saturating_mul(steps).saturating_add(1) > MAX_POINTS {
        return Vec::new();
    }
    let mut knots = Vec::with_capacity(count + degree + 1);
    knots.extend(std::iter::repeat_n(0.0, degree + 1));
    for i in 1..spans {
        knots.push(i as f32);
    }
    knots.extend(std::iter::repeat_n(spans as f32, degree + 1));
    let mut out = Vec::with_capacity(spans * steps + 1);
    for span in 0..spans {
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            let u = span as f32 + t;
            let mut point = Vec3::ZERO;
            let mut weight = 0.0;
            for i in 0..count {
                let b = nurbs_basis(i, degree, u, &knots);
                if b != 0.0 {
                    point += ctrl[i] * b;
                    weight += b;
                }
            }
            if weight.abs() > 1e-9 {
                push_unique(&mut out, point / weight);
            }
        }
    }
    // The clamped end point (or the closing point for a wrapped curve).
    let last = if closed {
        out.first().copied().unwrap_or(ctrl[0])
    } else {
        *ctrl.last().unwrap_or(&controls[0])
    };
    push_unique(&mut out, last);
    out
}

fn de_casteljau(controls: &[Vec3], t: f32) -> Vec3 {
    let mut points = controls.to_vec();
    while points.len() > 1 {
        for i in 0..points.len() - 1 {
            points[i] = points[i].lerp(points[i + 1], t);
        }
        points.pop();
    }
    points.first().copied().unwrap_or(Vec3::ZERO)
}

fn sample_bezier(controls: &[Vec3], order: usize, closed: bool, divisions: usize) -> Vec<Vec3> {
    if controls.is_empty() {
        return Vec::new();
    }
    if controls.len() == 1 {
        return vec![controls[0]];
    }
    let mut points = controls.to_vec();
    if closed && points.last() != points.first() {
        points.push(controls[0]);
    }
    let closing = *points.last().unwrap_or(&controls[0]);
    let degree = order.clamp(2, points.len()).saturating_sub(1).max(1);
    let steps = divisions.clamp(4, 128);
    let mut spans: Vec<Vec<Vec3>> = Vec::new();
    let mut start = 0usize;
    while start + 1 < points.len() {
        let end = (start + degree).min(points.len() - 1);
        if end <= start {
            break;
        }
        spans.push(points[start..=end].to_vec());
        if end == points.len() - 1 {
            break;
        }
        start = end;
    }
    if spans.is_empty() {
        spans.push(points.clone());
    }
    if spans.len().saturating_mul(steps).saturating_add(1) > MAX_POINTS {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(spans.len() * steps + 1);
    for span in &spans {
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            push_unique(&mut out, de_casteljau(span, t));
        }
    }
    push_unique(&mut out, closing);
    out
}

/// Build a NURBS or Bezier curve geometry. Control handles are stored first,
/// followed by the sampled polyline points. Both sets have point attributes;
/// the curve is one primitive with a placeholder prim attribute row.
pub fn curve_geometry(
    kind: &str,
    controls: &[Vec3],
    order: usize,
    closed: bool,
    divisions: usize,
) -> Geometry {
    if controls.is_empty() {
        return Geometry::new();
    }
    let kind = match kind.trim().to_ascii_lowercase().as_str() {
        "bezier" | "bézier" | "bez" => "bezier",
        _ => "nurbs",
    };
    let sampled = if kind == "bezier" {
        sample_bezier(controls, order, closed, divisions)
    } else {
        sample_nurbs(controls, order, closed, divisions)
    };
    let mut geo = Geometry::with_capacity(controls.len() + sampled.len(), 0);
    let mut handles = Vec::with_capacity(controls.len());
    for point in controls {
        handles.push(geo.add_point(*point, Vec3::Y, Vec3::ONE, 1.0));
    }
    let mut sample_points = Vec::with_capacity(sampled.len());
    for point in &sampled {
        sample_points.push(geo.add_point(*point, Vec3::Z, Vec3::ONE, 1.0));
    }
    let mut topology = Topology { prims: Vec::new() };
    topology.prims.push(TopologyPrim {
        kind: kind.to_string(),
        points: sample_points.clone(),
        triangles: Vec::new(),
    });
    geo.topology = Some(topology);
    geo.curves.push(CurvePrim {
        kind: kind.to_string(),
        handles,
        points: sample_points,
        order: order as u32,
        closed,
    });
    geo
}

fn copy_point_attributes(from: &Geometry, index: u32, to: &mut Geometry, target: u32) {
    let source = index as usize;
    if let Some(value) = from.attributes.floats.values().next() {
        let _ = value;
    }
    let count = to.point_count();
    for (name, column) in &from.attributes.floats {
        let value = column.get(source).copied().unwrap_or(0.0);
        let target_column = to
            .attributes
            .floats
            .entry(name.clone())
            .or_insert_with(|| Vec::new());
        target_column.resize(count, 0.0);
        if let Some(slot) = target_column.get_mut(target as usize) {
            *slot = value;
        }
    }
    for (name, column) in &from.attributes.vectors {
        let value = column.get(source).copied().unwrap_or(Vec3::ZERO);
        let target_column = to
            .attributes
            .vectors
            .entry(name.clone())
            .or_insert_with(Vec::new);
        target_column.resize(count, Vec3::ZERO);
        if let Some(slot) = target_column.get_mut(target as usize) {
            *slot = value;
        }
    }
}

/// Convert curve primitives to polygon primitives (`polygon = true`) or
/// polyline primitives. Non-curve geometry passes through unchanged.
pub fn convert_curves(input: &Geometry, polygon: bool) -> Geometry {
    if input.curves.is_empty() {
        return input.clone();
    }
    let mut out = Geometry::new();
    let curves = input.curves.clone();
    for curve in &curves {
        let samples = curve
            .points
            .iter()
            .filter_map(|index| {
                input
                    .positions
                    .get(*index as usize)
                    .map(|position| (*index, *position))
            })
            .collect::<Vec<_>>();
        if samples.len() < 2 {
            continue;
        }
        let mut indices = Vec::with_capacity(samples.len());
        for (source, position) in &samples {
            let normal = input
                .normals
                .get(*source as usize)
                .copied()
                .unwrap_or(Vec3::Y);
            let color = input
                .colors
                .get(*source as usize)
                .copied()
                .unwrap_or(Vec3::ONE);
            let scale = input.pscale.get(*source as usize).copied().unwrap_or(1.0);
            let target = out.add_point(*position, normal, color, scale);
            copy_point_attributes(input, *source, &mut out, target);
            indices.push(target);
        }
        if polygon && indices.len() >= 3 {
            // Close an open sampled span before making the polygon face.
            if !curve.closed && indices.len() >= 3 {
                out.add_polygon(&indices);
            } else {
                let mut ring = indices.clone();
                if ring.first() == ring.last() {
                    ring.pop();
                }
                if ring.len() >= 3 {
                    out.add_polygon(&ring);
                }
            }
        } else {
            out.ensure_topology();
            if let Some(topology) = out.topology.as_mut() {
                topology.prims.push(TopologyPrim {
                    kind: "polyline".to_string(),
                    points: indices,
                    triangles: Vec::new(),
                });
            }
        }
    }
    if out.positions.is_empty() {
        return Geometry::new();
    }
    out
}

/// Polygonize every curve in an input into triangle faces. This is the
/// Convert path used when downstream SOPs need polygon topology.
pub fn convert_curves_to_polygons(input: &Geometry) -> Geometry {
    convert_curves(input, true)
}

/// Carve a NURBS or Bezier curve by arc-length fraction and return a polyline
/// path whose points are the carved curve samples.
pub fn carve_curve(input: &Geometry, first: f32, last: f32) -> Option<Geometry> {
    let curve = input.curves.first()?;
    let path = curve
        .points
        .iter()
        .filter_map(|index| {
            input
                .positions
                .get(*index as usize)
                .map(|position| (*index, *position))
        })
        .collect::<Vec<_>>();
    if path.len() < 2 {
        return None;
    }
    let mut line = Geometry::with_capacity(path.len(), 0);
    for (source, position) in &path {
        let target = line.add_point(
            *position,
            Vec3::Y,
            input
                .colors
                .get(*source as usize)
                .copied()
                .unwrap_or(Vec3::ONE),
            1.0,
        );
        copy_point_attributes(input, *source, &mut line, target);
    }
    let carved = crate::geometry::carve_points(&line, first, last);
    if carved.point_count() < 2 {
        return Some(carved);
    }
    let mut out = carved;
    out.topology = Some(Topology {
        prims: vec![TopologyPrim {
            kind: "polyline".to_string(),
            points: (0..out.point_count() as u32).collect(),
            triangles: Vec::new(),
        }],
    });
    Some(out)
}

// ---- volumes -------------------------------------------------------------------

fn box_corners(min: Vec3, max: Vec3) -> [Vec3; 8] {
    [
        Vec3::new(min.x, min.y, min.z),
        Vec3::new(max.x, min.y, min.z),
        Vec3::new(min.x, max.y, min.z),
        Vec3::new(max.x, max.y, min.z),
        Vec3::new(min.x, min.y, max.z),
        Vec3::new(max.x, min.y, max.z),
        Vec3::new(min.x, max.y, max.z),
        Vec3::new(max.x, max.y, max.z),
    ]
}

pub const VOLUME_BOX_EDGES: [(u32, u32); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

/// Build a dense scalar volume primitive. `shape` is `Box` or `Sphere`.
pub fn volume_primitive(
    shape: &str,
    size: Vec3,
    radius: f32,
    resolution: u32,
    voxel_size: f32,
    field: &str,
    display: &str,
) -> Geometry {
    let shape = if shape.eq_ignore_ascii_case("sphere") {
        "Sphere"
    } else {
        "Box"
    };
    let size = if shape == "Sphere" {
        Vec3::splat(radius.max(0.01) * 2.0)
    } else {
        Vec3::new(
            size.x.abs().max(0.01),
            size.y.abs().max(0.01),
            size.z.abs().max(0.01),
        )
    };
    let base_res = resolution.clamp(2, 64);
    let step = if voxel_size > 0.0 {
        Vec3::splat(voxel_size)
    } else {
        size / base_res as f32
    };
    let res = if voxel_size > 0.0 {
        [
            (size.x / voxel_size).ceil().clamp(2.0, 64.0) as u32,
            (size.y / voxel_size).ceil().clamp(2.0, 64.0) as u32,
            (size.z / voxel_size).ceil().clamp(2.0, 64.0) as u32,
        ]
    } else {
        [base_res; 3]
    };
    let origin = -size * 0.5;
    let actual_voxel = size / Vec3::new(res[0] as f32, res[1] as f32, res[2] as f32);
    let _ = step;
    let nx = res[0] as usize + 1;
    let ny = res[1] as usize + 1;
    let nz = res[2] as usize + 1;
    let mut values = vec![0.0f32; nx * ny * nz];
    let half = size * 0.5;
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let local = Vec3::new(
                    -half.x + x as f32 * actual_voxel.x,
                    -half.y + y as f32 * actual_voxel.y,
                    -half.z + z as f32 * actual_voxel.z,
                );
                let value = if shape == "Sphere" {
                    let r = local.length() / radius.max(0.01);
                    (1.0 - r).clamp(0.0, 1.0)
                } else if x == 0 || y == 0 || z == 0 || x + 1 == nx || y + 1 == ny || z + 1 == nz {
                    0.0
                } else {
                    1.0
                };
                values[(z * ny + y) * nx + x] = value;
            }
        }
    }
    let volume = VolumeData {
        name: if field.trim().is_empty() {
            "density".to_string()
        } else {
            field.trim().to_string()
        },
        shape: shape.to_string(),
        origin,
        voxel_size: actual_voxel,
        resolution: res,
        values,
        display: if display.eq_ignore_ascii_case("box") {
            "Box".to_string()
        } else {
            "Slice".to_string()
        },
    };
    let mut geo = Geometry::with_capacity(8, 0);
    for corner in box_corners(origin, origin + size) {
        geo.add_point(corner, Vec3::Y, Vec3::ONE, 1.0);
    }
    geo.topology = Some(Topology {
        prims: vec![TopologyPrim {
            kind: "volume".to_string(),
            points: (0..8).collect(),
            triangles: Vec::new(),
        }],
    });
    geo.volumes.push(volume);
    geo
}

/// Sample a named field from a geometry carrying a volume payload.
pub fn sample_geometry_volume(geometry: &Geometry, name: &str, position: Vec3) -> Option<f32> {
    let volume = geometry
        .volumes
        .iter()
        .find(|volume| volume.name == name)
        .or_else(|| geometry.volumes.first())?;
    Some(volume.sample(position))
}

fn tet_triangles(points: &[Vec3; 8], values: &[f32; 8], iso: f32) -> Vec<([Vec3; 3], [f32; 3])> {
    const TETS: [[usize; 4]; 6] = [
        [0, 1, 3, 7],
        [0, 1, 5, 7],
        [0, 2, 3, 7],
        [0, 2, 6, 7],
        [0, 4, 5, 7],
        [0, 4, 6, 7],
    ];
    let mut out = Vec::new();
    for tet in TETS {
        let ids = tet;
        let inside: Vec<usize> = ids
            .iter()
            .copied()
            .filter(|id| values[*id] >= iso)
            .collect();
        let outside: Vec<usize> = ids.iter().copied().filter(|id| values[*id] < iso).collect();
        if inside.is_empty() || outside.is_empty() {
            continue;
        }
        let edge_point = |a: usize, b: usize| {
            let va = values[a];
            let vb = values[b];
            let t = if (vb - va).abs() > 1e-9 {
                ((iso - va) / (vb - va)).clamp(0.0, 1.0)
            } else {
                0.5
            };
            (points[a].lerp(points[b], t), t)
        };
        if inside.len() == 1 || outside.len() == 1 {
            let (pivot, others) = if inside.len() == 1 {
                (inside[0], &outside)
            } else {
                (outside[0], &inside)
            };
            // Keep consistent winding for the single-corner case.
            let flip = inside.len() == 1;
            let (p0, t0) = edge_point(pivot, others[0]);
            let (p1, t1) = edge_point(pivot, others[1]);
            let (p2, t2) = edge_point(pivot, others[2]);
            let tri = if flip { [p0, p2, p1] } else { [p0, p1, p2] };
            out.push((tri, [t0, t1, t2]));
        } else {
            let a = [inside[0], inside[0], inside[1], inside[1]];
            let b = [outside[0], outside[1], outside[0], outside[1]];
            let (p0, t0) = edge_point(a[0], b[0]);
            let (p1, t1) = edge_point(a[1], b[1]);
            let (p2, t2) = edge_point(a[2], b[2]);
            let (p3, t3) = edge_point(a[3], b[3]);
            out.push(([p0, p1, p2], [t0, t1, t2]));
            out.push(([p1, p3, p2], [t1, t3, t2]));
        }
    }
    out
}

/// Polygonize a dense volume with marching tetrahedra, the IsoSurface and
/// Convert Volume path back into ordinary SOP geometry.
pub fn iso_surface(input: &Geometry, field: &str, iso: f32) -> Geometry {
    let Some(volume) = input
        .volumes
        .iter()
        .find(|volume| field.trim().is_empty() || volume.name == field.trim())
        .or_else(|| input.volumes.first())
    else {
        return Geometry::new();
    };
    let [nx, ny, nz] = volume.node_count();
    if nx < 2 || ny < 2 || nz < 2 {
        return Geometry::new();
    }
    let mut out = Geometry::new();
    for z in 0..nz - 1 {
        for y in 0..ny - 1 {
            for x in 0..nx - 1 {
                let total = (nx - 1) * (ny - 1) * (nz - 1) * 6;
                if out.tri_count() + 12 > total.max(MAX_POINTS) {
                    break;
                }
                let mut points = [Vec3::ZERO; 8];
                let mut values = [0.0f32; 8];
                for index in 0..8 {
                    let dx = index & 1;
                    let dy = (index >> 1) & 1;
                    let dz = (index >> 2) & 1;
                    let ix = x + dx;
                    let iy = y + dy;
                    let iz = z + dz;
                    points[index] = volume.origin
                        + Vec3::new(ix as f32, iy as f32, iz as f32) * volume.voxel_size;
                    values[index] = volume.value(ix, iy, iz);
                }
                for (tri, _) in tet_triangles(&points, &values, iso) {
                    let base = out.point_count() as u32;
                    for p in tri {
                        out.add_point(p, Vec3::Y, Vec3::ONE, 1.0);
                    }
                    out.add_tri(base, base + 1, base + 2);
                }
            }
        }
    }
    if out.tri_count() > 0 {
        // Each marching triangle is its own polygon primitive.
        let mut prims = Vec::with_capacity(out.tri_count());
        for tri in out.indices.chunks_exact(3) {
            prims.push(TopologyPrim {
                kind: "polygon".to_string(),
                points: tri.to_vec(),
                triangles: Vec::new(),
            });
        }
        out.topology = Some(Topology { prims });
        out.compute_normals();
    }
    out
}

fn density_colour(value: f32) -> Vec3 {
    let t = value.clamp(0.0, 1.0);
    if t < 0.5 {
        Vec3::new(0.08, 0.20 + 0.55 * t, 0.70 + 0.30 * t)
    } else {
        let u = (t - 0.5) * 2.0;
        Vec3::new(0.08 + 0.90 * u, 0.80 - 0.25 * u, 1.0 - 0.78 * u)
    }
}

fn add_beam(out: &mut Geometry, a: Vec3, b: Vec3, radius: f32, color: Vec3) {
    let dir = (b - a).normalize_or_zero();
    if dir.length_squared() < 1e-8 {
        return;
    }
    let helper = if dir.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
    let side = dir.cross(helper).normalize_or_zero() * radius;
    let up = dir.cross(side).normalize_or_zero() * radius;
    let base = out.point_count() as u32;
    for p in [
        a - side - up,
        a + side - up,
        a + side + up,
        a - side + up,
        b - side - up,
        b + side - up,
        b + side + up,
        b - side + up,
    ] {
        out.add_point(p, Vec3::Y, color, 1.0);
    }
    for quad in [[0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]] {
        let a0 = base + quad[0];
        let b0 = base + quad[1];
        let c0 = base + quad[2];
        let d0 = base + quad[3];
        out.add_polygon(&[a0, b0, c0, d0]);
    }
    out.compute_normals();
}

/// A display proxy for a volume: a mid-plane density slice or a box outline.
pub fn volume_preview(input: &Geometry) -> Option<Geometry> {
    let volume = input.volumes.first()?;
    let min = volume.world_min();
    let max = volume.world_max();
    let size = max - min;
    let mut out = Geometry::new();
    if volume.display.eq_ignore_ascii_case("box") {
        let corners = box_corners(min, max);
        let radius = size.max_element() * 0.012;
        for (a, b) in VOLUME_BOX_EDGES {
            add_beam(
                &mut out,
                corners[a as usize],
                corners[b as usize],
                radius,
                Vec3::new(0.35, 0.78, 1.0),
            );
        }
        return Some(out);
    }
    let nx = (volume.resolution[0] as usize).clamp(4, 48);
    let ny = (volume.resolution[1] as usize).clamp(4, 48);
    let z = min.z + size.z * 0.5;
    let mut grid = Vec::with_capacity((nx + 1) * (ny + 1));
    for iy in 0..=ny {
        for ix in 0..=nx {
            let x = min.x + size.x * ix as f32 / nx as f32;
            let y = min.y + size.y * iy as f32 / ny as f32;
            let value = volume.sample(Vec3::new(x, y, z));
            grid.push((Vec3::new(x, y, z), value));
        }
    }
    for iy in 0..ny {
        for ix in 0..nx {
            let corners = [
                grid[iy * (nx + 1) + ix],
                grid[iy * (nx + 1) + ix + 1],
                grid[(iy + 1) * (nx + 1) + ix + 1],
                grid[(iy + 1) * (nx + 1) + ix],
            ];
            let base = out.point_count() as u32;
            for (position, value) in corners {
                out.add_point(position, Vec3::Z, density_colour(value), 1.0);
            }
            // Leave zero-density cells out of the slice so the shape reads.
            if corners.iter().any(|(_, value)| *value > 0.02) {
                out.add_polygon(&[base, base + 1, base + 2, base + 3]);
            }
        }
    }
    Some(out)
}

/// Render settings carried by a Volume Visualize SOP in the detail attributes.
#[derive(Clone, Debug, PartialEq)]
pub struct VolumeRenderSettings {
    pub field: String,
    pub display: String,
    pub opacity: f32,
    pub density_scale: f32,
    pub temperature_scale: f32,
    pub fire_intensity: f32,
}

fn detail_float(geometry: &Geometry, name: &str, default: f32) -> f32 {
    geometry
        .detail_attributes
        .floats
        .get(name)
        .and_then(|values| values.first())
        .copied()
        .filter(|value| value.is_finite())
        .unwrap_or(default)
}

fn detail_string(geometry: &Geometry, name: &str) -> Option<String> {
    geometry
        .detail_attributes
        .strings
        .get(name)
        .and_then(|values| values.first())
        .cloned()
}

fn volume_named<'a>(geometry: &'a Geometry, name: &str) -> Option<&'a VolumeData> {
    geometry
        .volumes
        .iter()
        .find(|volume| volume.name.eq_ignore_ascii_case(name))
}

/// The render contract that the viewport proxy, the volume readout and the
/// still renderer share. `None` when the geometry carries no volumes.
pub fn volume_settings(geometry: &Geometry) -> Option<VolumeRenderSettings> {
    let first = geometry.volumes.first()?;
    let field =
        detail_string(geometry, "volume_field").unwrap_or_else(|| match first.name.as_str() {
            "density" => "Smoke".to_string(),
            "temperature" => "Temperature".to_string(),
            "fuel" => "Fuel".to_string(),
            _ => "Fire".to_string(),
        });
    let display = if first.display.trim().is_empty() {
        "Volume".to_string()
    } else {
        first.display.clone()
    };
    Some(VolumeRenderSettings {
        field,
        display,
        opacity: detail_float(geometry, "volume_opacity", 0.6).clamp(0.0, 10.0),
        density_scale: detail_float(geometry, "volume_density_scale", 1.0).clamp(0.0, 10.0),
        temperature_scale: detail_float(geometry, "volume_temperature_scale", 1.0).clamp(0.0, 10.0),
        fire_intensity: detail_float(geometry, "volume_fire_intensity", 2.0).clamp(0.0, 20.0),
    })
}

/// True when the first volume asks for the full 3D volume view: the still
/// renderer ray-marches it and the viewport draws a voxel proxy.
pub fn volume_is_volume_display(geometry: &Geometry) -> bool {
    geometry
        .volumes
        .first()
        .is_some_and(|volume| volume.display.eq_ignore_ascii_case("volume"))
}

/// Blackbody-like fire ramp. Zero is black, one is pale yellow.
pub fn fire_ramp(t: f32) -> Vec3 {
    let t = t.clamp(0.0, 1.6);
    if t <= 0.0 {
        return Vec3::ZERO;
    }
    let deep = Vec3::new(0.42, 0.02, 0.0);
    let red = Vec3::new(1.0, 0.24, 0.03);
    let yellow = Vec3::new(1.0, 0.62, 0.10);
    let white = Vec3::new(1.0, 0.92, 0.55);
    if t < 0.3 {
        deep * (t / 0.3)
    } else if t < 0.6 {
        deep.lerp(red, (t - 0.3) / 0.3)
    } else if t < 1.0 {
        red.lerp(yellow, (t - 0.6) / 0.4)
    } else {
        yellow.lerp(white, ((t - 1.0) / 0.6).clamp(0.0, 1.0))
    }
}

fn fire_ramp_vertex(t: f32) -> Vec3 {
    fire_ramp(t).clamp(Vec3::ZERO, Vec3::ONE)
}

/// A voxel proxy for the wgpu viewport: one box per cell whose field value is
/// above a small fraction of the peak, coloured by the same field so the
/// volume reads as a 3D shape. `None` unless the display mode is "Volume".
pub fn volume_voxel_proxy(geometry: &Geometry) -> Option<Geometry> {
    let first = geometry.volumes.first()?;
    if !first.display.eq_ignore_ascii_case("volume") {
        return None;
    }
    let settings = volume_settings(geometry)?;
    let density_volume = volume_named(geometry, "density");
    let temperature_volume = volume_named(geometry, "temperature");
    let fuel_volume = volume_named(geometry, "fuel");
    let [nx, ny, nz] = first.resolution;
    let cell = first.voxel_size;
    if nx == 0 || ny == 0 || nz == 0 {
        return None;
    }
    let cell_center = |ix: u32, iy: u32, iz: u32| -> Vec3 {
        first.origin + Vec3::new(ix as f32 + 0.5, iy as f32 + 0.5, iz as f32 + 0.5) * cell
    };
    let mut peak_density = 0.0f32;
    let mut peak_temperature = 0.0f32;
    let mut peak_fuel = 0.0f32;
    for iz in 0..nz {
        for iy in 0..ny {
            for ix in 0..nx {
                let position = cell_center(ix, iy, iz);
                peak_density =
                    peak_density.max(density_volume.map_or(0.0, |v| v.sample(position).max(0.0)));
                peak_temperature = peak_temperature
                    .max(temperature_volume.map_or(0.0, |v| v.sample(position).max(0.0)));
                peak_fuel = peak_fuel.max(fuel_volume.map_or(0.0, |v| v.sample(position).max(0.0)));
            }
        }
    }
    if peak_density <= 1e-6 && peak_temperature <= 1e-6 && peak_fuel <= 1e-6 {
        return None;
    }
    let ratio = |value: f32, peak: f32| -> f32 {
        if peak > 1e-6 {
            (value / peak).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let metric = |density: f32, temperature: f32, fuel: f32| -> f32 {
        let d = ratio(density, peak_density);
        let t = ratio(temperature, peak_temperature);
        let f = ratio(fuel, peak_fuel);
        match settings.field.as_str() {
            "Smoke" | "Density" => d,
            "Temperature" => t,
            "Fuel" => f,
            // Fire shows the hot core together with the smoke it sits in, so
            // the whole plume reads as one shape in the viewport.
            _ => t.max(d * 0.92),
        }
    };
    let cutoff = 0.035;
    let mut cells: Vec<(f32, u32, u32, u32, Vec3)> = Vec::new();
    for iz in 0..nz {
        for iy in 0..ny {
            for ix in 0..nx {
                let position = cell_center(ix, iy, iz);
                let density = density_volume.map_or(0.0, |v| v.sample(position).max(0.0));
                let temperature = temperature_volume.map_or(0.0, |v| v.sample(position).max(0.0));
                let fuel = fuel_volume.map_or(0.0, |v| v.sample(position).max(0.0));
                let value = metric(density, temperature, fuel);
                if value <= cutoff {
                    continue;
                }
                let d = ratio(density, peak_density);
                let t = ratio(temperature, peak_temperature);
                let f = ratio(fuel, peak_fuel);
                let colour = match settings.field.as_str() {
                    "Smoke" | "Density" => {
                        let u = d.powf(0.55);
                        Vec3::new(0.24, 0.27, 0.32).lerp(Vec3::new(0.82, 0.86, 0.92), u)
                    }
                    "Fuel" => {
                        let u = f.powf(0.55);
                        Vec3::new(0.02, 0.20, 0.22).lerp(Vec3::new(0.38, 0.95, 0.85), u)
                    }
                    "Temperature" => {
                        let scaled = (t * 1.25 * settings.temperature_scale).clamp(0.0, 1.5);
                        fire_ramp_vertex(scaled)
                    }
                    _ => {
                        let gain = 0.55 + 0.45 * (settings.fire_intensity / 2.0).clamp(0.0, 2.0);
                        let hot = fire_ramp_vertex((t * 0.95 * gain).clamp(0.0, 1.5));
                        let smoke = Vec3::new(0.34, 0.31, 0.33) * (d.powf(0.7) * 0.75);
                        (hot + smoke).clamp(Vec3::ZERO, Vec3::ONE)
                    }
                };
                cells.push((value, ix, iy, iz, colour));
            }
        }
    }
    if cells.is_empty() {
        return None;
    }
    cells.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    cells.truncate(1400);
    let template = crate::geometry::box_mesh(Vec3::ONE, 1);
    let mut out = Geometry::new();
    for (_, ix, iy, iz, colour) in cells {
        let center = cell_center(ix, iy, iz);
        let base = out.positions.len() as u32;
        for index in 0..template.positions.len() {
            out.positions
                .push(center + template.positions[index] * cell);
            out.normals.push(template.normals[index]);
            out.colors.push(colour);
            out.pscale.push(1.0);
        }
        for triangle in template.indices.chunks_exact(3) {
            out.indices.extend_from_slice(&[
                base + triangle[0],
                base + triangle[1],
                base + triangle[2],
            ]);
        }
    }
    out.ensure_topology();
    Some(out)
}

// ---- packed primitives ---------------------------------------------------------

pub fn transform_matrix(translate: Vec3, rotate_degrees: Vec3, scale: Vec3) -> Mat4 {
    let rotation = Quat::from_euler(
        EulerRot::XYZ,
        rotate_degrees.x.to_radians(),
        rotate_degrees.y.to_radians(),
        rotate_degrees.z.to_radians(),
    );
    let scale = Vec3::new(
        if scale.x.abs() < 1e-6 { 1e-6 } else { scale.x },
        if scale.y.abs() < 1e-6 { 1e-6 } else { scale.y },
        if scale.z.abs() < 1e-6 { 1e-6 } else { scale.z },
    );
    Mat4::from_scale_rotation_translation(scale, rotation, translate)
}

/// Rebuild the cooked geometry for a list of packed primitives. Each packed
/// primitive is one logical primitive carrying its transform and source.
pub fn rebuild_packed(prims: Vec<PackedPrim>) -> Geometry {
    let mut out = Geometry::new();
    let mut topology = Vec::with_capacity(prims.len());
    for prim in &prims {
        let transformed = prim.source.transformed(prim.transform, Vec3::ONE);
        let point_start = out.positions.len() as u32;
        let tri_start = out.tri_count() as u32;
        out.append(&transformed);
        let point_count = transformed.point_count() as u32;
        let tri_count = transformed.tri_count() as u32;
        let points: Vec<u32> = (0..point_count).map(|i| point_start + i).collect();
        let mut triangles = Vec::with_capacity(tri_count as usize);
        for index in 0..tri_count {
            let base = (tri_start + index) as usize * 3;
            if let Some(tri) = out.indices.get(base..base + 3) {
                triangles.push([tri[0], tri[1], tri[2]]);
            }
        }
        topology.push(TopologyPrim {
            kind: "packed".to_string(),
            points,
            triangles,
        });
    }
    out.topology = Some(Topology { prims: topology });
    out.packed = prims;
    out
}

/// Pack the whole input geometry into one packed primitive.
pub fn pack_geometry(
    input: &Geometry,
    name: &str,
    translate: Vec3,
    rotate: Vec3,
    scale: Vec3,
) -> Geometry {
    if input.point_count() == 0 {
        return Geometry::new();
    }
    let mut source = input.clone();
    source.packed.clear();
    let prim = PackedPrim {
        name: if name.trim().is_empty() {
            "packed".to_string()
        } else {
            name.trim().to_string()
        },
        source: Box::new(source),
        transform: transform_matrix(translate, rotate, scale),
    };
    rebuild_packed(vec![prim])
}

/// Pack the input geometry, optionally as several instances sharing one
/// source geometry. The graph uses this so glTF export can write instanced
/// nodes that point at a single mesh.
pub fn pack_geometry_instances(
    input: &Geometry,
    name: &str,
    translate: Vec3,
    rotate: Vec3,
    scale: Vec3,
    copies: usize,
) -> Geometry {
    let copies = copies.clamp(1, 64);
    if copies <= 1 {
        return pack_geometry(input, name, translate, rotate, scale);
    }
    let base = pack_geometry(input, name, translate, rotate, scale);
    if base.packed.is_empty() {
        return base;
    }
    let source = base.packed[0].source.clone();
    let base_name = base.packed[0].name.clone();
    let transform = base.packed[0].transform;
    let spacing = (input.bounds().size().x.max(0.5) * 1.5).max(0.5);
    let prims: Vec<PackedPrim> = (0..copies)
        .map(|index| PackedPrim {
            name: format!("{base_name}_{index}"),
            source: source.clone(),
            transform: Mat4::from_translation(Vec3::new(index as f32 * spacing, 0.0, 0.0))
                * transform,
        })
        .collect();
    rebuild_packed(prims)
}

/// Edit the transform of one packed primitive by index.
pub fn transform_packed(
    input: &Geometry,
    index: usize,
    translate: Vec3,
    rotate: Vec3,
    scale: Vec3,
) -> Geometry {
    if input.packed.is_empty() {
        return input.clone();
    }
    let mut prims = input.packed.clone();
    let slot = index.min(prims.len() - 1);
    prims[slot].transform = transform_matrix(translate, rotate, scale);
    rebuild_packed(prims)
}

/// Expand every packed primitive back into ordinary geometry.
pub fn unpack_geometry(input: &Geometry) -> Geometry {
    if input.packed.is_empty() {
        return input.clone();
    }
    let mut out = Geometry::new();
    for prim in &input.packed {
        let transformed = prim.source.transformed(prim.transform, Vec3::ONE);
        out.append(&transformed);
    }
    out.packed.clear();
    out
}

// ---- glTF export ---------------------------------------------------------------

fn mesh_key(geometry: &Geometry) -> u64 {
    let mut hasher = DefaultHasher::new();
    geometry.positions.len().hash(&mut hasher);
    geometry.indices.len().hash(&mut hasher);
    for p in &geometry.positions {
        p.x.to_bits().hash(&mut hasher);
        p.y.to_bits().hash(&mut hasher);
        p.z.to_bits().hash(&mut hasher);
    }
    for i in &geometry.indices {
        i.hash(&mut hasher);
    }
    hasher.finish()
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let value = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((value >> 18) & 63) as usize] as char);
        out.push(TABLE[((value >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((value >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(value & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// A texture ready to embed in glTF: encoded PNG bytes plus sampler settings.
#[derive(Clone, Debug, PartialEq)]
pub struct GltfTexture {
    pub png: Vec<u8>,
    /// External file name relative to the glTF file. When set, the image is
    /// referenced by URI instead of being embedded in the buffer.
    pub uri: Option<String>,
    pub tiling: glam::Vec2,
    pub offset: glam::Vec2,
    pub uv_set: u32,
    /// 0 repeat, 1 clamp, 2 mirror.
    pub wrap: u8,
    pub strength: f32,
}

/// One texture set of a tiled (UDIM) glTF material.
#[derive(Clone, Debug, PartialEq)]
pub struct GltfTile {
    pub number: u32,
    pub base: Option<GltfTexture>,
    pub normal: Option<GltfTexture>,
}

/// The glTF material summary: factors and optional base-colour/normal textures.
/// `tiles` holds one texture set per UDIM tile when the material is tiled.
#[derive(Clone, Debug, PartialEq)]
pub struct GltfMaterial {
    pub base_color: Vec3,
    pub roughness: f32,
    pub metallic: f32,
    pub base: Option<GltfTexture>,
    pub normal: Option<GltfTexture>,
    pub tiles: Vec<GltfTile>,
}

/// Build a glTF 2.0 document. `material` adds normals, UV sets, texture
/// images, samplers and a PBR material; its image bytes live in the same
/// buffer as the geometry so a GLB carries everything in one file.
fn gltf_document(
    geometry: &Geometry,
    material: Option<&GltfMaterial>,
) -> Result<(Vec<u8>, serde_json::Value), String> {
    let mut owned = Geometry::new();
    let sources: Vec<(String, Mat4, &Geometry)> = if geometry.packed.is_empty() {
        owned = geometry.clone();
        owned.packed.clear();
        vec![("stream".to_string(), Mat4::IDENTITY, &owned)]
    } else {
        geometry
            .packed
            .iter()
            .enumerate()
            .map(|(index, prim)| {
                let name = if prim.name.trim().is_empty() {
                    format!("packed_{index}")
                } else {
                    prim.name.clone()
                };
                (name, prim.transform, prim.source.as_ref())
            })
            .collect()
    };
    // Collect unique meshes by content, so identical sources share one mesh.
    let mut meshes: Vec<&Geometry> = Vec::new();
    let mut mesh_keys: Vec<u64> = Vec::new();
    let mut node_mesh: Vec<usize> = Vec::new();
    for (_, _, source) in &sources {
        let key = mesh_key(source);
        if let Some(mesh_index) = mesh_keys.iter().position(|existing| *existing == key) {
            node_mesh.push(mesh_index);
        } else {
            meshes.push(*source);
            mesh_keys.push(key);
            node_mesh.push(meshes.len() - 1);
        }
    }
    let needs_texcoord0 = material.is_some_and(|m| {
        m.base.is_some()
            || m.normal.is_some()
            || m.tiles
                .iter()
                .any(|tile| tile.base.is_some() || tile.normal.is_some())
    });
    let mut buffer: Vec<u8> = Vec::new();
    let mut buffer_views = Vec::new();
    let mut accessors = Vec::new();
    let mut mesh_json = Vec::new();
    let mut extra_face_textures: Vec<String> = Vec::new();
    let face_texcoord = usize::from(geometry.prim_attributes.strings.get("uvset").is_some_and(
        |column| {
            column
                .iter()
                .any(|value| value.eq_ignore_ascii_case("uv2") || value.eq_ignore_ascii_case("uv1"))
        },
    ));
    let pad4 = |buffer: &mut Vec<u8>| {
        while buffer.len() % 4 != 0 {
            buffer.push(0);
        }
    };
    for source in &meshes {
        let positions = &source.positions;
        if positions.is_empty() {
            return Err("glTF export needs geometry with points".to_string());
        }
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        pad4(&mut buffer);
        let position_offset = buffer.len();
        for point in positions {
            min = min.min(*point);
            max = max.max(*point);
            for value in [point.x, point.y, point.z] {
                buffer.extend_from_slice(&value.to_le_bytes());
            }
        }
        buffer_views.push(serde_json::json!({
            "buffer": 0,
            "byteOffset": position_offset,
            "byteLength": positions.len() * 12,
            "target": 34962
        }));
        let position_accessor = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": buffer_views.len() - 1,
            "componentType": 5126,
            "count": positions.len(),
            "type": "VEC3",
            "min": [min.x, min.y, min.z],
            "max": [max.x, max.y, max.z]
        }));
        let mut attributes = serde_json::Map::new();
        attributes.insert("POSITION".to_string(), serde_json::json!(position_accessor));

        // Normals: use the point normals when they match, otherwise compute
        // area-weighted face normals so viewers light the mesh correctly.
        let mut normals = if source.normals.len() == positions.len() {
            source.normals.clone()
        } else {
            vec![Vec3::ZERO; positions.len()]
        };
        if source.normals.len() != positions.len() {
            for triangle in source.indices.chunks(3) {
                if triangle.len() < 3 {
                    continue;
                }
                let (a, b, c) = (
                    triangle[0] as usize,
                    triangle[1] as usize,
                    triangle[2] as usize,
                );
                if a >= positions.len() || b >= positions.len() || c >= positions.len() {
                    continue;
                }
                let face = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
                normals[a] += face;
                normals[b] += face;
                normals[c] += face;
            }
        }
        for normal in &mut normals {
            *normal = normal.normalize_or(Vec3::Y);
        }
        pad4(&mut buffer);
        let normal_offset = buffer.len();
        for normal in &normals {
            for value in [normal.x, normal.y, normal.z] {
                buffer.extend_from_slice(&value.to_le_bytes());
            }
        }
        buffer_views.push(serde_json::json!({
            "buffer": 0,
            "byteOffset": normal_offset,
            "byteLength": normals.len() * 12,
            "target": 34962
        }));
        let normal_accessor = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": buffer_views.len() - 1,
            "componentType": 5126,
            "count": normals.len(),
            "type": "VEC3"
        }));
        attributes.insert("NORMAL".to_string(), serde_json::json!(normal_accessor));

        // UV sets. The texture pipeline stores uv/uv2 in point vectors.
        let uv0 = source
            .attributes
            .vectors
            .get("uv")
            .or_else(|| source.attributes.vectors.get("uv0"));
        let uv1 = source
            .attributes
            .vectors
            .get("uv2")
            .or_else(|| source.attributes.vectors.get("uv1"));
        if let Some(column) = uv0.filter(|column| column.len() == positions.len()) {
            pad4(&mut buffer);
            let offset = buffer.len();
            for uv in column {
                buffer.extend_from_slice(&uv.x.to_le_bytes());
                buffer.extend_from_slice(&uv.y.to_le_bytes());
            }
            buffer_views.push(serde_json::json!({
                "buffer": 0,
                "byteOffset": offset,
                "byteLength": column.len() * 8,
                "target": 34962
            }));
            let accessor = accessors.len();
            accessors.push(serde_json::json!({
                "bufferView": buffer_views.len() - 1,
                "componentType": 5126,
                "count": column.len(),
                "type": "VEC2"
            }));
            attributes.insert("TEXCOORD_0".to_string(), serde_json::json!(accessor));
        } else if needs_texcoord0 {
            pad4(&mut buffer);
            let offset = buffer.len();
            for point in positions {
                buffer.extend_from_slice(&(point.x + 0.5).to_le_bytes());
                buffer.extend_from_slice(&(point.z + 0.5).to_le_bytes());
            }
            buffer_views.push(serde_json::json!({
                "buffer": 0,
                "byteOffset": offset,
                "byteLength": positions.len() * 8,
                "target": 34962
            }));
            let accessor = accessors.len();
            accessors.push(serde_json::json!({
                "bufferView": buffer_views.len() - 1,
                "componentType": 5126,
                "count": positions.len(),
                "type": "VEC2"
            }));
            attributes.insert("TEXCOORD_0".to_string(), serde_json::json!(accessor));
        }
        if let Some(column) = uv1.filter(|column| column.len() == positions.len()) {
            pad4(&mut buffer);
            let offset = buffer.len();
            for uv in column {
                buffer.extend_from_slice(&uv.x.to_le_bytes());
                buffer.extend_from_slice(&uv.y.to_le_bytes());
            }
            buffer_views.push(serde_json::json!({
                "buffer": 0,
                "byteOffset": offset,
                "byteLength": column.len() * 8,
                "target": 34962
            }));
            let accessor = accessors.len();
            accessors.push(serde_json::json!({
                "bufferView": buffer_views.len() - 1,
                "componentType": 5126,
                "count": column.len(),
                "type": "VEC2"
            }));
            attributes.insert("TEXCOORD_1".to_string(), serde_json::json!(accessor));
        }

        let mut index_accessor = None;
        if !source.indices.is_empty() {
            pad4(&mut buffer);
            let index_offset = buffer.len();
            let indices = &source.indices;
            for index in indices {
                buffer.extend_from_slice(&index.to_le_bytes());
            }
            buffer_views.push(serde_json::json!({
                "buffer": 0,
                "byteOffset": index_offset,
                "byteLength": indices.len() * 4,
                "target": 34963
            }));
            let accessor = accessors.len();
            accessors.push(serde_json::json!({
                "bufferView": buffer_views.len() - 1,
                "componentType": 5125,
                "count": indices.len(),
                "type": "SCALAR"
            }));
            index_accessor = Some(accessor);
        }
        let attributes_value = serde_json::Value::Object(attributes);
        let face_textures = source
            .prim_attributes
            .strings
            .get("texture")
            .filter(|column| column.iter().any(|value| !value.trim().is_empty()));
        let tiled = material.filter(|m| !m.tiles.is_empty());
        let mut primitives = Vec::new();
        if let Some(face_column) = face_textures
            && !source.indices.is_empty()
        {
            // Per-face texture assignment: split the mesh into one primitive
            // per distinct texture URI, each with its own glTF material.
            let mut keys: Vec<String> = Vec::new();
            let mut lists: Vec<Vec<u32>> = Vec::new();
            for (tri_index, triangle) in source.indices.chunks_exact(3).enumerate() {
                if triangle.len() < 3 {
                    continue;
                }
                let key = face_column
                    .get(tri_index)
                    .map(|value| value.trim().to_string())
                    .unwrap_or_default();
                let slot = match keys.iter().position(|existing| *existing == key) {
                    Some(slot) => slot,
                    None => {
                        keys.push(key);
                        lists.push(Vec::new());
                        lists.len() - 1
                    }
                };
                lists[slot].extend_from_slice(triangle);
            }
            for (slot, list) in lists.iter().enumerate() {
                if list.is_empty() {
                    continue;
                }
                pad4(&mut buffer);
                let offset = buffer.len();
                for index in list {
                    buffer.extend_from_slice(&index.to_le_bytes());
                }
                buffer_views.push(serde_json::json!({
                    "buffer": 0,
                    "byteOffset": offset,
                    "byteLength": list.len() * 4,
                    "target": 34963
                }));
                let accessor = accessors.len();
                accessors.push(serde_json::json!({
                    "bufferView": buffer_views.len() - 1,
                    "componentType": 5125,
                    "count": list.len(),
                    "type": "SCALAR"
                }));
                let key = &keys[slot];
                let material_index = if key.is_empty() {
                    material.map(|_| 0usize)
                } else {
                    let base = usize::from(material.is_some());
                    let position = extra_face_textures
                        .iter()
                        .position(|existing| existing == key)
                        .unwrap_or_else(|| {
                            extra_face_textures.push(key.clone());
                            extra_face_textures.len() - 1
                        });
                    Some(base + position)
                };
                let mut primitive = serde_json::json!({
                    "attributes": attributes_value.clone(),
                    "indices": accessor,
                    "mode": 4
                });
                if let Some(index) = material_index {
                    primitive["material"] = serde_json::json!(index);
                }
                primitives.push(primitive);
            }
        } else if let Some(material) = tiled
            && !source.indices.is_empty()
        {
            // Split triangles by UDIM tile. Each tile keeps its own material
            // slot so the mesh carries one texture set per tile.
            let uv_lookup = source
                .attributes
                .vectors
                .get("uv")
                .or_else(|| source.attributes.vectors.get("uv0"))
                .filter(|column| column.len() == positions.len());
            let mut lists: Vec<Vec<u32>> = vec![Vec::new(); material.tiles.len()];
            for triangle in source.indices.chunks_exact(3) {
                let tile_number = match uv_lookup {
                    Some(column) => {
                        let centroid =
                            |point: u32| column.get(point as usize).copied().unwrap_or(Vec3::ZERO);
                        let center =
                            (centroid(triangle[0]) + centroid(triangle[1]) + centroid(triangle[2]))
                                / 3.0;
                        1001 + (center.x.floor() as i32).clamp(0, 9) as u32
                            + 10 * (center.y.floor() as i32).clamp(0, 9) as u32
                    }
                    None => material.tiles[0].number,
                };
                let slot = material
                    .tiles
                    .iter()
                    .position(|tile| tile.number == tile_number)
                    .unwrap_or(0);
                lists[slot].extend_from_slice(triangle);
            }
            for (slot, list) in lists.into_iter().enumerate() {
                if list.is_empty() {
                    continue;
                }
                pad4(&mut buffer);
                let offset = buffer.len();
                for index in &list {
                    buffer.extend_from_slice(&index.to_le_bytes());
                }
                buffer_views.push(serde_json::json!({
                    "buffer": 0,
                    "byteOffset": offset,
                    "byteLength": list.len() * 4,
                    "target": 34963
                }));
                let accessor = accessors.len();
                accessors.push(serde_json::json!({
                    "bufferView": buffer_views.len() - 1,
                    "componentType": 5125,
                    "count": list.len(),
                    "type": "SCALAR"
                }));
                primitives.push(serde_json::json!({
                    "attributes": attributes_value.clone(),
                    "indices": accessor,
                    "material": slot,
                    "mode": 4
                }));
            }
            if primitives.is_empty()
                && let Some(indices) = index_accessor
            {
                primitives.push(serde_json::json!({
                    "attributes": attributes_value.clone(),
                    "indices": indices,
                    "material": 0,
                    "mode": 4
                }));
            }
        } else {
            let mut primitive = match index_accessor {
                Some(indices) => serde_json::json!({
                    "attributes": attributes_value,
                    "indices": indices,
                    "mode": 4
                }),
                None => serde_json::json!({
                    "attributes": attributes_value,
                    "mode": 0
                }),
            };
            if material.is_some() {
                primitive["material"] = serde_json::json!(0);
            }
            primitives.push(primitive);
        }
        mesh_json.push(serde_json::json!({
            "name": format!("mesh_{}", mesh_json.len()),
            "primitives": primitives
        }));
    }

    let mut images_json: Vec<serde_json::Value> = Vec::new();
    let mut textures_json: Vec<serde_json::Value> = Vec::new();
    let mut samplers_json: Vec<serde_json::Value> = Vec::new();
    let mut materials_json: Vec<serde_json::Value> = Vec::new();
    let mut extensions_used: Vec<&str> = Vec::new();
    if let Some(material) = material {
        let mut add_texture = |choice: &GltfTexture,
                               buffer: &mut Vec<u8>,
                               buffer_views: &mut Vec<serde_json::Value>,
                               images_json: &mut Vec<serde_json::Value>,
                               textures_json: &mut Vec<serde_json::Value>,
                               samplers_json: &mut Vec<serde_json::Value>|
         -> Result<(usize, usize), String> {
            let image_index = images_json.len();
            if let Some(uri) = &choice.uri {
                images_json.push(serde_json::json!({
                    "name": format!("texture_{image_index}"),
                    "uri": uri
                }));
            } else {
                let png = &choice.png;
                pad4(buffer);
                let offset = buffer.len();
                buffer.extend_from_slice(png);
                buffer_views.push(serde_json::json!({
                    "buffer": 0,
                    "byteOffset": offset,
                    "byteLength": png.len()
                }));
                images_json.push(serde_json::json!({
                    "name": format!("texture_{image_index}"),
                    "bufferView": buffer_views.len() - 1,
                    "mimeType": "image/png"
                }));
            }
            let wrap = match choice.wrap {
                1 => 33071,
                2 => 33648,
                _ => 10497,
            };
            let sampler_index = if let Some(index) = samplers_json
                .iter()
                .position(|sampler| sampler["wrapS"] == wrap)
            {
                index
            } else {
                samplers_json.push(serde_json::json!({
                    "magFilter": 9729,
                    "minFilter": 9987,
                    "wrapS": wrap,
                    "wrapT": wrap
                }));
                samplers_json.len() - 1
            };
            let texture_index = textures_json.len();
            textures_json.push(serde_json::json!({
                "source": image_index,
                "sampler": sampler_index
            }));
            Ok((texture_index, sampler_index))
        };
        let info_for = |texture_index: usize,
                        choice: &GltfTexture,
                        normal: bool,
                        extensions_used: &mut Vec<&str>| {
            let mut info = serde_json::json!({
                "index": texture_index,
                "texCoord": choice.uv_set
            });
            if normal {
                info["scale"] = serde_json::json!(choice.strength);
            }
            if choice.tiling != glam::Vec2::ONE || choice.offset != glam::Vec2::ZERO {
                info["extensions"] = serde_json::json!({
                    "KHR_texture_transform": {
                        "offset": [choice.offset.x, choice.offset.y],
                        "scale": [choice.tiling.x, choice.tiling.y]
                    }
                });
                if !extensions_used.contains(&"KHR_texture_transform") {
                    extensions_used.push("KHR_texture_transform");
                }
            }
            info
        };
        let variants: Vec<(String, Vec3, Option<&GltfTexture>, Option<&GltfTexture>)> =
            if material.tiles.is_empty() {
                vec![(
                    "StreamMaterial".to_string(),
                    material.base_color,
                    material.base.as_ref(),
                    material.normal.as_ref(),
                )]
            } else {
                material
                    .tiles
                    .iter()
                    .map(|tile| {
                        (
                            format!("StreamMaterial_{}", tile.number),
                            material.base_color,
                            tile.base.as_ref(),
                            tile.normal.as_ref(),
                        )
                    })
                    .collect()
            };
        for (name, factor_color, base, normal) in variants {
            let mut base_info = None;
            if let Some(choice) = base {
                let (texture_index, _) = add_texture(
                    choice,
                    &mut buffer,
                    &mut buffer_views,
                    &mut images_json,
                    &mut textures_json,
                    &mut samplers_json,
                )?;
                base_info = Some(info_for(texture_index, choice, false, &mut extensions_used));
            }
            let mut normal_info = None;
            if let Some(choice) = normal {
                let (texture_index, _) = add_texture(
                    choice,
                    &mut buffer,
                    &mut buffer_views,
                    &mut images_json,
                    &mut textures_json,
                    &mut samplers_json,
                )?;
                normal_info = Some(info_for(texture_index, choice, true, &mut extensions_used));
            }
            let base_color = if base.is_some() {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                [factor_color.x, factor_color.y, factor_color.z, 1.0]
            };
            let mut pbr = serde_json::json!({
                "baseColorFactor": base_color,
                "metallicFactor": material.metallic,
                "roughnessFactor": material.roughness
            });
            if let Some(info) = base_info {
                pbr["baseColorTexture"] = info;
            }
            let mut mat = serde_json::json!({
                "name": name,
                "pbrMetallicRoughness": pbr,
                "doubleSided": true
            });
            if let Some(info) = normal_info {
                mat["normalTexture"] = info;
            }
            materials_json.push(mat);
        }
    }

    for (index, uri) in extra_face_textures.iter().enumerate() {
        let image_index = images_json.len();
        images_json.push(serde_json::json!({
            "name": format!("face_texture_{index}"),
            "uri": uri
        }));
        let sampler_index = if let Some(index) = samplers_json
            .iter()
            .position(|sampler| sampler["wrapS"] == 10497)
        {
            index
        } else {
            samplers_json.push(serde_json::json!({
                "magFilter": 9729,
                "minFilter": 9987,
                "wrapS": 10497,
                "wrapT": 10497
            }));
            samplers_json.len() - 1
        };
        let texture_index = textures_json.len();
        textures_json.push(serde_json::json!({
            "source": image_index,
            "sampler": sampler_index
        }));
        materials_json.push(serde_json::json!({
            "name": format!("FaceMaterial_{index}"),
            "pbrMetallicRoughness": {
                "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
                "baseColorTexture": {
                    "index": texture_index,
                    "texCoord": face_texcoord
                },
                "metallicFactor": material.map_or(0.0, |m| m.metallic),
                "roughnessFactor": material.map_or(0.5, |m| m.roughness)
            },
            "doubleSided": true
        }));
    }

    let nodes: Vec<serde_json::Value> = sources
        .iter()
        .enumerate()
        .map(|(index, (name, transform, _))| {
            let mut node = serde_json::json!({
                "name": name,
                "mesh": node_mesh[index]
            });
            if *transform != Mat4::IDENTITY {
                node["matrix"] = serde_json::json!(transform.to_cols_array());
            }
            node
        })
        .collect();
    let mut document = serde_json::json!({
        "asset": {"version": "2.0", "generator": "Stream"},
        "scene": 0,
        "scenes": [{"name": "Scene", "nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": mesh_json,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{"byteLength": buffer.len()}]
    });
    if !images_json.is_empty() {
        document["images"] = serde_json::json!(images_json);
        document["textures"] = serde_json::json!(textures_json);
        document["samplers"] = serde_json::json!(samplers_json);
    }
    if !materials_json.is_empty() {
        document["materials"] = serde_json::json!(materials_json);
    }
    if !extensions_used.is_empty() {
        document["extensionsUsed"] = serde_json::json!(extensions_used);
    }
    Ok((buffer, document))
}

fn gltf_json_document(
    geometry: &Geometry,
    material: Option<&GltfMaterial>,
) -> Result<String, String> {
    let (buffer, mut document) = gltf_document(geometry, material)?;
    document["buffers"][0]["uri"] = serde_json::json!(format!(
        "data:application/octet-stream;base64,{}",
        base64(&buffer)
    ));
    serde_json::to_string_pretty(&document).map_err(|error| error.to_string())
}

/// Export geometry to glTF 2.0 JSON. Packed primitives with the same source
/// geometry become separate nodes that reference one shared mesh.
pub fn gltf_json(geometry: &Geometry) -> Result<String, String> {
    gltf_json_document(geometry, None)
}

/// Export geometry and its material to glTF 2.0 JSON, with texture images
/// embedded in the buffer as PNG data.
pub fn gltf_json_with(
    geometry: &Geometry,
    material: Option<&GltfMaterial>,
) -> Result<String, String> {
    gltf_json_document(geometry, material)
}

/// Export geometry and its material to a binary glTF (GLB) file: one JSON
/// chunk and one BIN chunk that carries the geometry and the PNG textures.
pub fn gltf_glb_with(
    geometry: &Geometry,
    material: Option<&GltfMaterial>,
) -> Result<Vec<u8>, String> {
    let (buffer, document) = gltf_document(geometry, material)?;
    let mut json = serde_json::to_vec_pretty(&document).map_err(|error| error.to_string())?;
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let mut bin = buffer;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json.len() + if bin.is_empty() { 0 } else { 8 + bin.len() };
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    if !bin.is_empty() {
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
    }
    Ok(out)
}

/// Transform a geometry and keep its curve, volume and packed payloads.
pub fn transform_payload(geometry: &Geometry, out: &mut Geometry, matrix: Mat4) {
    out.curves = geometry.curves.clone();
    for surface in &geometry.surfaces {
        let mut surface = surface.clone();
        for point in &mut surface.points {
            let p = matrix.transform_point3(Vec3::new(point[0], point[1], point[2]));
            *point = [p.x, p.y, p.z];
        }
        out.surfaces.push(surface);
    }
    for volume in &geometry.volumes {
        let mut volume = volume.clone();
        volume.origin = matrix.transform_point3(volume.origin);
        volume.voxel_size = matrix.transform_vector3(volume.voxel_size).abs();
        out.volumes.push(volume);
    }
    for grid in &geometry.vdbs {
        let mut grid = grid.clone();
        grid.transform.origin = matrix.transform_point3(grid.transform.origin);
        grid.transform.voxel_size = matrix.transform_vector3(grid.transform.voxel_size).abs();
        out.vdbs.push(grid);
    }
    for prim in &geometry.packed {
        let mut prim = prim.clone();
        prim.transform = matrix * prim.transform;
        out.packed.push(prim);
    }
}

/// Append payloads from another geometry, offsetting curve indices.
pub fn append_payload(base: &mut Geometry, other: &Geometry, point_offset: u32) {
    base.surfaces.extend(other.surfaces.iter().cloned());
    base.volumes.extend(other.volumes.iter().cloned());
    base.vdbs.extend(other.vdbs.iter().cloned());
    for curve in &other.curves {
        let mut curve = curve.clone();
        for index in &mut curve.handles {
            *index += point_offset;
        }
        for index in &mut curve.points {
            *index += point_offset;
        }
        base.curves.push(curve);
    }
    base.packed.extend(other.packed.iter().cloned());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gltf_splits_faces_by_assigned_texture() {
        let mut geo = Geometry::new();
        for quad in 0..2 {
            let x = quad as f32 * 2.0;
            let base = geo.point_count() as u32;
            for (dx, dz) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                geo.add_point(Vec3::new(x + dx, 0.0, dz), Vec3::Y, Vec3::ONE, 1.0);
            }
            geo.add_polygon(&[base, base + 1, base + 2, base + 3]);
        }
        let count = geo.prim_storage_count();
        assert_eq!(count, 4);
        let mut textures = vec![String::new(); count];
        for row in geo.prim_storage_rows(0).unwrap() {
            textures[row] = "bark.png".to_string();
        }
        for row in geo.prim_storage_rows(1).unwrap() {
            textures[row] = "rock.png".to_string();
        }
        geo.prim_attributes
            .strings
            .insert("texture".to_string(), textures);
        let document: serde_json::Value = serde_json::from_str(&gltf_json(&geo).unwrap()).unwrap();
        let primitives = document["meshes"][0]["primitives"].as_array().unwrap();
        assert_eq!(primitives.len(), 2, "one primitive per face texture");
        assert_ne!(primitives[0]["material"], primitives[1]["material"]);
        let images = document["images"].as_array().unwrap();
        assert_eq!(images.len(), 2);
        let uris: Vec<&str> = images
            .iter()
            .map(|image| image["uri"].as_str().unwrap())
            .collect();
        assert_eq!(uris, vec!["bark.png", "rock.png"]);
        assert_eq!(document["textures"].as_array().unwrap().len(), 2);
        assert_eq!(document["materials"].as_array().unwrap().len(), 2);
        let pbr = &document["materials"][0]["pbrMetallicRoughness"];
        assert_eq!(pbr["baseColorTexture"]["index"], 0);

        // With a base material, untextured faces keep material 0 and the
        // assigned textures follow from index 1.
        let material = GltfMaterial {
            base_color: Vec3::new(0.8, 0.8, 0.8),
            roughness: 0.5,
            metallic: 0.0,
            base: None,
            normal: None,
            tiles: Vec::new(),
        };
        geo.prim_attributes.strings.get_mut("texture").unwrap()[2] = String::new();
        geo.prim_attributes.strings.get_mut("texture").unwrap()[3] = String::new();
        let document: serde_json::Value =
            serde_json::from_str(&gltf_json_with(&geo, Some(&material)).unwrap()).unwrap();
        let primitives = document["meshes"][0]["primitives"].as_array().unwrap();
        assert_eq!(primitives.len(), 2);
        let textured = primitives
            .iter()
            .find(|primitive| primitive["material"] == 1)
            .expect("textured primitive uses material 1");
        let plain = primitives
            .iter()
            .find(|primitive| primitive["material"] == 0)
            .expect("untextured primitive keeps material 0");
        let textured_accessor = textured["indices"].as_u64().unwrap() as usize;
        let plain_accessor = plain["indices"].as_u64().unwrap() as usize;
        assert_eq!(document["accessors"][textured_accessor]["count"], 6);
        assert_eq!(document["accessors"][plain_accessor]["count"], 6);
        assert_eq!(document["materials"].as_array().unwrap().len(), 2);
        let images = document["images"].as_array().unwrap();
        assert_eq!(images.len(), 1);
        assert_eq!(images[0]["uri"], "bark.png");
    }

    fn test_volume(display: &str) -> Geometry {
        let cells = 6u32;
        let nodes = cells as usize + 1;
        let total = nodes * nodes * nodes;
        let mut density = vec![0.0f32; total];
        let mut temperature = vec![0.0f32; total];
        let mut fuel = vec![0.0f32; total];
        for z in 0..nodes {
            for y in 0..nodes {
                for x in 0..nodes {
                    let p = Vec3::new(x as f32, y as f32, z as f32) / cells as f32 * 2.0 - 1.0;
                    let falloff = (1.0 - p.length() / 0.8).clamp(0.0, 1.0);
                    let index = (z * nodes + y) * nodes + x;
                    density[index] = falloff;
                    temperature[index] = falloff * 1.3;
                    fuel[index] = (falloff - 0.5).clamp(0.0, 1.0);
                }
            }
        }
        let make = |name: &str, values: Vec<f32>| VolumeData {
            name: name.to_string(),
            shape: "Box".to_string(),
            origin: Vec3::splat(-1.0),
            voxel_size: Vec3::splat(2.0 / cells as f32),
            resolution: [cells, cells, cells],
            values,
            display: display.to_string(),
        };
        let mut geometry = Geometry::new();
        geometry.volumes = vec![
            make("density", density),
            make("temperature", temperature),
            make("fuel", fuel),
        ];
        geometry
            .detail_attributes
            .floats
            .insert("volume_fire_intensity".to_string(), vec![2.5]);
        geometry
            .detail_attributes
            .strings
            .insert("volume_field".to_string(), vec!["Fire".to_string()]);
        geometry
    }

    #[test]
    fn volume_settings_read_the_render_contract() {
        let mut geometry = test_volume("Volume");
        geometry
            .detail_attributes
            .floats
            .insert("volume_opacity".to_string(), vec![0.75]);
        let settings = volume_settings(&geometry).expect("volume settings");
        assert_eq!(settings.field, "Fire");
        assert_eq!(settings.display, "Volume");
        assert!((settings.opacity - 0.75).abs() < 1e-6);
        assert!((settings.fire_intensity - 2.5).abs() < 1e-6);
        assert!(volume_is_volume_display(&geometry));
        assert!(!volume_is_volume_display(&test_volume("Slice")));
        assert!(volume_settings(&Geometry::new()).is_none());
    }

    #[test]
    fn volume_voxel_proxy_builds_coloured_cubes_only_for_volume_display() {
        let geometry = test_volume("Volume");
        let proxy = volume_voxel_proxy(&geometry).expect("voxel proxy");
        assert!(proxy.point_count() > 24, "several cells are emitted");
        assert!(proxy.tri_count() > 12);
        assert_eq!(proxy.colors.len(), proxy.positions.len());
        assert!(
            proxy
                .colors
                .iter()
                .any(|colour| colour.x > colour.z && colour.x > 0.2),
            "fire cells are warm coloured"
        );
        assert!(volume_voxel_proxy(&test_volume("Slice")).is_none());
        assert!(volume_voxel_proxy(&test_volume("Box")).is_none());
    }
}
