//! Metaball implicit surface: element extraction, compact kernels, a summed
//! scalar field, marching cubes polygonisation and a welded quad mesh.
//!
//! The **Metaball** SOP reads ordinary geometry from its input and turns every
//! connected piece into one field element:
//!
//! * a point cloud (or `Sphere` / scaled `Sphere`) becomes a sphere or an
//!   ellipsoid,
//! * an axis-aligned [`Capsule`](crate::geometry::capsule_mesh) mesh becomes a
//!   capsule,
//! * a flat, planar mesh such as a `Grid` becomes a finite plane,
//! * a closed box mesh becomes a box.
//!
//! A per-primitive (or per-point) float `weight` attribute scales each element;
//! a negative weight subtracts the field, which cuts holes and dents. The
//! field is the weighted sum of compact kernels and is polygonised with
//! marching cubes over the whole grid. Crossing vertices are shared between
//! cells, four-sided loops become logical quads, and vertices are refined onto
//! the iso-surface with Newton steps along the field gradient. Normals come
//! from the analytic field gradient, so the surface shades smoothly in the
//! viewport, the browser view, headless renders and every exporter.

use std::collections::HashMap;

use glam::Vec3;

use crate::geometry::{Geometry, MAX_POINTS};

/// Parameter indices, shared by the node definition, help text, scenes and tests.
pub const MB_KERNEL: usize = 0;
pub const MB_THRESHOLD: usize = 1;
pub const MB_RESOLUTION: usize = 2;
pub const MB_RADIUS_SCALE: usize = 3;
pub const MB_WEIGHT: usize = 4;
pub const MB_PADDING: usize = 5;

/// Kernel choices shown in the parameter menu.
pub const KERNEL_OPTIONS: &[&str] = &["Wyvill 6-4-3", "Blinn", "Quadratic", "Inverse distance"];
pub const KERNEL_WYVILL: usize = 0;
pub const KERNEL_BLINN: usize = 1;
pub const KERNEL_QUADRATIC: usize = 2;
pub const KERNEL_INVERSE: usize = 3;

pub const DEFAULT_THRESHOLD: f32 = 0.5;
pub const DEFAULT_RESOLUTION: i32 = 44;
pub const DEFAULT_RADIUS_SCALE: f32 = 1.0;
pub const DEFAULT_WEIGHT: f32 = 1.0;
pub const DEFAULT_PADDING: f32 = 0.12;

/// Smallest and largest grid resolution (cells along the longest field axis).
pub const MIN_RESOLUTION: usize = 4;
pub const MAX_RESOLUTION: usize = 128;
/// Safety limit on field samples for one cook.
pub const MAX_CELLS: usize = 400_000;

/// Settings for one cook of the Metaball SOP.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MetaballParams {
    pub kernel: usize,
    pub threshold: f32,
    pub resolution: usize,
    pub radius_scale: f32,
    pub weight: f32,
    pub padding: f32,
}

impl Default for MetaballParams {
    fn default() -> Self {
        Self {
            kernel: KERNEL_WYVILL,
            threshold: DEFAULT_THRESHOLD,
            resolution: DEFAULT_RESOLUTION as usize,
            radius_scale: DEFAULT_RADIUS_SCALE,
            weight: DEFAULT_WEIGHT,
            padding: DEFAULT_PADDING,
        }
    }
}

impl MetaballParams {
    /// Reject settings that would make the field meaningless or explode.
    pub fn validate(&self) -> Result<(), String> {
        if self.kernel >= KERNEL_OPTIONS.len() {
            return Err(format!(
                "unknown kernel index {}; expected 0 to {}.",
                self.kernel,
                KERNEL_OPTIONS.len() - 1
            ));
        }
        if !self.threshold.is_finite() || self.threshold <= 0.0 {
            return Err("threshold must be greater than zero.".to_string());
        }
        if self.threshold > 4.0 {
            return Err("threshold must be at most 4.0.".to_string());
        }
        if !(MIN_RESOLUTION..=MAX_RESOLUTION).contains(&self.resolution) {
            return Err(format!(
                "resolution must be between {MIN_RESOLUTION} and {MAX_RESOLUTION} cells along the longest axis."
            ));
        }
        if !self.radius_scale.is_finite() || !(0.01..=8.0).contains(&self.radius_scale) {
            return Err("radius scale must be between 0.01 and 8.0.".to_string());
        }
        if !self.weight.is_finite() || self.weight.abs() > 16.0 {
            return Err("weight must be finite and between -16 and 16.".to_string());
        }
        if !self.padding.is_finite() || !(0.0..=4.0).contains(&self.padding) {
            return Err("padding must be between 0 and 4.".to_string());
        }
        Ok(())
    }
}

// ---- kernels --------------------------------------------------------------------

/// Compact kernel value for normalised distance `x` (0 at the centre, 1 at the
/// edge of the support). Values outside `[0, 1)` are zero.
pub fn kernel(kernel: usize, x: f32) -> f32 {
    if !(x < 1.0) {
        return 0.0;
    }
    let x = x.max(0.0);
    match kernel {
        KERNEL_WYVILL => {
            // Wyvill soft-object 6-4-3 polynomial: 1 - 22/9 x^2 + 17/9 x^4 - 4/9 x^6.
            let x2 = x * x;
            1.0 - (22.0 / 9.0) * x2 + (17.0 / 9.0) * x2 * x2 - (4.0 / 9.0) * x2 * x2 * x2
        }
        KERNEL_BLINN => {
            // Blinn's blobby kernel: (1 - x^2)^3.
            let a = 1.0 - x * x;
            a * a * a
        }
        KERNEL_QUADRATIC => {
            // Quadratic metaball: (1 - x^2)^2.
            let a = 1.0 - x * x;
            a * a
        }
        KERNEL_INVERSE => {
            // Inverse distance with a compact support: 1/(x + 1/4) shifted so
            // the centre is 1 and x = 1 is 0.
            ((1.0 / (x + 0.25)) - 0.8) / 3.2
        }
        _ => 0.0,
    }
}

/// The normalised distance `x` where `kernel(kernel, x) == threshold`.
/// Used by tests and documentation to predict a single element's size.
pub fn kernel_surface_ratio(kernel_index: usize, threshold: f32) -> f32 {
    if !(threshold > 0.0) || threshold >= kernel(kernel_index, 0.0) {
        return 0.0;
    }
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..40 {
        let mid = (lo + hi) * 0.5;
        if kernel(kernel_index, mid) > threshold {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) * 0.5
}

// ---- elements and field ---------------------------------------------------------

/// One implicit element recognised from the input geometry. Distances inside
/// `Shape` are already multiplied by the Radius scale.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Sphere {
        center: Vec3,
        radius: f32,
    },
    Ellipsoid {
        center: Vec3,
        axes: Vec3,
    },
    Capsule {
        a: Vec3,
        b: Vec3,
        radius: f32,
    },
    Plane {
        center: Vec3,
        normal: Vec3,
        u: Vec3,
        v: Vec3,
        half_u: f32,
        half_v: f32,
        reach: f32,
    },
    Box {
        center: Vec3,
        half: Vec3,
        reach: f32,
    },
}

/// A field element: its shape and its signed weight.
#[derive(Clone, Debug, PartialEq)]
pub struct MetaballElement {
    pub shape: Shape,
    pub weight: f32,
}

/// Short human name of an element shape, used in errors, tests and docs.
impl Shape {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Shape::Sphere { .. } => "sphere",
            Shape::Ellipsoid { .. } => "ellipsoid",
            Shape::Capsule { .. } => "capsule",
            Shape::Plane { .. } => "plane",
            Shape::Box { .. } => "box",
        }
    }

    /// Normalised distance: 0 at the core, 1 at the edge of the support.
    pub fn normalised(&self, p: Vec3) -> f32 {
        match self {
            Shape::Sphere { center, radius } => p.distance(*center) / radius.max(1e-6),
            Shape::Ellipsoid { center, axes } => {
                let q = (p - *center) / axes.max(Vec3::splat(1e-6));
                q.length()
            }
            Shape::Capsule { a, b, radius } => point_segment_distance(p, *a, *b) / radius.max(1e-6),
            Shape::Plane {
                center,
                normal,
                u,
                v,
                half_u,
                half_v,
                reach,
            } => {
                let local = p - *center;
                let du = (local.dot(*u).abs() - *half_u).max(0.0);
                let dv = (local.dot(*v).abs() - *half_v).max(0.0);
                let dn = local.dot(*normal);
                (du * du + dv * dv + dn * dn).sqrt() / reach.max(1e-6)
            }
            Shape::Box {
                center,
                half,
                reach,
            } => {
                let q = (p - *center).abs() - *half;
                let outside = q.max(Vec3::ZERO).length();
                outside / reach.max(1e-6)
            }
        }
    }

    /// Axis aligned bounds of the region where the element's kernel is non-zero.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        match self {
            Shape::Sphere { center, radius } => (
                *center - Vec3::splat(*radius),
                *center + Vec3::splat(*radius),
            ),
            Shape::Ellipsoid { center, axes } => (*center - *axes, *center + *axes),
            Shape::Capsule { a, b, radius } => {
                let r = Vec3::splat(*radius);
                (a.min(*b) - r, a.max(*b) + r)
            }
            Shape::Plane {
                center,
                normal,
                u,
                v,
                half_u,
                half_v,
                reach,
            } => {
                let half = u.abs() * *half_u + v.abs() * *half_v + normal.abs() * *reach;
                (*center - half, *center + half)
            }
            Shape::Box {
                center,
                half,
                reach,
            } => {
                let ext = *half + Vec3::splat(*reach);
                (*center - ext, *center + ext)
            }
        }
    }
}

/// Distance from `p` to the line segment `a`..`b`.
pub fn point_segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    let t = if len2 > 1e-12 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

/// The summed scalar field and its analytic gradient (by central difference of
/// the analytic field). Positive weights add field; negative weights subtract.
#[derive(Clone, Debug)]
pub struct Field {
    pub elements: Vec<MetaballElement>,
    pub kernel: usize,
    pub eps: f32,
}

impl Field {
    pub fn sample(&self, p: Vec3) -> f32 {
        let mut total = 0.0;
        for element in &self.elements {
            let x = element.shape.normalised(p);
            if x < 1.0 {
                total += element.weight * kernel(self.kernel, x);
            }
        }
        total
    }

    /// Gradient of the field at `p` (points toward increasing field, so the
    /// outward surface normal is the negated, normalised gradient).
    pub fn gradient(&self, p: Vec3) -> Vec3 {
        let h = self.eps.max(1e-4);
        let dx = self.sample(p + Vec3::X * h) - self.sample(p - Vec3::X * h);
        let dy = self.sample(p + Vec3::Y * h) - self.sample(p - Vec3::Y * h);
        let dz = self.sample(p + Vec3::Z * h) - self.sample(p - Vec3::Z * h);
        Vec3::new(dx, dy, dz) / (2.0 * h)
    }
}

// ---- element extraction ---------------------------------------------------------

fn average<F: Fn(usize) -> f32>(indices: &[usize], value: F) -> Option<f32> {
    if indices.is_empty() {
        return None;
    }
    let mut total = 0.0;
    let mut count = 0usize;
    for &index in indices {
        let v = value(index);
        if v.is_finite() {
            total += v;
            count += 1;
        }
    }
    (count > 0).then(|| total / count as f32)
}

fn mean(values: &[f32]) -> Option<f32> {
    if values.is_empty() {
        return None;
    }
    Some(values.iter().sum::<f32>() / values.len() as f32)
}

/// Read a float attribute column value at a storage row, defaulting to `fallback`.
fn column_value(column: Option<&Vec<f32>>, row: usize, fallback: f32) -> f32 {
    column
        .and_then(|values| values.get(row).copied())
        .filter(|value| value.is_finite())
        .unwrap_or(fallback)
}

/// Turn the input geometry into ordered field elements.
///
/// Spheres, ellipsoids (axis-aligned scaled spheres), axis-aligned capsules,
/// planar grids and boxes are recognised per spatially welded connected piece.
/// A geometry with points only makes one sphere per point. A float `weight`
/// attribute on primitives or points scales each element and may be negative;
/// a float `radius` attribute overrides the falloff reach of planes and boxes
/// and the radius of point spheres.
pub fn extract_elements(
    geometry: &Geometry,
    radius_scale: f32,
    weight_scale: f32,
) -> Result<Vec<MetaballElement>, String> {
    let point_count = geometry.point_count();
    if point_count == 0 {
        return Err("the input geometry is empty.".to_string());
    }
    let point_weight_column = geometry.attributes.floats.get("weight");
    let point_radius_column = geometry.attributes.floats.get("radius");

    // Points only: each point is a sphere.
    if geometry.tri_count() == 0 {
        let mut elements = Vec::new();
        for index in 0..point_count {
            let position = geometry.positions[index];
            if !position.is_finite() {
                continue;
            }
            let radius = column_value(point_radius_column, index, 0.5).max(1e-4) * radius_scale;
            let raw_weight = column_value(point_weight_column, index, 1.0);
            // Merge pads a column that only one branch carries with zeros, so a
            // zero weight means "unset" and falls back to the neutral 1.0.
            let weight = (if raw_weight == 0.0 { 1.0 } else { raw_weight }) * weight_scale;
            if weight == 0.0 {
                continue;
            }
            elements.push(MetaballElement {
                shape: Shape::Sphere {
                    center: position,
                    radius,
                },
                weight,
            });
        }
        if elements.is_empty() {
            return Err("no usable sphere elements in the input points.".to_string());
        }
        return Ok(elements);
    }

    let bounds = geometry.bounds();
    if !bounds.is_valid() {
        return Err("the input geometry has no finite bounds.".to_string());
    }
    let extent = bounds.size().max_element().max(1e-3);
    let weld_tolerance = (extent * 1e-4).max(1e-5);

    // Weld points by position so faces of a box or a sphere seam connect into
    // one component even when the mesh stores duplicate vertices there.
    let mut weld_map: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut weld_of_point = vec![0usize; point_count];
    let mut weld_positions: Vec<Vec3> = Vec::new();
    let mut weld_members: Vec<Vec<usize>> = Vec::new();
    for index in 0..point_count {
        let position = geometry.positions[index];
        if !position.is_finite() {
            weld_of_point[index] = usize::MAX;
            continue;
        }
        let key = (
            (position.x / weld_tolerance).round() as i64,
            (position.y / weld_tolerance).round() as i64,
            (position.z / weld_tolerance).round() as i64,
        );
        let weld = *weld_map.entry(key).or_insert_with(|| {
            let id = weld_positions.len();
            weld_positions.push(Vec3::ZERO);
            weld_members.push(Vec::new());
            id
        });
        weld_of_point[index] = weld;
        weld_positions[weld] += position;
        weld_members[weld].push(index);
    }
    for (weld, position) in weld_positions.iter_mut().enumerate() {
        *position /= weld_members[weld].len().max(1) as f32;
    }

    // Union-find over welded points through triangle edges.
    let mut parent: Vec<usize> = (0..weld_positions.len()).collect();
    fn find(parent: &mut [usize], mut id: usize) -> usize {
        while parent[id] != id {
            parent[id] = parent[parent[id]];
            id = parent[id];
        }
        id
    }
    for triangle in geometry.indices.chunks_exact(3) {
        let mut ids = [0usize; 3];
        let mut valid = true;
        for (slot, &index) in triangle.iter().enumerate() {
            let index = index as usize;
            if index >= point_count || weld_of_point[index] == usize::MAX {
                valid = false;
                break;
            }
            ids[slot] = weld_of_point[index];
        }
        if !valid || ids[0] == ids[1] || ids[1] == ids[2] || ids[2] == ids[0] {
            continue;
        }
        let root = find(&mut parent, ids[0]);
        for other in [ids[1], ids[2]] {
            let target = find(&mut parent, other);
            if target != root {
                parent[target] = root;
            }
        }
    }

    // Group welded points and triangles by component root.
    let mut component_of_root: HashMap<usize, usize> = HashMap::new();
    let mut components: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
    for weld in 0..weld_positions.len() {
        let root = find(&mut parent, weld);
        let component = *component_of_root.entry(root).or_insert_with(|| {
            components.push((Vec::new(), Vec::new()));
            components.len() - 1
        });
        components[component].0.push(weld);
    }
    for (triangle_index, triangle) in geometry.indices.chunks_exact(3).enumerate() {
        let first = triangle[0] as usize;
        if first >= point_count || weld_of_point[first] == usize::MAX {
            continue;
        }
        let root = find(&mut parent, weld_of_point[first]);
        if let Some(&component) = component_of_root.get(&root) {
            components[component].1.push(triangle_index);
        }
    }
    components.retain(|(welds, triangles)| !welds.is_empty() && !triangles.is_empty());
    if components.is_empty() {
        return Err("the input geometry has no polygon components.".to_string());
    }

    let triangle_to_prim = geometry.triangle_to_prim();
    let prim_weight_column = geometry.prim_attributes.floats.get("weight");
    let prim_radius_column = geometry.prim_attributes.floats.get("radius");
    let mut elements = Vec::with_capacity(components.len());

    for (component_index, (welds, triangles)) in components.iter().enumerate() {
        let mut member_points: Vec<usize> = Vec::new();
        for weld in welds {
            member_points.extend(weld_members[*weld].iter().copied());
        }
        // Keep every original point and its own normal here: a box corner is
        // shared by three faces and must keep the face normal of each copy for
        // shape recognition.
        let positions: Vec<Vec3> = member_points
            .iter()
            .map(|&index| geometry.positions[index])
            .collect();
        let normals: Vec<Vec3> = member_points
            .iter()
            .map(|&index| geometry.normals.get(index).copied().unwrap_or(Vec3::Y))
            .collect();
        // Logical primitive rows this component covers, for per-primitive attributes.
        let mut prim_rows: Vec<usize> = Vec::new();
        {
            let mut seen_prims = std::collections::BTreeSet::new();
            for &triangle in triangles {
                let prim = triangle_to_prim.get(triangle).copied().unwrap_or(triangle);
                if seen_prims.insert(prim) {
                    if let Some(row) = geometry.prim_storage_row(prim) {
                        prim_rows.push(row);
                    }
                }
            }
        }
        let raw_weight = prim_weight_column
            .and_then(|column| {
                mean(
                    &prim_rows
                        .iter()
                        .map(|&row| column_value(Some(column), row, f32::NAN))
                        .filter(|v| v.is_finite())
                        .collect::<Vec<_>>(),
                )
            })
            .or_else(|| {
                point_weight_column.and_then(|column| {
                    average(&member_points, |i| column_value(Some(column), i, f32::NAN))
                })
            })
            .unwrap_or(1.0);
        // Merge pads a column that only one branch carries with zeros, so a
        // zero weight means "unset" and falls back to the neutral 1.0.
        let weight = (if raw_weight == 0.0 { 1.0 } else { raw_weight }) * weight_scale;
        let attribute_radius = prim_radius_column
            .and_then(|column| {
                mean(
                    &prim_rows
                        .iter()
                        .map(|&row| column_value(Some(column), row, f32::NAN))
                        .filter(|v| v.is_finite())
                        .collect::<Vec<_>>(),
                )
            })
            .or_else(|| {
                point_radius_column.and_then(|column| {
                    average(&member_points, |i| column_value(Some(column), i, f32::NAN))
                })
            })
            .filter(|value| *value > 0.0);

        let shape = recognise_shape(&positions, &normals, weld_tolerance, radius_scale, attribute_radius)
            .map_err(|reason| {
                let center = positions
                    .iter()
                    .fold(Vec3::ZERO, |sum, p| sum + *p)
                    / positions.len().max(1) as f32;
                format!(
                    "input component {} near ({:.2}, {:.2}, {:.2}) is not a sphere, ellipsoid, capsule, plane or box ({reason}).",
                    component_index + 1,
                    center.x,
                    center.y,
                    center.z
                )
            })?;
        if weight == 0.0 {
            continue;
        }
        elements.push(MetaballElement { shape, weight });
    }
    if elements.is_empty() {
        return Err("every input element has weight zero.".to_string());
    }
    Ok(elements)
}

/// Bounds of a point set.
fn point_bounds(positions: &[Vec3]) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for p in positions {
        min = min.min(*p);
        max = max.max(*p);
    }
    (min, max)
}

/// Recognise one welded component as a sphere, ellipsoid, capsule, plane or
/// box, returning the scaled shape ready for the field.
fn recognise_shape(
    positions: &[Vec3],
    normals: &[Vec3],
    tolerance: f32,
    radius_scale: f32,
    attribute_radius: Option<f32>,
) -> Result<Shape, &'static str> {
    if positions.is_empty() {
        return Err("no points");
    }
    let (min, max) = point_bounds(positions);
    let center = (min + max) * 0.5;
    let half = (max - min) * 0.5;
    let extent = half.max_element().max(1e-4);
    let eps = (extent * 1e-3).max(tolerance * 2.0);
    let centroid = positions.iter().fold(Vec3::ZERO, |a, p| a + *p) / positions.len() as f32;

    // Plane: flat sheet with a common normal.
    let average_normal = normals
        .iter()
        .fold(Vec3::ZERO, |sum, n| sum + *n)
        .normalize_or_zero();
    if average_normal.length_squared() > 0.5
        && normals.iter().all(|n| n.dot(average_normal).abs() > 0.95)
    {
        let thickness = positions
            .iter()
            .map(|p| (*p - centroid).dot(average_normal).abs())
            .fold(0.0f32, f32::max);
        if thickness <= eps * 2.0 {
            let helper = if average_normal.x.abs() < 0.9 {
                Vec3::X
            } else {
                Vec3::Y
            };
            let u = average_normal.cross(helper).normalize_or(Vec3::X);
            let v = average_normal.cross(u).normalize_or(Vec3::Z);
            let (mut min_u, mut max_u) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut min_v, mut max_v) = (f32::INFINITY, f32::NEG_INFINITY);
            for p in positions {
                let local = *p - centroid;
                let pu = local.dot(u);
                let pv = local.dot(v);
                min_u = min_u.min(pu);
                max_u = max_u.max(pu);
                min_v = min_v.min(pv);
                max_v = max_v.max(pv);
            }
            let half_u = (max_u - min_u) * 0.5;
            let half_v = (max_v - min_v) * 0.5;
            if half_u > eps && half_v > eps {
                let plane_center =
                    centroid + u * ((min_u + max_u) * 0.5) + v * ((min_v + max_v) * 0.5);
                let reach = attribute_radius
                    .unwrap_or_else(|| (0.35 * half_u.min(half_v)).max(0.05))
                    * radius_scale;
                return Ok(Shape::Plane {
                    center: plane_center,
                    normal: average_normal,
                    u,
                    v,
                    half_u,
                    half_v,
                    reach,
                });
            }
        }
    }

    // Sphere or axis-aligned ellipsoid: every point sits on the AABB ellipsoid
    // and its normal follows the ellipsoid gradient.
    if half.min_element() > eps {
        let ellipsoid = positions.iter().zip(normals).all(|(p, n)| {
            let q = (*p - center) / half;
            let radius = q.length();
            if (radius - 1.0).abs() > 0.03 {
                return false;
            }
            let gradient = Vec3::new(q.x / half.x, q.y / half.y, q.z / half.z);
            let gradient = gradient.normalize_or_zero();
            n.dot(gradient) > 0.9
        });
        if ellipsoid {
            let ratio = half.max_element() / half.min_element().max(1e-6);
            if ratio < 1.02 {
                return Ok(Shape::Sphere {
                    center,
                    radius: (half.x + half.y + half.z) / 3.0 * radius_scale,
                });
            }
            return Ok(Shape::Ellipsoid {
                center,
                axes: half * radius_scale,
            });
        }
    }

    // Box: every normal is an axis direction and its point lies on that AABB face.
    if half.min_element() > eps
        && positions.iter().zip(normals).all(|(p, n)| {
            let axis = if n.x.abs() > 0.99 && n.y.abs() < 0.05 && n.z.abs() < 0.05 {
                0
            } else if n.y.abs() > 0.99 && n.x.abs() < 0.05 && n.z.abs() < 0.05 {
                1
            } else if n.z.abs() > 0.99 && n.x.abs() < 0.05 && n.y.abs() < 0.05 {
                2
            } else {
                return false;
            };
            let sign = if n[axis] >= 0.0 { 1.0 } else { -1.0 };
            let face = center[axis] + sign * half[axis];
            (p[axis] - face).abs() <= eps
        })
    {
        let reach = attribute_radius.unwrap_or_else(|| (0.25 * half.min_element()).max(0.05))
            * radius_scale;
        return Ok(Shape::Box {
            center,
            half,
            reach,
        });
    }

    // Axis-aligned capsule: points lie at a constant distance from a segment
    // along the longest AABB axis and the normals point away from that segment.
    let major = if half.x >= half.y && half.x >= half.z {
        0
    } else if half.y >= half.z {
        1
    } else {
        2
    };
    let other = match major {
        0 => [half.y, half.z],
        1 => [half.x, half.z],
        _ => [half.x, half.y],
    };
    if other[0] > eps && other[1] > eps {
        let ratio = (other[0] / other[1]).max(other[1] / other[0]);
        if ratio < 1.05 {
            let radius = (other[0] + other[1]) * 0.5;
            let half_length = half[major] - radius;
            if half_length >= -eps {
                let half_length = half_length.max(0.0);
                let mut a = center;
                let mut b = center;
                a[major] -= half_length;
                b[major] += half_length;
                let capsule = positions.iter().zip(normals).all(|(p, n)| {
                    let closest = if major == 0 {
                        Vec3::new(p.x.clamp(a.x, b.x), a.y, a.z)
                    } else if major == 1 {
                        Vec3::new(a.x, p.y.clamp(a.y, b.y), a.z)
                    } else {
                        Vec3::new(a.x, a.y, p.z.clamp(a.z, b.z))
                    };
                    let offset = *p - closest;
                    let distance = offset.length();
                    if (distance - radius).abs() > (radius * 2e-3).max(eps * 0.5) {
                        return false;
                    }
                    let outward = offset.normalize_or_zero();
                    outward == Vec3::ZERO || n.dot(outward) > 0.9
                });
                if capsule {
                    return Ok(Shape::Capsule {
                        a,
                        b,
                        radius: radius * radius_scale,
                    });
                }
            }
        }
    }

    Err("its shape does not match any supported element")
}

// ---- marching cubes -------------------------------------------------------------

/// Cube edges: lower corner index, upper corner index, axis (0 X, 1 Y, 2 Z).
/// Corner bits: bit 0 = X, bit 1 = Y, bit 2 = Z.
const CUBE_EDGES: [(usize, usize, usize); 12] = [
    (0, 1, 0),
    (2, 3, 0),
    (4, 5, 0),
    (6, 7, 0),
    (0, 2, 1),
    (1, 3, 1),
    (4, 6, 1),
    (5, 7, 1),
    (0, 4, 2),
    (1, 5, 2),
    (2, 6, 2),
    (3, 7, 2),
];

/// Cube faces as cyclic corner rings.
const CUBE_FACES: [[usize; 4]; 6] = [
    [0, 4, 6, 2],
    [1, 3, 7, 5],
    [0, 1, 5, 4],
    [2, 6, 7, 3],
    [0, 2, 3, 1],
    [4, 5, 7, 6],
];

fn cube_edge_index(a: usize, b: usize) -> usize {
    let (lo, hi) = (a.min(b), a.max(b));
    for (index, (e0, e1, _)) in CUBE_EDGES.iter().enumerate() {
        if (*e0 == lo && *e1 == hi) || (*e0 == hi && *e1 == lo) {
            return index;
        }
    }
    unreachable!("corners {a} and {b} are not adjacent on a cube")
}

/// Sample the field over the grid, run marching cubes over every cell, and
/// build the welded polygon mesh with analytic normals.
fn polygonise(
    field: &Field,
    threshold: f32,
    origin: Vec3,
    voxel: f32,
    dims: [usize; 3],
) -> Geometry {
    let [nx, ny, nz] = dims;
    let strides = [1usize, nx, nx * ny];
    let mut values = vec![0.0f32; nx * ny * nz];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let index = x + nx * (y + ny * z);
                let point = origin + Vec3::new(x as f32, y as f32, z as f32) * voxel;
                values[index] = field.sample(point);
            }
        }
    }
    let inside = |index: usize| values[index] >= threshold;

    let mut positions: Vec<Vec3> = Vec::new();
    let mut cache: HashMap<u64, u32> = HashMap::new();
    let mut polygons: Vec<Vec<u32>> = Vec::new();

    for z in 0..nz.saturating_sub(1) {
        for y in 0..ny.saturating_sub(1) {
            for x in 0..nx.saturating_sub(1) {
                let base = x + nx * (y + ny * z);
                let corner = |c: usize| -> usize {
                    let dx = c & 1;
                    let dy = (c >> 1) & 1;
                    let dz = (c >> 2) & 1;
                    base + dx * strides[0] + dy * strides[1] + dz * strides[2]
                };
                let mut corner_inside = [false; 8];
                let mut any_inside = false;
                let mut any_outside = false;
                for c in 0..8 {
                    corner_inside[c] = inside(corner(c));
                    if corner_inside[c] {
                        any_inside = true;
                    } else {
                        any_outside = true;
                    }
                }
                if !(any_inside && any_outside) {
                    continue;
                }

                let mut edge_vertex = [u32::MAX; 12];
                for (edge, &(a, b, axis)) in CUBE_EDGES.iter().enumerate() {
                    if corner_inside[a] == corner_inside[b] {
                        continue;
                    }
                    let n0 = corner(a);
                    let key = ((n0 as u64) << 2) | axis as u64;
                    let vertex = if let Some(&vertex) = cache.get(&key) {
                        vertex
                    } else {
                        if positions.len() >= MAX_POINTS {
                            continue;
                        }
                        let n1 = n0 + strides[axis];
                        let v0 = values[n0];
                        let v1 = values[n1];
                        let mut t = (threshold - v0) / (v1 - v0);
                        if !t.is_finite() {
                            t = 0.5;
                        }
                        t = t.clamp(1e-3, 1.0 - 1e-3);
                        let gx = n0 % nx;
                        let gy = (n0 / nx) % ny;
                        let gz = n0 / (nx * ny);
                        let p0 = origin + Vec3::new(gx as f32, gy as f32, gz as f32) * voxel;
                        let step_axis = match axis {
                            0 => Vec3::X,
                            1 => Vec3::Y,
                            _ => Vec3::Z,
                        };
                        let p1 = p0 + step_axis * voxel;
                        let mut p = p0.lerp(p1, t);
                        // Two Newton steps pull the crossing onto the true
                        // iso-surface; the step is clamped so the shared vertex
                        // stays close to its grid edge.
                        for _ in 0..2 {
                            let f = field.sample(p) - threshold;
                            let g = field.gradient(p);
                            let g2 = g.length_squared();
                            if g2 > 1e-12 {
                                let step = g * (f / g2);
                                p -= step.clamp_length_max(voxel * 0.45);
                            }
                        }
                        let id = positions.len() as u32;
                        positions.push(p);
                        cache.insert(key, id);
                        id
                    };
                    edge_vertex[edge] = vertex;
                }

                let mut segments: Vec<(u32, u32)> = Vec::new();
                for face in &CUBE_FACES {
                    let mut crossing = [usize::MAX; 4];
                    let mut count = 0usize;
                    let mut face_average = 0.0;
                    for &c in face {
                        face_average += values[corner(c)];
                    }
                    face_average /= 4.0;
                    for k in 0..4 {
                        let edge = cube_edge_index(face[k], face[(k + 1) % 4]);
                        if edge_vertex[edge] != u32::MAX {
                            crossing[k] = edge;
                            count += 1;
                        }
                    }
                    if count == 2 {
                        let mut ids = Vec::with_capacity(2);
                        for &edge in &crossing {
                            if edge != usize::MAX {
                                ids.push(edge_vertex[edge]);
                            }
                        }
                        if ids[0] != ids[1] {
                            segments.push((ids[0], ids[1]));
                        }
                    } else if count == 4 {
                        // Ambiguous face: the average at the face centre decides
                        // whether the inside or the outside diagonal corners are
                        // isolated. Both neighbouring cells see the same values,
                        // so the pairing matches across the shared face.
                        let center_inside = face_average >= threshold;
                        for k in 0..4 {
                            let c = face[k];
                            if corner_inside[c] != center_inside {
                                let previous = edge_vertex[crossing[(k + 3) % 4]];
                                let next = edge_vertex[crossing[k]];
                                if previous != u32::MAX && next != u32::MAX && previous != next {
                                    segments.push((previous, next));
                                }
                            }
                        }
                    }
                }
                if segments.is_empty() {
                    continue;
                }

                // Chain the face segments into closed loops; each loop becomes
                // one triangle, quad or larger polygon.
                let mut visited = vec![false; segments.len()];
                for start_segment in 0..segments.len() {
                    if visited[start_segment] {
                        continue;
                    }
                    let start = segments[start_segment].0;
                    let mut current = start;
                    let mut segment = start_segment;
                    let mut ring: Vec<u32> = Vec::new();
                    let mut guard = 0usize;
                    loop {
                        guard += 1;
                        if guard > 32 {
                            break;
                        }
                        visited[segment] = true;
                        if ring.last().copied() != Some(current) {
                            ring.push(current);
                        }
                        let (a, b) = segments[segment];
                        let next = if a == current { b } else { a };
                        if next == start {
                            break;
                        }
                        match (0..segments.len()).find(|&candidate| {
                            !visited[candidate]
                                && (segments[candidate].0 == next || segments[candidate].1 == next)
                        }) {
                            Some(candidate) => {
                                current = next;
                                segment = candidate;
                            }
                            None => break,
                        }
                    }
                    if ring.first() == ring.last() {
                        ring.pop();
                    }
                    if ring.len() < 3 {
                        continue;
                    }
                    // Orient the loop so its Newell normal points out of the
                    // solid, which is the direction of decreasing field.
                    let points: Vec<Vec3> = ring
                        .iter()
                        .map(|&vertex| positions[vertex as usize])
                        .collect();
                    let loop_center =
                        points.iter().fold(Vec3::ZERO, |sum, p| sum + *p) / points.len() as f32;
                    let mut normal = Vec3::ZERO;
                    for i in 0..points.len() {
                        let a = points[i] - loop_center;
                        let b = points[(i + 1) % points.len()] - loop_center;
                        normal += a.cross(b);
                    }
                    let gradient = field.gradient(loop_center);
                    if normal.dot(-gradient) < 0.0 {
                        ring.reverse();
                    }
                    polygons.push(ring);
                }
            }
        }
    }

    let mut geo = Geometry::with_capacity(positions.len(), polygons.len() * 2);
    // A cool-to-warm height gradient in Cd gives the untextured viewport,
    // browser view and exports a readable surface colour.
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    for position in &positions {
        min_y = min_y.min(position.y);
        max_y = max_y.max(position.y);
    }
    let height_span = (max_y - min_y).max(1e-4);
    let low_color = Vec3::new(0.08, 0.26, 0.62);
    let mid_color = Vec3::new(0.14, 0.60, 0.56);
    let high_color = Vec3::new(0.96, 0.66, 0.22);
    for position in &positions {
        let normal = -field.gradient(*position).normalize_or_zero();
        let t = ((position.y - min_y) / height_span).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        let color = if t < 0.5 {
            low_color.lerp(mid_color, t * 2.0)
        } else {
            mid_color.lerp(high_color, (t - 0.5) * 2.0)
        };
        geo.add_point(*position, normal, color, 1.0);
    }
    for ring in &polygons {
        geo.add_polygon(ring);
    }
    // Vertices whose gradient vanished (for example at a symmetric saddle) take
    // the area-weighted normal of the faces that touch them.
    let mut accumulated = vec![Vec3::ZERO; positions.len()];
    for triangle in geo.indices.chunks_exact(3) {
        let (a, b, c) = (
            triangle[0] as usize,
            triangle[1] as usize,
            triangle[2] as usize,
        );
        if a >= positions.len() || b >= positions.len() || c >= positions.len() {
            continue;
        }
        let face = (geo.positions[b] - geo.positions[a]).cross(geo.positions[c] - geo.positions[a]);
        accumulated[a] += face;
        accumulated[b] += face;
        accumulated[c] += face;
    }
    for (index, normal) in geo.normals.iter_mut().enumerate() {
        if normal.length_squared() < 0.5 {
            *normal = accumulated[index].normalize_or(Vec3::Y);
        }
    }
    geo
}

// ---- public operator ------------------------------------------------------------

/// Cook the Metaball operator: extract elements from `input`, sum their
/// kernels, polygonise at `threshold` and return one welded quad mesh.
///
/// Returns a readable error for invalid parameters, empty or unsupported
/// input, too fine a grid and fields that never reach the threshold.
pub fn metaball(input: Option<&Geometry>, params: MetaballParams) -> Result<Geometry, String> {
    params.validate()?;
    let geometry = match input {
        Some(geometry) if !geometry.is_empty() => geometry,
        _ => {
            return Err(
                "no input geometry; connect Sphere, scaled Sphere (ellipsoid), Capsule, Grid or Box primitives."
                    .to_string(),
            );
        }
    };
    let elements = extract_elements(geometry, params.radius_scale, params.weight)?;
    if elements.is_empty() {
        return Err("the input geometry produced no metaball elements.".to_string());
    }

    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for element in &elements {
        let (lo, hi) = element.shape.bounds();
        min = min.min(lo);
        max = max.max(hi);
    }
    if !min.is_finite() || !max.is_finite() {
        return Err("the metaball elements have no finite bounds.".to_string());
    }
    let extent = max - min;
    let max_extent = extent.max_element().max(1e-4);
    let first_voxel = max_extent / params.resolution as f32;
    let pad = params.padding * max_extent + 2.0 * first_voxel;
    min -= Vec3::splat(pad);
    max += Vec3::splat(pad);
    let span = max - min;
    let voxel = span.max_element() / params.resolution as f32;
    if !voxel.is_finite() || voxel <= 1e-6 {
        return Err("the field bounds are too small to voxelise.".to_string());
    }
    let dims = [
        (span.x / voxel).ceil() as usize + 1,
        (span.y / voxel).ceil() as usize + 1,
        (span.z / voxel).ceil() as usize + 1,
    ];
    let cells = dims[0].saturating_mul(dims[1]).saturating_mul(dims[2]);
    if cells > MAX_CELLS {
        return Err(format!(
            "resolution {} needs {cells} field samples for this field extent (limit {MAX_CELLS}); lower Resolution or Radius scale.",
            params.resolution
        ));
    }
    let grid_span = Vec3::new(
        (dims[0] - 1) as f32,
        (dims[1] - 1) as f32,
        (dims[2] - 1) as f32,
    ) * voxel;
    let origin = min - (grid_span - span) * 0.5;
    let field = Field {
        elements,
        kernel: params.kernel,
        eps: voxel * 0.5,
    };
    let mut out = polygonise(&field, params.threshold, origin, voxel, dims);
    if out.tri_count() == 0 {
        return Err(format!(
            "the field never reaches the threshold {:.3}; raise a weight or radius, or lower Threshold.",
            params.threshold
        ));
    }
    let quads = out
        .topology
        .as_ref()
        .map(|topology| {
            topology
                .prims
                .iter()
                .filter(|prim| prim.points.len() == 4)
                .count()
        })
        .unwrap_or(0);
    out.detail_attributes.floats.insert(
        "metaball_elements".to_string(),
        vec![field.elements.len() as f32],
    );
    out.detail_attributes
        .floats
        .insert("metaball_samples".to_string(), vec![cells as f32]);
    out.detail_attributes
        .floats
        .insert("metaball_quads".to_string(), vec![quads as f32]);
    out.detail_attributes
        .floats
        .insert("metaball_threshold".to_string(), vec![params.threshold]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry;
    use glam::{Mat4, Vec2};

    fn sphere(radius: f32) -> Geometry {
        geometry::sphere_mesh(radius, 20)
    }

    fn translated(geometry: &Geometry, offset: Vec3) -> Geometry {
        geometry.transformed(Mat4::from_translation(offset), Vec3::ONE)
    }

    fn scaled(geometry: &Geometry, scale: Vec3) -> Geometry {
        geometry.transformed(Mat4::from_scale(scale), Vec3::ONE)
    }

    fn merged(parts: &[Geometry]) -> Geometry {
        let mut out = Geometry::new();
        for part in parts {
            out.append(part);
        }
        out
    }

    /// Every undirected edge of the triangle stream must be shared by exactly
    /// two triangles for a closed manifold surface.
    fn manifold_edge_report(geometry: &Geometry) -> (usize, usize) {
        let mut edges: HashMap<(u32, u32), usize> = HashMap::new();
        for triangle in geometry.indices.chunks_exact(3) {
            for (a, b) in [
                (triangle[0], triangle[1]),
                (triangle[1], triangle[2]),
                (triangle[2], triangle[0]),
            ] {
                let key = (a.min(b), a.max(b));
                *edges.entry(key).or_default() += 1;
            }
        }
        let bad = edges.values().filter(|count| **count != 2).count();
        (edges.len(), bad)
    }

    fn quad_count(geometry: &Geometry) -> usize {
        geometry
            .topology
            .as_ref()
            .map(|topology| {
                topology
                    .prims
                    .iter()
                    .filter(|prim| prim.points.len() == 4)
                    .count()
            })
            .unwrap_or(0)
    }

    #[test]
    fn kernels_are_compact_normalised_and_monotonic() {
        for k in 0..KERNEL_OPTIONS.len() {
            assert!((kernel(k, 0.0) - 1.0).abs() < 1e-5, "kernel {k} at 0");
            assert_eq!(kernel(k, 1.0), 0.0, "kernel {k} at the support edge");
            assert_eq!(kernel(k, 1.5), 0.0, "kernel {k} outside the support");
            let mut previous = 1.0;
            for step in 1..=100 {
                let x = step as f32 / 100.0;
                let value = kernel(k, x);
                assert!((0.0..=1.0).contains(&value), "kernel {k} at {x}: {value}");
                assert!(value <= previous + 1e-6, "kernel {k} must fall at {x}");
                previous = value;
            }
            let ratio = kernel_surface_ratio(k, 0.5);
            assert!(
                (kernel(k, ratio) - 0.5).abs() < 1e-4,
                "kernel {k} ratio {ratio} solves threshold 0.5"
            );
        }
    }

    #[test]
    fn sphere_matches_the_analytic_iso_radius() {
        let input = sphere(1.0);
        for k in [
            KERNEL_WYVILL,
            KERNEL_BLINN,
            KERNEL_QUADRATIC,
            KERNEL_INVERSE,
        ] {
            let params = MetaballParams {
                kernel: k,
                threshold: 0.5,
                resolution: 44,
                radius_scale: 1.0,
                weight: 1.0,
                padding: 0.15,
            };
            let out = metaball(Some(&input), params).expect("sphere metaball");
            let expected = kernel_surface_ratio(k, 0.5);
            let mut max_error = 0.0f32;
            for (position, normal) in out.positions.iter().zip(&out.normals) {
                let radius = position.length();
                max_error = max_error.max((radius - expected).abs());
                let outward = position.normalize_or(Vec3::Z);
                assert!(
                    normal.dot(outward) > 0.97,
                    "kernel {k}: normal {normal:?} at {position:?}"
                );
                assert!((normal.length() - 1.0).abs() < 1e-4, "unit normal");
            }
            assert!(
                max_error < 0.02,
                "kernel {k}: radius error {max_error} (expected {expected})"
            );
            let (edges, bad) = manifold_edge_report(&out);
            assert!(edges > 100, "kernel {k}: {edges} edges");
            assert_eq!(
                bad, 0,
                "kernel {k}: {bad} edges are not shared by two faces"
            );
            let quads = quad_count(&out);
            assert!(quads > 0, "kernel {k}: marching cubes emits quads");
            let prims = out.logical_prim_count();
            assert!(
                quads * 3 >= prims,
                "kernel {k}: {quads} quads of {prims} primitives"
            );
            let bounds = out.bounds();
            assert!(bounds.max.x > expected * 0.95);
            assert!((bounds.min.x + expected).abs() < 0.03);
        }
    }

    #[test]
    fn all_five_element_shapes_are_recognised_and_blended() {
        let ball = translated(&sphere(0.55), Vec3::new(-1.5, 0.4, 0.0));
        let ellipsoid = translated(
            &scaled(&sphere(0.5), Vec3::new(1.3, 0.7, 0.9)),
            Vec3::new(0.0, 0.4, 0.0),
        );
        let capsule = translated(
            &geometry::capsule_mesh(0.3, 0.9, 16),
            Vec3::new(1.6, 0.4, 0.0),
        );
        let plane = translated(
            &geometry::grid_mesh(Vec2::new(1.4, 1.0), 4),
            Vec3::new(0.2, -0.6, 1.6),
        );
        let box_geo = translated(
            &geometry::box_mesh(Vec3::new(0.9, 0.7, 0.8), 1),
            Vec3::new(-1.3, 0.3, 1.7),
        );
        let input = merged(&[ball, ellipsoid, capsule, plane, box_geo]);
        let elements = extract_elements(&input, 1.0, 1.0).expect("five elements");
        assert_eq!(elements.len(), 5, "one element per primitive");
        let kinds: Vec<&str> = elements.iter().map(|e| e.shape.kind_name()).collect();
        assert_eq!(kinds.iter().filter(|k| **k == "sphere").count(), 1);
        assert_eq!(kinds.iter().filter(|k| **k == "ellipsoid").count(), 1);
        assert_eq!(kinds.iter().filter(|k| **k == "capsule").count(), 1);
        assert_eq!(kinds.iter().filter(|k| **k == "plane").count(), 1);
        assert_eq!(kinds.iter().filter(|k| **k == "box").count(), 1);
        for element in &elements {
            println!("{:?}", element.shape);
            assert!((element.weight - 1.0).abs() < 1e-5);
        }
        let params = MetaballParams {
            resolution: 44,
            padding: 0.12,
            ..params_default()
        };
        let out = metaball(Some(&input), params).expect("blended metaball");
        assert!(out.point_count() > 1000, "points {}", out.point_count());
        assert!(quad_count(&out) > 100, "quads {}", quad_count(&out));
        let (_, bad) = manifold_edge_report(&out);
        assert_eq!(bad, 0, "every edge shared by two faces");
        assert!(out.positions.iter().all(|p| p.is_finite()), "finite points");
        assert_eq!(out.detail_attributes.floats["metaball_elements"][0], 5.0);
        // The plane lies far from the ball cluster, so the mesh spans both.
        let bounds = out.bounds();
        assert!(bounds.max.z > 1.3, "plane at z 1.6 is part of the mesh");
        assert!(bounds.min.x < -1.4, "ball at x -1.5 is part of the mesh");
    }

    fn params_default() -> MetaballParams {
        MetaballParams::default()
    }

    #[test]
    fn individual_shapes_match_their_geometric_size() {
        let ratio = kernel_surface_ratio(KERNEL_WYVILL, 0.5);
        let params = MetaballParams {
            resolution: 36,
            padding: 0.2,
            ..params_default()
        };

        let box_geo = geometry::box_mesh(Vec3::new(1.2, 0.8, 1.0), 1);
        let box_out = metaball(Some(&box_geo), params).expect("box metaball");
        let bounds = box_out.bounds();
        let half = Vec3::new(0.6, 0.4, 0.5);
        let reach = 0.25 * 0.4;
        assert!(
            (bounds.max.x - (0.6 + reach * ratio)).abs() < 0.08,
            "box x max {}",
            bounds.max.x
        );
        assert!(
            (bounds.max.y - (0.4 + reach * ratio)).abs() < 0.08,
            "box y max {}",
            bounds.max.y
        );
        assert!(bounds.min.z < -half.z * 0.9);
        assert_eq!(manifold_edge_report(&box_out).1, 0);

        let plane_geo = geometry::grid_mesh(Vec2::new(1.5, 1.0), 4);
        let plane_out = metaball(Some(&plane_geo), params).expect("plane metaball");
        let bounds = plane_out.bounds();
        let reach = 0.35 * 0.5;
        assert!(
            (bounds.max.y - reach * ratio).abs() < 0.06,
            "plane half thickness {}",
            bounds.max.y
        );
        assert!(
            (bounds.max.x - (0.75 + reach * ratio)).abs() < 0.15,
            "plane x max {}",
            bounds.max.x
        );
        assert_eq!(manifold_edge_report(&plane_out).1, 0);

        let capsule_geo = geometry::capsule_mesh(0.35, 1.0, 16);
        let capsule_out = metaball(Some(&capsule_geo), params).expect("capsule metaball");
        let bounds = capsule_out.bounds();
        let tip = 0.5 + 0.35 * ratio;
        assert!(
            (bounds.max.y - tip).abs() < 0.06,
            "capsule tip {} vs {tip}",
            bounds.max.y
        );
        assert!(
            (bounds.max.x - 0.35 * ratio).abs() < 0.05,
            "capsule radius {}",
            bounds.max.x
        );
        assert_eq!(manifold_edge_report(&capsule_out).1, 0);

        let ellipsoid_geo = scaled(&sphere(0.6), Vec3::new(1.5, 0.8, 1.0));
        let ellipsoid_out = metaball(Some(&ellipsoid_geo), params).expect("ellipsoid metaball");
        let bounds = ellipsoid_out.bounds();
        assert!(
            (bounds.max.x - 0.9 * ratio).abs() < 0.06,
            "ellipsoid x {}",
            bounds.max.x
        );
        assert!(
            (bounds.max.y - 0.48 * ratio).abs() < 0.05,
            "ellipsoid y {}",
            bounds.max.y
        );
        assert_eq!(manifold_edge_report(&ellipsoid_out).1, 0);
    }

    #[test]
    fn negative_weights_cut_a_hole_and_weights_change_size() {
        let base = sphere(1.0);
        // A positive sphere only: the centre is solid and the cutter's spot is
        // far inside the surface.
        let positive = metaball(Some(&base), params_default()).expect("base metaball");
        // A sphere of radius 1 with the Wyvill kernel at threshold 0.5 has its
        // iso-surface at radius 0.5, so the point (0.55, 0, 0) sits just
        // outside the surface.
        let cutter_center = Vec3::new(0.55, 0.0, 0.0);
        let nearest_before = positive
            .positions
            .iter()
            .map(|p| p.distance(cutter_center))
            .fold(f32::INFINITY, f32::min);
        assert!(
            nearest_before < 0.12,
            "the uncut surface nearly touches {cutter_center:?}: {nearest_before}"
        );

        // A negative sphere overlapping the surface cuts a deep dent: the new
        // surface moves away from the cutter centre wherever it used to be.
        let cutter = translated(&sphere(0.5), cutter_center);
        let mut cut = base.clone();
        cut.prim_attributes
            .floats
            .insert("weight".to_string(), vec![1.0; cut.prim_storage_count()]);
        let mut cutter_cut = cutter.clone();
        cutter_cut.prim_attributes.floats.insert(
            "weight".to_string(),
            vec![-1.5; cutter_cut.prim_storage_count()],
        );
        let input = merged(&[cut, cutter_cut]);
        let cut_out = metaball(Some(&input), params_default()).expect("cut metaball");
        let nearest_after = cut_out
            .positions
            .iter()
            .map(|p| p.distance(cutter_center))
            .fold(f32::INFINITY, f32::min);
        assert!(
            nearest_after > nearest_before + 0.15,
            "the negative element carves the surface away from the cutter: {nearest_after} vs {nearest_before}"
        );
        assert_eq!(manifold_edge_report(&cut_out).1, 0);
        // The mesh is still one connected solid with the dent carved out of it,
        // and the origin stays solid.
        let elements = extract_elements(&input, 1.0, 1.0).expect("cut elements");
        let field = Field {
            elements,
            kernel: KERNEL_WYVILL,
            eps: 1e-3,
        };
        assert!(
            field.sample(Vec3::ZERO) >= 0.5,
            "origin stays inside the solid: {}",
            field.sample(Vec3::ZERO)
        );
        assert!(
            field.sample(cutter_center) < 0.5,
            "the cutter centre is carved out: {}",
            field.sample(cutter_center)
        );
        assert!(
            field.sample(Vec3::new(-0.3, 0.0, 0.0)) >= 0.5,
            "the far side of the ball stays solid"
        );
        // A negative weight -2 inside a positive ball makes the centre empty.
        let inner = sphere(0.35);
        let mut inner_w = inner.clone();
        inner_w.prim_attributes.floats.insert(
            "weight".to_string(),
            vec![-2.0; inner_w.prim_storage_count()],
        );
        let mut outer_w = base.clone();
        outer_w.prim_attributes.floats.insert(
            "weight".to_string(),
            vec![1.0; outer_w.prim_storage_count()],
        );
        let hollow = merged(&[outer_w, inner_w]);
        let hollow_elements = extract_elements(&hollow, 1.0, 1.0).expect("hollow elements");
        assert_eq!(hollow_elements.len(), 2);
        let hollow_field = Field {
            elements: hollow_elements,
            kernel: KERNEL_WYVILL,
            eps: 1e-3,
        };
        assert!(
            hollow_field.sample(Vec3::ZERO) < 0.5,
            "the negative core empties the centre: {}",
            hollow_field.sample(Vec3::ZERO)
        );

        // Weight scale: doubling the weight makes a single sphere larger.
        let small = metaball(
            Some(&base),
            MetaballParams {
                weight: 1.0,
                ..params_default()
            },
        )
        .expect("weight 1");
        let large = metaball(
            Some(&base),
            MetaballParams {
                weight: 2.0,
                ..params_default()
            },
        )
        .expect("weight 2");
        assert!(
            large.bounds().max.x > small.bounds().max.x + 0.08,
            "weight 2 radius {} vs weight 1 radius {}",
            large.bounds().max.x,
            small.bounds().max.x
        );
    }

    #[test]
    fn resolution_controls_the_grid_and_invalid_settings_report_errors() {
        let base = sphere(1.0);
        let low = metaball(
            Some(&base),
            MetaballParams {
                resolution: 18,
                ..params_default()
            },
        )
        .expect("low resolution");
        let high = metaball(
            Some(&base),
            MetaballParams {
                resolution: 40,
                ..params_default()
            },
        )
        .expect("high resolution");
        assert!(
            high.tri_count() > low.tri_count() * 3 / 2,
            "high {} tris vs low {} tris",
            high.tri_count(),
            low.tri_count()
        );
        assert!(
            high.detail_attributes.floats["metaball_samples"][0]
                > low.detail_attributes.floats["metaball_samples"][0]
        );

        let bad = |params: MetaballParams| metaball(Some(&base), params).unwrap_err();
        assert!(
            bad(MetaballParams {
                threshold: 0.0,
                ..params_default()
            })
            .contains("threshold")
        );
        assert!(
            bad(MetaballParams {
                threshold: f32::NAN,
                ..params_default()
            })
            .contains("threshold")
        );
        assert!(
            bad(MetaballParams {
                resolution: 0,
                ..params_default()
            })
            .contains("resolution")
        );
        assert!(
            bad(MetaballParams {
                resolution: 500,
                ..params_default()
            })
            .contains("resolution")
        );
        assert!(
            bad(MetaballParams {
                radius_scale: 0.0,
                ..params_default()
            })
            .contains("radius scale")
        );
        assert!(
            bad(MetaballParams {
                weight: f32::NAN,
                ..params_default()
            })
            .contains("weight")
        );
        assert!(
            bad(MetaballParams {
                padding: -1.0,
                ..params_default()
            })
            .contains("padding")
        );
        assert!(
            bad(MetaballParams {
                kernel: 9,
                ..params_default()
            })
            .contains("kernel")
        );
        assert!(
            metaball(None, params_default())
                .unwrap_err()
                .contains("no input")
        );
        let empty = Geometry::new();
        assert!(metaball(Some(&empty), params_default()).is_err());
        let high_threshold = metaball(
            Some(&base),
            MetaballParams {
                threshold: 3.0,
                ..params_default()
            },
        )
        .unwrap_err();
        assert!(
            high_threshold.contains("threshold"),
            "field below threshold: {high_threshold}"
        );
        let torus = geometry::torus_mesh(1.0, 0.3, 32, 12);
        let unsupported = metaball(Some(&torus), params_default()).unwrap_err();
        assert!(
            unsupported.contains("not a sphere, ellipsoid, capsule, plane or box"),
            "{unsupported}"
        );
    }

    #[test]
    fn points_make_spheres_and_zero_weight_is_reported() {
        let points = geometry::add_mesh("0 0 0 1.2 0 0", false);
        let elements = extract_elements(&points, 1.0, 1.0).expect("point spheres");
        assert_eq!(elements.len(), 2);
        assert!(
            matches!(elements[0].shape, Shape::Sphere { radius, .. } if (radius - 0.5).abs() < 1e-5)
        );
        let mut weighted = points.clone();
        weighted
            .attributes
            .floats
            .insert("radius".to_string(), vec![0.4, 0.6]);
        weighted
            .attributes
            .floats
            .insert("weight".to_string(), vec![1.0, -1.0]);
        let elements = extract_elements(&weighted, 1.0, 1.0).expect("weighted points");
        assert!((elements[0].weight - 1.0).abs() < 1e-5);
        assert!((elements[1].weight + 1.0).abs() < 1e-5);
        assert!(
            matches!(elements[1].shape, Shape::Sphere { radius, .. } if (radius - 0.6).abs() < 1e-5)
        );
        let out = metaball(Some(&points), params_default()).expect("two point metaballs");
        assert_eq!(manifold_edge_report(&out).1, 0);
        assert_eq!(out.detail_attributes.floats["metaball_elements"][0], 2.0);
        // Weight zero comes from unset columns (Merge pads missing columns
        // with zero), so it defaults back to 1.0; a global Weight of zero still
        // switches every element off and reports why.
        let mut zero = weighted;
        zero.attributes
            .floats
            .insert("weight".to_string(), vec![0.0, 0.0]);
        let with_zero = extract_elements(&zero, 1.0, 1.0).expect("zero means unset");
        assert!(with_zero.iter().all(|e| (e.weight - 1.0).abs() < 1e-5));
        let err = metaball(
            Some(&points),
            MetaballParams {
                weight: 0.0,
                ..params_default()
            },
        )
        .unwrap_err();
        assert!(
            err.contains("weight zero") || err.contains("no usable"),
            "{err}"
        );
    }

    #[test]
    fn metaball_sop_cooks_and_exports_mesh_quads_and_normals() {
        let input = merged(&[
            sphere(0.9),
            translated(
                &geometry::box_mesh(Vec3::new(0.6, 0.5, 0.6), 1),
                Vec3::new(0.8, 0.2, 0.0),
            ),
        ]);
        let values = crate::nodes::defaults(crate::nodes::NodeKind::Metaball);
        let out =
            crate::nodes::evaluate(crate::nodes::NodeKind::Metaball, &[Some(&input)], &values);
        assert!(
            out.point_count() > 200,
            "SOP output points {}",
            out.point_count()
        );
        assert!(quad_count(&out) > 50);
        assert_eq!(manifold_edge_report(&out).1, 0);
        assert_eq!(out.detail_attributes.floats["metaball_elements"][0], 2.0);
        assert!(!out.attributes.floats.contains_key("object_id"));
        assert!(out.positions.iter().all(|p| p.is_finite()));

        // OBJ writes vertices, normals and faces for every render triangle.
        let obj = crate::nodes::to_obj(&out, "metaball");
        let vn = obj.lines().filter(|line| line.starts_with("vn ")).count();
        let faces = obj.lines().filter(|line| line.starts_with("f ")).count();
        assert_eq!(vn, out.point_count());
        assert_eq!(faces, out.tri_count());
        assert!(
            obj.lines()
                .any(|line| line.starts_with("f ") && line.contains("//"))
        );

        // glTF JSON and GLB carry POSITION and NORMAL accessors and the mesh.
        let gltf = crate::geometry_types::gltf_json_with(&out, None).expect("gltf");
        assert!(gltf.contains("\"NORMAL\""), "gltf has normals");
        assert!(gltf.contains("\"POSITION\""));
        let document: serde_json::Value = serde_json::from_str(&gltf).expect("gltf json");
        let accessors = document["accessors"].as_array().expect("accessors");
        let position_accessor = document["meshes"][0]["primitives"][0]["attributes"]["POSITION"]
            .as_u64()
            .expect("POSITION accessor index");
        assert_eq!(
            accessors[position_accessor as usize]["count"]
                .as_u64()
                .unwrap() as usize,
            out.point_count()
        );
        let glb = crate::geometry_types::gltf_glb_with(&out, None).expect("glb");
        assert_eq!(&glb[..4], b"glTF");

        // .bgeo round trip keeps points, normals, logical quads and attributes.
        let bytes = crate::bgeo::encode(&out, false).expect("bgeo encode");
        let decoded = crate::bgeo::decode(&bytes, false).expect("bgeo decode");
        assert_eq!(decoded.point_count(), out.point_count());
        assert_eq!(decoded.tri_count(), out.tri_count());
        assert_eq!(decoded.normals.len(), out.point_count());
        assert_eq!(decoded.logical_prim_count(), out.logical_prim_count());
        assert_eq!(quad_count(&decoded), quad_count(&out));
        let normals_unit = decoded
            .normals
            .iter()
            .all(|n| (n.length() - 1.0).abs() < 1e-3);
        assert!(normals_unit, "bgeo normals stay unit length");

        // Errors become an empty geometry plus a readable cook message.
        crate::cook::begin("metaball-test");
        let empty_input = Geometry::new();
        let empty = crate::nodes::evaluate(
            crate::nodes::NodeKind::Metaball,
            &[Some(&empty_input)],
            &values,
        );
        crate::cook::end();
        assert!(empty.is_empty());
        assert!(
            crate::cook::error_for("metaball-test")
                .unwrap_or_default()
                .contains("Metaballs:")
        );
    }
}
