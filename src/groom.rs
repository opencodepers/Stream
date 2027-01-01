//! Hair guides and fur grooming.
//!
//! A hair object in Stream is point geometry whose points are grouped into
//! curves by the `curveid` and `curveu` float attributes (0 at the root, 1 at
//! the tip), the same layout the Fur CVEX node reads. Hair Grow adds the groom
//! attributes `width` (per point strand width in world units), `rootuv` (the
//! UV coordinate of the root on the source surface, stored as a vector
//! `(u, v, 0)`) and `guide` (1 for a guide, 0 for an interpolated strand).
//! The geometry carries no polygons: the viewport, the browser view, the
//! still renderer and VEX materials expand the curves into thin ribbons for
//! display through [`ribbon_geometry`].
//!
//! Groom nodes act on whole guides. `group` selects guides (a guide is
//! affected when any of its points is in the group) and `mask` names a float
//! attribute whose value at the root (0..1) scales the effect. Roots stay on
//! the surface except for Hair Width.

use std::cell::RefCell;
use std::collections::BTreeMap;

use glam::{Quat, Vec3};
use noise::NoiseFn;

use crate::geometry::Geometry;
use crate::nodes::Values;

// ---- attribute names ----------------------------------------------------------

pub const A_CURVE_ID: &str = "curveid";
pub const A_CURVE_U: &str = "curveu";
pub const A_WIDTH: &str = "width";
pub const A_ROOT_UV: &str = "rootuv";
pub const A_GUIDE: &str = "guide";
pub const A_MASK: &str = "mask";
/// 1 on hair points, 0 on other geometry (for example a surface merged with hair).
pub const A_HAIR: &str = "hair";

// ---- parameter indices --------------------------------------------------------

// Hair Grow
pub const HG_DENSITY: usize = 0;
pub const HG_SEGMENTS: usize = 1;
pub const HG_LENGTH: usize = 2;
pub const HG_LENGTH_VARIANCE: usize = 3;
pub const HG_WIDTH: usize = 4;
pub const HG_TIP_WIDTH: usize = 5;
pub const HG_LIFT: usize = 6;
pub const HG_DROOP: usize = 7;
pub const HG_SEED: usize = 8;

// Hair Comb
pub const HC_DIRECTION: usize = 0;
pub const HC_STRENGTH: usize = 1;
pub const HC_FALLOFF: usize = 2;
pub const HC_MASK: usize = 3;
pub const HC_GROUP: usize = 4;

// Hair Brush
pub const HB_MODE: usize = 0;
pub const HB_CENTER: usize = 1;
pub const HB_RADIUS: usize = 2;
pub const HB_STRENGTH: usize = 3;
pub const HB_FALLOFF: usize = 4;
pub const HB_MASK: usize = 5;
pub const HB_GROUP: usize = 6;

// Hair Clump
pub const HL_CLUMPS: usize = 0;
pub const HL_STRENGTH: usize = 1;
pub const HL_FALLOFF: usize = 2;
pub const HL_SHAPE: usize = 3;
pub const HL_MASK: usize = 4;
pub const HL_GROUP: usize = 5;

// Hair Frizz
pub const HF_AMPLITUDE: usize = 0;
pub const HF_FREQUENCY: usize = 1;
pub const HF_FALLOFF: usize = 2;
pub const HF_SEED: usize = 3;
pub const HF_MASK: usize = 4;
pub const HF_GROUP: usize = 5;

// Hair Width
pub const HW_WIDTH: usize = 0;
pub const HW_TIP_WIDTH: usize = 1;
pub const HW_MASK: usize = 2;
pub const HW_GROUP: usize = 3;

// Hair Interpolation
pub const HI_HAIR_COUNT: usize = 0;
pub const HI_SEGMENTS: usize = 1;
pub const HI_SEED: usize = 2;
pub const HI_MASK: usize = 3;
pub const HI_GROUP: usize = 4;

// Hair Cache
pub const HCACHE_MODE: usize = 0;
pub const HCACHE_FILE: usize = 1;

// ---- errors and the in-browser cache store ------------------------------------

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Groom caches saved in the browser build, where there is no file system.
    static WEB_CACHES: RefCell<BTreeMap<String, Vec<u8>>> = RefCell::new(BTreeMap::new());
}

pub fn clear_last_error() {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = None);
}

pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|slot| slot.borrow().clone())
}

fn fail(message: impl Into<String>) -> String {
    let message = message.into();
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message.clone()));
    crate::cook::report_current(message.clone());
    message
}

// ---- hair curve helpers --------------------------------------------------------

/// Group the points of a hair object into curves, ordered by curve id and
/// then by `curveu` along each curve.
pub fn read_guides(geometry: &Geometry) -> Result<Vec<Vec<usize>>, String> {
    let count = geometry.positions.len();
    let ids = geometry
        .attributes
        .floats
        .get(A_CURVE_ID)
        .filter(|column| column.len() >= count);
    let us = geometry
        .attributes
        .floats
        .get(A_CURVE_U)
        .filter(|column| column.len() >= count);
    let (Some(ids), Some(us)) = (ids, us) else {
        return Err(format!(
            "the input is not hair: it has no {A_CURVE_ID} and {A_CURVE_U} attributes. Connect Hair Grow or another hair generator."
        ));
    };
    if count == 0 {
        return Ok(Vec::new());
    }
    let hair = geometry
        .attributes
        .floats
        .get(A_HAIR)
        .filter(|column| column.len() >= count);
    let mut groups: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for index in 0..count {
        if let Some(marker) = hair
            && marker[index] <= 0.5
        {
            continue;
        }
        let key = (ids[index] * 1000.0).round() as i64;
        groups.entry(key).or_default().push(index);
    }
    let mut guides: Vec<Vec<usize>> = groups.into_values().collect();
    for guide in &mut guides {
        guide.sort_by(|&a, &b| {
            us[a]
                .partial_cmp(&us[b])
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(&b))
        });
    }
    Ok(guides)
}

fn is_hair(geometry: &Geometry) -> bool {
    geometry.positions.len() > 0
        && geometry.attributes.floats.contains_key(A_CURVE_ID)
        && geometry.attributes.floats.contains_key(A_CURVE_U)
        && geometry.attributes.floats.contains_key(A_WIDTH)
}

/// Per-guide effect weight from the node's `group` selection and `mask`
/// attribute. A guide is selected when any of its points is in the group; the
/// mask value is read at the root point and clamped to 0..1.
fn guide_weights(
    geometry: &Geometry,
    guides: &[Vec<usize>],
    group: &str,
    mask_attr: &str,
) -> Vec<f32> {
    let count = geometry.positions.len();
    let selected = crate::attributes::resolve_group(group, count, &geometry.groups.points);
    let mut in_group = vec![false; count];
    for index in selected {
        if let Some(slot) = in_group.get_mut(index as usize) {
            *slot = true;
        }
    }
    let mask_name = mask_attr.trim();
    let mask = if mask_name.is_empty() {
        None
    } else {
        geometry.attributes.floats.get(mask_name)
    };
    guides
        .iter()
        .map(|guide| {
            if !guide.iter().any(|&point| in_group[point]) {
                return 0.0;
            }
            let weight = match mask {
                Some(column) => guide
                    .first()
                    .and_then(|&point| column.get(point).copied())
                    .unwrap_or(1.0),
                None => 1.0,
            };
            if weight.is_finite() {
                weight.clamp(0.0, 1.0)
            } else {
                1.0
            }
        })
        .collect()
}

/// Hair grooming ops share the same input flow: no input or an empty input
/// returns an empty geometry, and input without hair attributes reports a cook
/// error instead of silently passing through.
fn hair_input(inputs: &[Option<&Geometry>]) -> Option<Geometry> {
    let geometry = inputs.first().copied().flatten()?;
    if geometry.positions.is_empty() {
        return None;
    }
    Some(geometry.clone())
}

fn sample_curve(points: &[Vec3], t: f32) -> Vec3 {
    if points.is_empty() {
        return Vec3::ZERO;
    }
    if points.len() == 1 {
        return points[0];
    }
    let x = t.clamp(0.0, 1.0) * (points.len() - 1) as f32;
    let index = (x.floor() as usize).min(points.len() - 2);
    let f = x - index as f32;
    points[index].lerp(points[index + 1], f)
}

fn sample_scalar(values: &[f32], t: f32, fallback: f32) -> f32 {
    if values.is_empty() {
        return fallback;
    }
    if values.len() == 1 {
        return values[0];
    }
    let x = t.clamp(0.0, 1.0) * (values.len() - 1) as f32;
    let index = (x.floor() as usize).min(values.len() - 2);
    let f = x - index as f32;
    values[index] + (values[index + 1] - values[index]) * f
}

fn guide_points(geometry: &Geometry, guide: &[usize]) -> Vec<Vec3> {
    guide
        .iter()
        .map(|&point| geometry.positions[point])
        .collect()
}

fn write_points(geometry: &mut Geometry, guide: &[usize], points: &[Vec3]) {
    for (&point, value) in guide.iter().zip(points) {
        geometry.positions[point] = *value;
    }
}

fn random_unit(state: &mut u32) -> f32 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *state as f32 / u32::MAX as f32
}

// ---- Hair Grow -----------------------------------------------------------------

/// Grow guide curves from the input surface. `density` is guides per unit area
/// of the input triangles (point-only input grows one guide per point).
#[allow(clippy::too_many_arguments)]
pub fn grow(
    surface: &Geometry,
    density: f32,
    segments: usize,
    length: f32,
    length_variance: f32,
    width: f32,
    tip_width: f32,
    lift: f32,
    droop: f32,
    seed: u32,
) -> Geometry {
    let segments = segments.clamp(2, 64);
    let density = density.clamp(1.0, 20_000.0);
    let length = length.clamp(0.001, 10.0);
    let variance = length_variance.clamp(0.0, 0.9);
    let width = width.clamp(0.0001, 0.5);
    let tip_width = tip_width.clamp(0.0, 0.5);
    let lift = lift.clamp(0.0, 4.0);
    let droop = droop.clamp(0.0, 2.0);

    // Area weighted triangle list for sampling.
    let mut triangles: Vec<(u32, u32, u32, f32)> = Vec::new();
    let mut area = 0.0f32;
    for tri in surface.indices.chunks_exact(3) {
        if tri
            .iter()
            .any(|index| *index as usize >= surface.positions.len())
        {
            continue;
        }
        let a = surface.positions[tri[0] as usize];
        let b = surface.positions[tri[1] as usize];
        let c = surface.positions[tri[2] as usize];
        let tri_area = (b - a).cross(c - a).length() * 0.5;
        if tri_area <= 1e-10 {
            continue;
        }
        area += tri_area;
        triangles.push((tri[0], tri[1], tri[2], area));
    }

    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(97).max(1);
    let mut roots: Vec<(Vec3, Vec3, Vec3, Vec3, Vec3)> = Vec::new(); // position, normal, uv, color, azimuth
    if !triangles.is_empty() {
        let count = ((area * density).round() as usize).clamp(1, 20_000);
        for _ in 0..count {
            let target = random_unit(&mut state) * area;
            let index = triangles
                .partition_point(|triangle| triangle.3 < target)
                .min(triangles.len() - 1);
            let (a, b, c, _) = triangles[index];
            let mut u = random_unit(&mut state);
            let mut v = random_unit(&mut state);
            if u + v > 1.0 {
                u = 1.0 - u;
                v = 1.0 - v;
            }
            let w = 1.0 - u - v;
            let (ia, ib, ic) = (a as usize, b as usize, c as usize);
            let pa = surface.positions[ia];
            let pb = surface.positions[ib];
            let pc = surface.positions[ic];
            let position = pa * w + pb * u + pc * v;
            let face = (pb - pa).cross(pc - pa).normalize_or(Vec3::Y);
            let nrm = |index: usize| {
                surface
                    .normals
                    .get(index)
                    .copied()
                    .filter(|value| value.length_squared() > 1e-8)
                    .unwrap_or(face)
            };
            let normal = (nrm(ia) * w + nrm(ib) * u + nrm(ic) * v).normalize_or(face);
            let uv_column = surface.attributes.vectors.get("uv");
            let uv = uv_column
                .and_then(|column| {
                    let a = column.get(ia).copied()?;
                    let b = column.get(ib).copied()?;
                    let c = column.get(ic).copied()?;
                    Some(a * w + b * u + c * v)
                })
                .unwrap_or(Vec3::new(u, v, 0.0));
            let color = surface.colors.get(ia).copied().unwrap_or(Vec3::ONE) * w
                + surface.colors.get(ib).copied().unwrap_or(Vec3::ONE) * u
                + surface.colors.get(ic).copied().unwrap_or(Vec3::ONE) * v;
            let azimuth = random_unit(&mut state) * std::f32::consts::TAU;
            roots.push((position, normal, uv, color, Vec3::splat(azimuth)));
        }
    } else if !surface.positions.is_empty() {
        for (index, &position) in surface.positions.iter().enumerate() {
            let normal = surface
                .normals
                .get(index)
                .copied()
                .filter(|value| value.length_squared() > 1e-8)
                .unwrap_or(Vec3::Y);
            let uv = Vec3::new(random_unit(&mut state), random_unit(&mut state), 0.0);
            let color = surface.colors.get(index).copied().unwrap_or(Vec3::ONE);
            let azimuth = random_unit(&mut state) * std::f32::consts::TAU;
            roots.push((position, normal, uv, color, Vec3::splat(azimuth)));
        }
    }
    if roots.is_empty() {
        return Geometry::new();
    }

    let guides = roots.len();
    let points = guides * (segments + 1);
    let mut out = Geometry::with_capacity(points, 0);
    let mut curveid = Vec::with_capacity(points);
    let mut curveu = Vec::with_capacity(points);
    let mut widths = Vec::with_capacity(points);
    let mut rootuv = Vec::with_capacity(points);
    let mut guide_flag = Vec::with_capacity(points);
    let mut hair_flag = Vec::with_capacity(points);
    let mut total_length = 0.0f32;
    for (guide, (root, normal, uv, color, azimuth)) in roots.iter().enumerate() {
        let variance_roll = 1.0 + (random_unit(&mut state) * 2.0 - 1.0) * variance;
        let guide_length = (length * variance_roll).max(0.005);
        total_length += guide_length;
        // A lateral bow direction perpendicular to the root normal.
        let azimuth = azimuth.x;
        let reference = if normal.y.abs() > 0.9 {
            Vec3::X
        } else {
            Vec3::Y
        };
        let tangent_a = normal.cross(reference).normalize_or(Vec3::X);
        let tangent_b = normal.cross(tangent_a).normalize_or(Vec3::Z);
        let lateral = tangent_a * azimuth.cos() + tangent_b * azimuth.sin();
        let bow = 0.12 + 0.10 * random_unit(&mut state);
        for step in 0..=segments {
            let t = step as f32 / segments as f32;
            let position = *root
                + *normal * (guide_length * lift * t)
                + Vec3::NEG_Y * (droop * guide_length * 0.5 * t * t)
                + lateral * (bow * guide_length * t * t);
            out.add_point(position, *normal, *color, 1.0);
            curveid.push(guide as f32);
            curveu.push(t);
            widths.push(width + (tip_width - width) * t);
            rootuv.push(Vec3::new(uv.x, uv.y, 0.0));
            guide_flag.push(1.0);
            hair_flag.push(1.0);
        }
    }
    out.attributes
        .floats
        .insert(A_CURVE_ID.to_string(), curveid);
    out.attributes.floats.insert(A_CURVE_U.to_string(), curveu);
    out.attributes.floats.insert(A_WIDTH.to_string(), widths);
    out.attributes.vectors.insert(A_ROOT_UV.to_string(), rootuv);
    out.attributes
        .floats
        .insert(A_GUIDE.to_string(), guide_flag);
    out.attributes.floats.insert(A_HAIR.to_string(), hair_flag);
    out.attributes
        .vectors
        .insert("uv".to_string(), vec![Vec3::ZERO; points]);
    out.detail_attributes
        .floats
        .insert("hair_guides".to_string(), vec![guides as f32]);
    out.detail_attributes
        .floats
        .insert("hair_strands".to_string(), vec![guides as f32]);
    out.detail_attributes
        .floats
        .insert("hair_interpolated".to_string(), vec![0.0]);
    out.detail_attributes
        .floats
        .insert("hair_segments".to_string(), vec![segments as f32]);
    out.detail_attributes.floats.insert(
        "hair_length".to_string(),
        vec![total_length / guides as f32],
    );
    out.detail_attributes
        .floats
        .insert("surface_area".to_string(), vec![area]);
    out
}

pub fn eval_hair_grow(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let Some(surface) = inputs.first().copied().flatten() else {
        fade_cook_error("Hair Grow: connect a surface on the first input.");
        return Geometry::new();
    };
    if surface.positions.is_empty() {
        fade_cook_error("Hair Grow: the input surface is empty.");
        return Geometry::new();
    }
    grow(
        surface,
        p.f(HG_DENSITY),
        p.iv(HG_SEGMENTS).max(2) as usize,
        p.f(HG_LENGTH),
        p.f(HG_LENGTH_VARIANCE),
        p.f(HG_WIDTH),
        p.f(HG_TIP_WIDTH),
        p.f(HG_LIFT),
        p.f(HG_DROOP),
        p.iv(HG_SEED).max(0) as u32,
    )
}

/// Report a message without storing it as the last error of the module.
fn fade_cook_error(message: &str) {
    crate::cook::report_current(message);
}

// ---- Hair Comb -----------------------------------------------------------------

/// Bend every selected guide toward `direction` with a root-to-tip falloff.
/// Every station rotates the tail about the previous station, so segment
/// lengths are kept and the root does not move. `strength` is the tip bend in
/// degrees.
pub fn comb(
    geometry: &Geometry,
    direction: Vec3,
    strength: f32,
    falloff: f32,
    mask_attr: &str,
    group: &str,
) -> Result<Geometry, String> {
    let guides = read_guides(geometry)?;
    let weights = guide_weights(geometry, &guides, group, mask_attr);
    let dir = direction.normalize_or_zero();
    let strength = strength.clamp(0.0, 180.0);
    let falloff = falloff.clamp(0.1, 8.0);
    let mut out = geometry.clone();
    if dir.length_squared() < 1e-8 {
        return Ok(out);
    }
    for (guide_index, guide) in guides.iter().enumerate() {
        let weight = weights[guide_index];
        if weight <= 0.0 || guide.len() < 2 {
            continue;
        }
        let mut points = guide_points(geometry, guide);
        let count = points.len();
        let total = strength.to_radians() * weight;
        for step in 1..count {
            let fraction = step as f32 / (count - 1) as f32;
            let previous = (step - 1) as f32 / (count - 1) as f32;
            let angle = total * (fraction.powf(falloff) - previous.powf(falloff));
            if angle.abs() < 1e-6 {
                continue;
            }
            let tangent = (points[step] - points[step - 1]).normalize_or_zero();
            if tangent.length_squared() < 1e-8 {
                continue;
            }
            let perpendicular = dir - tangent * dir.dot(tangent);
            if perpendicular.length_squared() < 1e-8 {
                continue;
            }
            let axis = tangent.cross(perpendicular).normalize_or_zero();
            if axis.length_squared() < 1e-8 {
                continue;
            }
            let rotation = Quat::from_axis_angle(axis, angle);
            let pivot = points[step - 1];
            for point in &mut points[step..] {
                *point = pivot + rotation * (*point - pivot);
            }
        }
        write_points(&mut out, guide, &points);
    }
    Ok(out)
}

pub fn eval_hair_comb(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let Some(geometry) = hair_input(inputs) else {
        return Geometry::new();
    };
    match comb(
        &geometry,
        p.v(HC_DIRECTION),
        p.f(HC_STRENGTH),
        p.f(HC_FALLOFF),
        &p.string(HC_MASK),
        &p.string(HC_GROUP),
    ) {
        Ok(out) => out,
        Err(message) => {
            fail(message);
            Geometry::new()
        }
    }
}

// ---- Hair Brush ----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BrushMode {
    Push,
    Pull,
    Smooth,
}

impl BrushMode {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => BrushMode::Pull,
            2 => BrushMode::Smooth,
            _ => BrushMode::Push,
        }
    }
}

pub fn brush(
    geometry: &Geometry,
    mode: BrushMode,
    center: Vec3,
    radius: f32,
    strength: f32,
    falloff: f32,
    mask_attr: &str,
    group: &str,
) -> Result<Geometry, String> {
    let guides = read_guides(geometry)?;
    let weights = guide_weights(geometry, &guides, group, mask_attr);
    let radius = radius.clamp(0.001, 100.0);
    let strength = strength.clamp(0.0, 1.0);
    let falloff = falloff.clamp(0.1, 8.0);
    let mut out = geometry.clone();
    for (guide_index, guide) in guides.iter().enumerate() {
        let guide_weight = weights[guide_index];
        if guide_weight <= 0.0 || guide.len() < 2 {
            continue;
        }
        let original = guide_points(geometry, guide);
        let count = original.len();
        let mut points = original.clone();
        for step in 1..count {
            let fraction = step as f32 / (count - 1) as f32;
            let ramp = fraction.powf(falloff);
            if ramp <= 0.0 {
                continue;
            }
            let point = original[step];
            let offset = point - center;
            let distance = offset.length();
            if distance >= radius {
                continue;
            }
            let normalized = distance / radius;
            let ball = 1.0 - normalized * normalized;
            let ball = ball * ball;
            let weight = (strength * ball * ramp * guide_weight).clamp(0.0, 1.0);
            if weight <= 0.0 {
                continue;
            }
            match mode {
                BrushMode::Push => {
                    let direction = if distance > 1e-5 {
                        offset / distance
                    } else {
                        Vec3::Y
                    };
                    points[step] = point + direction * radius * weight;
                }
                BrushMode::Pull => {
                    let direction = if distance > 1e-5 {
                        offset / distance
                    } else {
                        Vec3::Y
                    };
                    let step_length = (radius * weight).min(distance * 0.98);
                    points[step] = point - direction * step_length;
                }
                BrushMode::Smooth => {
                    let previous = original[step - 1];
                    let next = if step + 1 < count {
                        original[step + 1]
                    } else {
                        original[step - 1]
                    };
                    let average = (previous + next) * 0.5;
                    points[step] = point + (average - point) * weight;
                }
            }
        }
        write_points(&mut out, guide, &points);
    }
    Ok(out)
}

pub fn eval_hair_brush(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let Some(geometry) = hair_input(inputs) else {
        return Geometry::new();
    };
    let mode = BrushMode::from_index(p.iv(HB_MODE).max(0) as usize);
    match brush(
        &geometry,
        mode,
        p.v(HB_CENTER),
        p.f(HB_RADIUS),
        p.f(HB_STRENGTH),
        p.f(HB_FALLOFF),
        &p.string(HB_MASK),
        &p.string(HB_GROUP),
    ) {
        Ok(out) => out,
        Err(message) => {
            fail(message);
            Geometry::new()
        }
    }
}

// ---- Hair Clump ----------------------------------------------------------------

/// Pull guides toward the shape of nearby clump guides. `clumps` is the number
/// of clump centres spread over the roots (farthest point sampling), `strength`
/// the tip pull (0..1), `falloff` the root-to-tip ramp exponent and `shape`
/// blends the target from a straight cone to the clump guide's own curve.
pub fn clump(
    geometry: &Geometry,
    clumps: usize,
    strength: f32,
    falloff: f32,
    shape: f32,
    mask_attr: &str,
    group: &str,
) -> Result<Geometry, String> {
    let guides = read_guides(geometry)?;
    let weights = guide_weights(geometry, &guides, group, mask_attr);
    let clumps = clumps.clamp(1, 256);
    let strength = strength.clamp(0.0, 1.0);
    let falloff = falloff.clamp(0.1, 8.0);
    let shape = shape.clamp(0.0, 1.0);
    let mut out = geometry.clone();
    let count = guides.len();
    if count == 0 || strength <= 0.0 {
        return Ok(out);
    }
    let curves: Vec<Vec<Vec3>> = guides
        .iter()
        .map(|guide| guide_points(geometry, guide))
        .collect();
    let roots: Vec<Vec3> = curves
        .iter()
        .map(|curve| curve.first().copied().unwrap_or(Vec3::ZERO))
        .collect();
    // Farthest point sampling keeps clump centres spread over the surface.
    let mut representatives: Vec<usize> = vec![0];
    let mut nearest: Vec<f32> = roots
        .iter()
        .map(|root| root.distance_squared(roots[0]))
        .collect();
    while representatives.len() < clumps.min(count) {
        let (next, distance) =
            nearest
                .iter()
                .copied()
                .enumerate()
                .fold((0usize, -1.0f32), |best, (index, value)| {
                    if value > best.1 { (index, value) } else { best }
                });
        if distance <= 1e-12 {
            break;
        }
        representatives.push(next);
        for (index, root) in roots.iter().enumerate() {
            nearest[index] = nearest[index].min(root.distance_squared(roots[next]));
        }
    }
    let assignment: Vec<usize> = roots
        .iter()
        .map(|root| {
            representatives
                .iter()
                .copied()
                .min_by(|&a, &b| {
                    roots[a]
                        .distance_squared(*root)
                        .partial_cmp(&roots[b].distance_squared(*root))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap_or(0)
        })
        .collect();
    for (guide_index, guide) in guides.iter().enumerate() {
        let weight = weights[guide_index];
        if weight <= 0.0 || guide.len() < 2 {
            continue;
        }
        let representative = assignment[guide_index];
        let target_curve = &curves[representative];
        let target_tip = target_curve
            .last()
            .copied()
            .unwrap_or(roots[representative]);
        let root = roots[guide_index];
        let mut points = curves[guide_index].clone();
        let stations = points.len();
        for step in 1..stations {
            let t = step as f32 / (stations - 1) as f32;
            let target_point = sample_curve(target_curve, t);
            let cone = root.lerp(target_tip, t);
            let target = cone.lerp(target_point, shape);
            let blend = (strength * weight * t.powf(falloff)).clamp(0.0, 1.0);
            points[step] = points[step].lerp(target, blend);
        }
        write_points(&mut out, guide, &points);
    }
    Ok(out)
}

pub fn eval_hair_clump(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let Some(geometry) = hair_input(inputs) else {
        return Geometry::new();
    };
    match clump(
        &geometry,
        p.iv(HL_CLUMPS).max(1) as usize,
        p.f(HL_STRENGTH),
        p.f(HL_FALLOFF),
        p.f(HL_SHAPE),
        &p.string(HL_MASK),
        &p.string(HL_GROUP),
    ) {
        Ok(out) => out,
        Err(message) => {
            fail(message);
            Geometry::new()
        }
    }
}

// ---- Hair Frizz ----------------------------------------------------------------

/// Add coherent Perlin noise along each selected guide, growing from zero at
/// the root to `amplitude` at the tip.
pub fn frizz(
    geometry: &Geometry,
    amplitude: f32,
    frequency: f32,
    falloff: f32,
    seed: u32,
    mask_attr: &str,
    group: &str,
) -> Result<Geometry, String> {
    let guides = read_guides(geometry)?;
    let weights = guide_weights(geometry, &guides, group, mask_attr);
    let amplitude = amplitude.clamp(0.0, 2.0);
    let frequency = frequency.clamp(0.05, 100.0);
    let falloff = falloff.clamp(0.1, 8.0);
    let mut out = geometry.clone();
    if amplitude <= 0.0 {
        return Ok(out);
    }
    let perlin_x = noise::Perlin::new(seed.wrapping_mul(3).wrapping_add(11));
    let perlin_y = noise::Perlin::new(seed.wrapping_mul(3).wrapping_add(29));
    let perlin_z = noise::Perlin::new(seed.wrapping_mul(3).wrapping_add(47));
    for (guide_index, guide) in guides.iter().enumerate() {
        let weight = weights[guide_index];
        if weight <= 0.0 || guide.len() < 2 {
            continue;
        }
        let id = guide_index as f64;
        let offset = [id * 13.37 + 1.7, id * 7.13 + 9.2, id * 19.71 + 4.3];
        let mut points = guide_points(geometry, guide);
        let stations = points.len();
        for step in 1..stations {
            let t = step as f32 / (stations - 1) as f32;
            let point = points[step];
            let sample = [
                (point.x * frequency) as f64 + offset[0],
                (point.y * frequency) as f64 + offset[1],
                (point.z * frequency) as f64 + offset[2],
            ];
            let noise = Vec3::new(
                perlin_x.get(sample) as f32,
                perlin_y.get(sample) as f32,
                perlin_z.get(sample) as f32,
            );
            let amount = amplitude * weight * t.powf(falloff);
            points[step] = point + noise * amount;
        }
        write_points(&mut out, guide, &points);
    }
    Ok(out)
}

pub fn eval_hair_frizz(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let Some(geometry) = hair_input(inputs) else {
        return Geometry::new();
    };
    match frizz(
        &geometry,
        p.f(HF_AMPLITUDE),
        p.f(HF_FREQUENCY),
        p.f(HF_FALLOFF),
        p.iv(HF_SEED).max(0) as u32,
        &p.string(HF_MASK),
        &p.string(HF_GROUP),
    ) {
        Ok(out) => out,
        Err(message) => {
            fail(message);
            Geometry::new()
        }
    }
}

// ---- Hair Width ----------------------------------------------------------------

/// Set the per-point `width` attribute of each selected guide, tapering from
/// `width` at the root to `tip_width` at the tip.
pub fn width(
    geometry: &Geometry,
    width: f32,
    tip_width: f32,
    mask_attr: &str,
    group: &str,
) -> Result<Geometry, String> {
    let guides = read_guides(geometry)?;
    let weights = guide_weights(geometry, &guides, group, mask_attr);
    let width = width.clamp(0.0001, 0.5);
    let tip_width = tip_width.clamp(0.0001, 0.5);
    let mut out = geometry.clone();
    let count = geometry.positions.len();
    let existing = geometry
        .attributes
        .floats
        .get(A_WIDTH)
        .cloned()
        .unwrap_or_else(|| vec![width; count]);
    let mut columns = existing;
    columns.resize(count, width);
    for (guide_index, guide) in guides.iter().enumerate() {
        let weight = weights[guide_index];
        if weight <= 0.0 {
            continue;
        }
        let stations = guide.len();
        if stations == 0 {
            continue;
        }
        for (step, &point) in guide.iter().enumerate() {
            let t = if stations > 1 {
                step as f32 / (stations - 1) as f32
            } else {
                0.0
            };
            let target = width + (tip_width - width) * t;
            let current = columns.get(point).copied().unwrap_or(width);
            columns[point] = if weight >= 1.0 {
                target
            } else {
                current + (target - current) * weight
            };
        }
    }
    out.attributes.floats.insert(A_WIDTH.to_string(), columns);
    Ok(out)
}

pub fn eval_hair_width(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let Some(geometry) = hair_input(inputs) else {
        return Geometry::new();
    };
    match width(
        &geometry,
        p.f(HW_WIDTH),
        p.f(HW_TIP_WIDTH),
        &p.string(HW_MASK),
        &p.string(HW_GROUP),
    ) {
        Ok(out) => out,
        Err(message) => {
            fail(message);
            Geometry::new()
        }
    }
}

// ---- Hair Interpolation --------------------------------------------------------

/// Keep the input guides and add interpolated strands until the hair count is
/// reached. New roots are scattered around the guide roots in root UV space and
/// each strand is the inverse-distance weighted average of its nearest guides
/// in that UV space.
pub fn interpolate(
    geometry: &Geometry,
    hair_count: usize,
    segments: usize,
    seed: u32,
    mask_attr: &str,
    group: &str,
) -> Result<Geometry, String> {
    let guides = read_guides(geometry)?;
    if guides.is_empty() {
        return Err("the input has no hair guides to interpolate.".to_string());
    }
    let weights = guide_weights(geometry, &guides, group, mask_attr);
    let segments = segments.clamp(2, 64);
    let stations = segments + 1;
    let guide_count = guides.len();
    let total = hair_count.clamp(1, 50_000).max(guide_count);
    let interpolated = total - guide_count;

    let width_column = geometry.attributes.floats.get(A_WIDTH);
    let rootuv_column = geometry.attributes.vectors.get(A_ROOT_UV);
    // Resample every guide to `stations` points plus width, normal, colour and
    // root UV so guides and interpolated strands share one layout.
    struct GuideCurve {
        points: Vec<Vec3>,
        normals: Vec<Vec3>,
        colors: Vec<Vec3>,
        widths: Vec<f32>,
        rootuv: Vec3,
        weight: f32,
    }
    let mut curves: Vec<GuideCurve> = Vec::with_capacity(guide_count);
    for (guide_index, guide) in guides.iter().enumerate() {
        let points = guide_points(geometry, guide);
        let widths: Vec<f32> = guide
            .iter()
            .map(|&point| {
                width_column
                    .and_then(|col| col.get(point).copied())
                    .unwrap_or(0.006)
            })
            .collect();
        let normals: Vec<Vec3> = guide
            .iter()
            .map(|&point| {
                geometry
                    .normals
                    .get(point)
                    .copied()
                    .filter(|value| value.length_squared() > 1e-8)
                    .unwrap_or(Vec3::Y)
            })
            .collect();
        let colors: Vec<Vec3> = guide
            .iter()
            .map(|&point| geometry.colors.get(point).copied().unwrap_or(Vec3::ONE))
            .collect();
        let rootuv = guide
            .first()
            .and_then(|&point| rootuv_column.and_then(|col| col.get(point).copied()))
            .unwrap_or(Vec3::new(
                guide_index as f32 / guide_count.max(1) as f32,
                0.5,
                0.0,
            ));
        let mut resampled_points = Vec::with_capacity(stations);
        let mut resampled_normals = Vec::with_capacity(stations);
        let mut resampled_colors = Vec::with_capacity(stations);
        let mut resampled_widths = Vec::with_capacity(stations);
        for step in 0..stations {
            let t = step as f32 / segments as f32;
            resampled_points.push(sample_curve(&points, t));
            resampled_normals.push(sample_curve(&normals, t).normalize_or(Vec3::Y));
            resampled_colors.push(sample_curve(&colors, t));
            resampled_widths.push(sample_scalar(&widths, t, 0.006));
        }
        curves.push(GuideCurve {
            points: resampled_points,
            normals: resampled_normals,
            colors: resampled_colors,
            widths: resampled_widths,
            rootuv,
            weight: weights[guide_index],
        });
    }

    let point_total = total * stations;
    let mut out = Geometry::with_capacity(point_total, 0);
    let mut curveid = Vec::with_capacity(point_total);
    let mut curveu = Vec::with_capacity(point_total);
    let mut widths = Vec::with_capacity(point_total);
    let mut rootuv = Vec::with_capacity(point_total);
    let mut guide_flag = Vec::with_capacity(point_total);
    let mut hair_flag = Vec::with_capacity(point_total);
    let mut uv_column = Vec::with_capacity(point_total);

    let mut push_strand = |out: &mut Geometry,
                           id: usize,
                           points: &[Vec3],
                           normals: &[Vec3],
                           colors: &[Vec3],
                           strand_widths: &[f32],
                           uv: Vec3,
                           is_guide: bool,
                           curveid: &mut Vec<f32>,
                           curveu: &mut Vec<f32>,
                           widths: &mut Vec<f32>,
                           rootuv: &mut Vec<Vec3>,
                           guide_flag: &mut Vec<f32>,
                           hair_flag: &mut Vec<f32>,
                           uv_column: &mut Vec<Vec3>| {
        for step in 0..stations {
            out.add_point(points[step], normals[step], colors[step], 1.0);
            curveid.push(id as f32);
            curveu.push(step as f32 / segments as f32);
            widths.push(strand_widths[step]);
            rootuv.push(uv);
            guide_flag.push(if is_guide { 1.0 } else { 0.0 });
            hair_flag.push(1.0);
            uv_column.push(Vec3::new(uv.x, step as f32 / segments as f32, 0.0));
        }
    };

    for (index, curve) in curves.iter().enumerate() {
        push_strand(
            &mut out,
            index,
            &curve.points,
            &curve.normals,
            &curve.colors,
            &curve.widths,
            curve.rootuv,
            true,
            &mut curveid,
            &mut curveu,
            &mut widths,
            &mut rootuv,
            &mut guide_flag,
            &mut hair_flag,
            &mut uv_column,
        );
    }

    if interpolated > 0 {
        let neighbours = guide_count.min(4);
        let mut state = seed.wrapping_mul(1_664_525).wrapping_add(37).max(1);
        // Scatter new roots around the guide roots in UV space, within about
        // one guide spacing, so every new strand starts among its neighbours.
        let spacing = 0.45 / (guide_count as f32).sqrt();
        for k in 0..interpolated {
            let anchor = curves
                [(random_unit(&mut state) * guide_count as f32) as usize % guide_count]
                .rootuv;
            let dx = (random_unit(&mut state) * 2.0 - 1.0) * spacing;
            let dy = (random_unit(&mut state) * 2.0 - 1.0) * spacing;
            let target = Vec3::new(
                (anchor.x + dx).clamp(0.0, 1.0),
                (anchor.y + dy).clamp(0.0, 1.0),
                0.0,
            );
            // Nearest guides in root UV space with masked inverse-distance weights.
            let mut order: Vec<(usize, f32)> = curves
                .iter()
                .enumerate()
                .map(|(index, curve)| {
                    let delta = curve.rootuv - target;
                    (index, delta.x * delta.x + delta.y * delta.y)
                })
                .collect();
            order.sort_by(|a, b| {
                a.1.partial_cmp(&b.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.0.cmp(&b.0))
            });
            let mut total_weight = 0.0f32;
            let mut picked: Vec<(usize, f32)> = Vec::new();
            for &(index, distance) in order.iter().take(neighbours) {
                let influence = 1.0 / (distance + 1e-5) * curves[index].weight;
                if influence > 0.0 {
                    picked.push((index, influence));
                    total_weight += influence;
                }
            }
            if total_weight <= 0.0 {
                // Every nearby guide is masked out: fall back to plain IDW so
                // the strand still lands on the guide surface.
                for &(index, distance) in order.iter().take(neighbours) {
                    picked.push((index, 1.0 / (distance + 1e-5)));
                    total_weight += 1.0 / (distance + 1e-5);
                }
            }
            let mut points = Vec::with_capacity(stations);
            let mut normals = Vec::with_capacity(stations);
            let mut colors = Vec::with_capacity(stations);
            let mut strand_widths = Vec::with_capacity(stations);
            for step in 0..stations {
                let mut position = Vec3::ZERO;
                let mut normal = Vec3::ZERO;
                let mut color = Vec3::ZERO;
                let mut width_value = 0.0f32;
                for &(index, influence) in &picked {
                    let weight = influence / total_weight;
                    let curve = &curves[index];
                    position += curve.points[step] * weight;
                    normal += curve.normals[step] * weight;
                    color += curve.colors[step] * weight;
                    width_value += curve.widths[step] * weight;
                }
                points.push(position);
                normals.push(normal.normalize_or(Vec3::Y));
                colors.push(color);
                strand_widths.push(width_value);
            }
            push_strand(
                &mut out,
                guide_count + k,
                &points,
                &normals,
                &colors,
                &strand_widths,
                target,
                false,
                &mut curveid,
                &mut curveu,
                &mut widths,
                &mut rootuv,
                &mut guide_flag,
                &mut hair_flag,
                &mut uv_column,
            );
        }
    }

    out.attributes
        .floats
        .insert(A_CURVE_ID.to_string(), curveid);
    out.attributes.floats.insert(A_CURVE_U.to_string(), curveu);
    out.attributes.floats.insert(A_WIDTH.to_string(), widths);
    out.attributes.vectors.insert(A_ROOT_UV.to_string(), rootuv);
    out.attributes
        .floats
        .insert(A_GUIDE.to_string(), guide_flag);
    out.attributes.floats.insert(A_HAIR.to_string(), hair_flag);
    out.attributes.vectors.insert("uv".to_string(), uv_column);
    out.detail_attributes
        .floats
        .insert("hair_guides".to_string(), vec![guide_count as f32]);
    out.detail_attributes
        .floats
        .insert("hair_strands".to_string(), vec![total as f32]);
    out.detail_attributes
        .floats
        .insert("hair_interpolated".to_string(), vec![interpolated as f32]);
    out.detail_attributes
        .floats
        .insert("hair_segments".to_string(), vec![segments as f32]);
    Ok(out)
}

pub fn eval_hair_interp(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let Some(geometry) = hair_input(inputs) else {
        return Geometry::new();
    };
    match interpolate(
        &geometry,
        p.iv(HI_HAIR_COUNT).max(1) as usize,
        p.iv(HI_SEGMENTS).max(2) as usize,
        p.iv(HI_SEED).max(0) as u32,
        &p.string(HI_MASK),
        &p.string(HI_GROUP),
    ) {
        Ok(out) => out,
        Err(message) => {
            fail(message);
            Geometry::new()
        }
    }
}

// ---- Hair Cache ----------------------------------------------------------------

const CACHE_MAGIC: &[u8; 8] = b"STRGROM1";
const CACHE_VERSION: u32 = 1;

/// Encode a hair object (guides and interpolated strands) into the groom cache
/// byte format: little-endian `STRGROM1`, version, point arrays, attribute
/// columns, point groups, detail attributes and a trailing FNV-1a checksum.
pub fn encode_cache(geometry: &Geometry) -> Vec<u8> {
    let count = geometry.positions.len();
    let mut out = Vec::with_capacity(64 + count * 48);
    out.extend_from_slice(CACHE_MAGIC);
    out.extend_from_slice(&CACHE_VERSION.to_le_bytes());
    out.extend_from_slice(&(count as u32).to_le_bytes());
    let write_vec3 = |out: &mut Vec<u8>, values: &[Vec3]| {
        for value in values {
            out.extend_from_slice(&value.x.to_le_bytes());
            out.extend_from_slice(&value.y.to_le_bytes());
            out.extend_from_slice(&value.z.to_le_bytes());
        }
    };
    let positions: Vec<Vec3> = (0..count)
        .map(|index| geometry.positions.get(index).copied().unwrap_or(Vec3::ZERO))
        .collect();
    let normals: Vec<Vec3> = (0..count)
        .map(|index| geometry.normals.get(index).copied().unwrap_or(Vec3::Y))
        .collect();
    let colors: Vec<Vec3> = (0..count)
        .map(|index| geometry.colors.get(index).copied().unwrap_or(Vec3::ONE))
        .collect();
    write_vec3(&mut out, &positions);
    write_vec3(&mut out, &normals);
    write_vec3(&mut out, &colors);
    for index in 0..count {
        let scale = geometry.pscale.get(index).copied().unwrap_or(1.0);
        out.extend_from_slice(&scale.to_le_bytes());
    }
    let write_name = |out: &mut Vec<u8>, name: &str| {
        let bytes = name.as_bytes();
        out.extend_from_slice(&(bytes.len().min(u16::MAX as usize) as u16).to_le_bytes());
        out.extend_from_slice(&bytes[..bytes.len().min(u16::MAX as usize)]);
    };
    out.extend_from_slice(&(geometry.attributes.floats.len() as u32).to_le_bytes());
    for (name, column) in &geometry.attributes.floats {
        write_name(&mut out, name);
        out.extend_from_slice(&(column.len() as u32).to_le_bytes());
        for value in column {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out.extend_from_slice(&(geometry.attributes.vectors.len() as u32).to_le_bytes());
    for (name, column) in &geometry.attributes.vectors {
        write_name(&mut out, name);
        out.extend_from_slice(&(column.len() as u32).to_le_bytes());
        write_vec3(&mut out, column);
    }
    out.extend_from_slice(&(geometry.attributes.strings.len() as u32).to_le_bytes());
    for (name, column) in &geometry.attributes.strings {
        write_name(&mut out, name);
        out.extend_from_slice(&(column.len() as u32).to_le_bytes());
        for value in column {
            write_name(&mut out, value);
        }
    }
    out.extend_from_slice(&(geometry.groups.points.len() as u32).to_le_bytes());
    for (name, members) in &geometry.groups.points {
        write_name(&mut out, name);
        out.extend_from_slice(&(members.len() as u32).to_le_bytes());
        for member in members {
            out.extend_from_slice(&member.to_le_bytes());
        }
    }
    out.extend_from_slice(&(geometry.detail_attributes.floats.len() as u32).to_le_bytes());
    for (name, column) in &geometry.detail_attributes.floats {
        write_name(&mut out, name);
        out.extend_from_slice(&(column.len() as u32).to_le_bytes());
        for value in column {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out.extend_from_slice(&(geometry.detail_attributes.strings.len() as u32).to_le_bytes());
    for (name, column) in &geometry.detail_attributes.strings {
        write_name(&mut out, name);
        out.extend_from_slice(&(column.len() as u32).to_le_bytes());
        for value in column {
            write_name(&mut out, value);
        }
    }
    let checksum = fnv1a(&out);
    out.extend_from_slice(&checksum.to_le_bytes());
    out
}

fn fnv1a(bytes: &[u8]) -> u32 {
    let mut hash = 2_166_136_261u32;
    for byte in bytes {
        hash ^= *byte as u32;
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(count)
            .ok_or_else(|| "groom cache: truncated file.".to_string())?;
        if end > self.bytes.len() {
            return Err("groom cache: truncated file.".to_string());
        }
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn u32(&mut self) -> Result<u32, String> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn u16(&mut self) -> Result<u16, String> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn vec3(&mut self) -> Result<Vec3, String> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    fn name(&mut self) -> Result<String, String> {
        let len = self.u16()? as usize;
        if len > 1024 {
            return Err("groom cache: attribute name is too long.".to_string());
        }
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec())
            .map_err(|_| "groom cache: attribute name is not UTF-8.".to_string())
    }

    /// Guard a count against the bytes that remain, so a corrupt count cannot
    /// request a huge allocation.
    fn expect(&self, count: usize, unit: usize) -> Result<(), String> {
        let needed = count
            .checked_mul(unit)
            .ok_or_else(|| "groom cache: truncated file.".to_string())?;
        if self.bytes.len().saturating_sub(self.at) < needed {
            return Err("groom cache: truncated file.".to_string());
        }
        Ok(())
    }
}

/// Decode a groom cache. Every count is range checked against the remaining
/// bytes and the FNV-1a checksum must match, so a truncated or edited file is
/// rejected with a readable error.
pub fn decode_cache(bytes: &[u8]) -> Result<Geometry, String> {
    if bytes.len() < 12 {
        return Err("groom cache: truncated file.".to_string());
    }
    if &bytes[..8] != CACHE_MAGIC {
        return Err("groom cache: not a Stream groom cache (bad magic).".to_string());
    }
    let body_len = bytes.len() - 4;
    let stored = u32::from_le_bytes(bytes[body_len..].try_into().unwrap());
    let computed = fnv1a(&bytes[..body_len]);
    if stored != computed {
        return Err(
            "groom cache: checksum mismatch, the file is corrupt or truncated.".to_string(),
        );
    }
    let mut reader = Reader {
        bytes: &bytes[..body_len],
        at: 8,
    };
    let version = reader.u32()?;
    if version != CACHE_VERSION {
        return Err(format!(
            "groom cache: unsupported version {version} (this build reads version {CACHE_VERSION})."
        ));
    }
    let count = reader.u32()? as usize;
    if count > 5_000_000 {
        return Err("groom cache: point count is out of range.".to_string());
    }
    reader.expect(count, 12)?;
    let mut positions = Vec::with_capacity(count);
    let mut normals = Vec::with_capacity(count);
    let mut colors = Vec::with_capacity(count);
    for _ in 0..count {
        positions.push(reader.vec3()?);
    }
    for _ in 0..count {
        normals.push(reader.vec3()?);
    }
    for _ in 0..count {
        colors.push(reader.vec3()?);
    }
    reader.expect(count, 4)?;
    let mut pscale = Vec::with_capacity(count);
    for _ in 0..count {
        pscale.push(reader.f32()?);
    }
    let mut geometry = Geometry::new();
    geometry.positions = positions;
    geometry.normals = normals;
    geometry.colors = colors;
    geometry.pscale = pscale;
    let float_columns = reader.u32()?;
    if float_columns > 4096 {
        return Err("groom cache: too many attributes.".to_string());
    }
    for _ in 0..float_columns {
        let name = reader.name()?;
        let len = reader.u32()? as usize;
        if len > 5_000_000 {
            return Err("groom cache: attribute column is out of range.".to_string());
        }
        reader.expect(len, 4)?;
        let mut column = Vec::with_capacity(len);
        for _ in 0..len {
            column.push(reader.f32()?);
        }
        geometry.attributes.floats.insert(name, column);
    }
    let vector_columns = reader.u32()?;
    if vector_columns > 4096 {
        return Err("groom cache: too many vector attributes.".to_string());
    }
    for _ in 0..vector_columns {
        let name = reader.name()?;
        let len = reader.u32()? as usize;
        if len > 5_000_000 {
            return Err("groom cache: attribute column is out of range.".to_string());
        }
        reader.expect(len, 12)?;
        let mut column = Vec::with_capacity(len);
        for _ in 0..len {
            column.push(reader.vec3()?);
        }
        geometry.attributes.vectors.insert(name, column);
    }
    let string_columns = reader.u32()?;
    if string_columns > 4096 {
        return Err("groom cache: too many string attributes.".to_string());
    }
    for _ in 0..string_columns {
        let name = reader.name()?;
        let len = reader.u32()? as usize;
        if len > 5_000_000 {
            return Err("groom cache: attribute column is out of range.".to_string());
        }
        let mut column = Vec::with_capacity(len.min(1024));
        for _ in 0..len {
            column.push(reader.name()?);
        }
        geometry.attributes.strings.insert(name, column);
    }
    let group_count = reader.u32()?;
    if group_count > 4096 {
        return Err("groom cache: too many groups.".to_string());
    }
    for _ in 0..group_count {
        let name = reader.name()?;
        let len = reader.u32()? as usize;
        if len > 5_000_000 {
            return Err("groom cache: group is out of range.".to_string());
        }
        reader.expect(len, 4)?;
        let mut members = Vec::with_capacity(len);
        for _ in 0..len {
            members.push(reader.u32()?);
        }
        geometry.groups.points.insert(name, members);
    }
    let detail_floats = reader.u32()?;
    if detail_floats > 4096 {
        return Err("groom cache: too many detail attributes.".to_string());
    }
    for _ in 0..detail_floats {
        let name = reader.name()?;
        let len = reader.u32()? as usize;
        if len > 1_000_000 {
            return Err("groom cache: detail column is out of range.".to_string());
        }
        reader.expect(len, 4)?;
        let mut column = Vec::with_capacity(len);
        for _ in 0..len {
            column.push(reader.f32()?);
        }
        geometry.detail_attributes.floats.insert(name, column);
    }
    let detail_strings = reader.u32()?;
    if detail_strings > 4096 {
        return Err("groom cache: too many detail string attributes.".to_string());
    }
    for _ in 0..detail_strings {
        let name = reader.name()?;
        let len = reader.u32()? as usize;
        if len > 1_000_000 {
            return Err("groom cache: detail string column is out of range.".to_string());
        }
        let mut column = Vec::with_capacity(len.min(1024));
        for _ in 0..len {
            column.push(reader.name()?);
        }
        geometry.detail_attributes.strings.insert(name, column);
    }
    if reader.at != body_len {
        return Err("groom cache: trailing bytes after the stored data.".to_string());
    }
    Ok(geometry)
}

/// Write a groom cache. The desktop build writes a file at `path`; the browser
/// build has no file system, so it stores the bytes in memory under `path`
/// for the rest of the session.
pub fn save_cache(path: &str, bytes: &[u8]) -> Result<(), String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("give the cache a file name.".to_string());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::write(path, bytes).map_err(|error| format!("cannot write '{path}': {error}"))
    }
    #[cfg(target_arch = "wasm32")]
    {
        WEB_CACHES.with(|caches| caches.borrow_mut().insert(path.to_string(), bytes.to_vec()));
        Ok(())
    }
}

/// Read groom cache bytes. On the desktop this reads the file; in the browser
/// it reads the in-memory store written by [`save_cache`].
pub fn load_cache(path: &str) -> Result<Vec<u8>, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("give the cache a file name.".to_string());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::read(path).map_err(|error| format!("cannot read '{path}': {error}"))
    }
    #[cfg(target_arch = "wasm32")]
    {
        WEB_CACHES.with(|caches| {
            caches.borrow().get(path).cloned().ok_or_else(|| {
                format!(
                    "in the browser build the cache lives in memory; save '{path}' in this session before loading it."
                )
            })
        })
    }
}

pub fn eval_hair_cache(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let mode = p.iv(HCACHE_MODE).max(0);
    let path = p.string(HCACHE_FILE);
    if mode == 0 {
        let Some(geometry) = hair_input(inputs) else {
            fail("Hair Cache: connect hair on the first input to save it.");
            return Geometry::new();
        };
        let bytes = encode_cache(&geometry);
        if let Err(error) = save_cache(&path, &bytes) {
            fail(format!("Hair Cache: {error}"));
            return Geometry::new();
        }
        let mut out = geometry;
        out.detail_attributes
            .strings
            .insert("groom_cache".to_string(), vec![path.trim().to_string()]);
        out.detail_attributes
            .floats
            .insert("groom_cache_bytes".to_string(), vec![bytes.len() as f32]);
        out
    } else {
        let bytes = match load_cache(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                fail(format!("Hair Cache: {error}"));
                return Geometry::new();
            }
        };
        match decode_cache(&bytes) {
            Ok(geometry) => geometry,
            Err(error) => {
                fail(format!("Hair Cache: {error}"));
                Geometry::new()
            }
        }
    }
}

// ---- display ribbons -------------------------------------------------------------

/// True when the geometry carries groomed hair curves with a width column.
pub fn is_hair_curves(geometry: &Geometry) -> bool {
    is_hair(geometry)
}

/// Expand hair curves into thin ribbons for the viewport, the browser view and
/// the still renderer. Each guide becomes a triangle strip two vertices wide:
/// the width at each station is the `width` attribute and each ribbon faces
/// along the strand normal so the scene lights shade it. Geometry that already
/// has polygons (for example a surface merged with the hair) keeps them and
/// gets the ribbons appended. Returns `None` when the geometry has no hair
/// curves.
pub fn ribbon_geometry(geometry: &Geometry) -> Option<Geometry> {
    if !is_hair(geometry) {
        return None;
    }
    let guides = read_guides(geometry).ok()?;
    if guides.is_empty() {
        return None;
    }
    let width_column = geometry.attributes.floats.get(A_WIDTH);
    let mask_column = geometry.attributes.floats.get("light_link_mask");
    let mut out = if geometry.indices.is_empty() {
        let mut fresh = Geometry::new();
        fresh.detail_attributes = geometry.detail_attributes.clone();
        fresh.groups = geometry.groups.clone();
        fresh
    } else {
        geometry.clone()
    };
    for guide in &guides {
        if guide.len() < 2 {
            continue;
        }
        let base = out.positions.len() as u32;
        let mut last_side = Vec3::ZERO;
        let stations = guide.len();
        for (step, &point_index) in guide.iter().enumerate() {
            let position = geometry.positions[point_index];
            let normal = geometry
                .normals
                .get(point_index)
                .copied()
                .filter(|value| value.length_squared() > 1e-8)
                .unwrap_or(Vec3::Y);
            let previous = geometry.positions[guide[step.saturating_sub(1)]];
            let next = geometry.positions[guide[(step + 1).min(stations - 1)]];
            let tangent = (next - previous).normalize_or(Vec3::ZERO);
            let mut side = tangent.cross(normal);
            if side.length_squared() < 1e-8 {
                side = last_side;
            } else {
                side = side.normalize();
                last_side = side;
            }
            let width = width_column
                .and_then(|column| column.get(point_index).copied())
                .unwrap_or(0.006)
                .max(0.0);
            let half = side * (width * 0.5);
            let color = geometry
                .colors
                .get(point_index)
                .copied()
                .unwrap_or(Vec3::ONE);
            let mask = mask_column
                .and_then(|column| column.get(point_index).copied())
                .unwrap_or(15.0);
            for sign in [-1.0f32, 1.0] {
                out.positions.push(position + half * sign);
                out.normals.push(normal);
                out.colors.push(color);
                out.pscale.push(1.0);
                if let Some(column) = out.attributes.floats.get_mut("light_link_mask") {
                    column.push(mask);
                }
            }
        }
        for step in 0..stations as u32 - 1 {
            let a0 = base + step * 2;
            let a1 = a0 + 1;
            let b0 = a0 + 2;
            let b1 = a0 + 3;
            out.indices.extend_from_slice(&[a0, b0, b1, a0, b1, a1]);
        }
    }
    if out.indices.is_empty() {
        return None;
    }
    Some(out)
}

// ---- tests -----------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn sphere(radius: f32, segments: i32) -> Geometry {
        let mut values = crate::nodes::defaults(crate::nodes::NodeKind::Sphere);
        values.0[0] = crate::nodes::Value::Float(radius);
        values.0[1] = crate::nodes::Value::Int(segments);
        (crate::nodes::def(crate::nodes::NodeKind::Sphere).eval)(&[], &values)
    }

    fn default_values(kind: crate::nodes::NodeKind) -> Values {
        crate::nodes::defaults(kind)
    }

    fn grow_default() -> Geometry {
        let surface = sphere(0.5, 24);
        let mut values = default_values(crate::nodes::NodeKind::HairGrow);
        values.0[HG_DENSITY] = crate::nodes::Value::Float(120.0);
        values.0[HG_SEGMENTS] = crate::nodes::Value::Int(6);
        values.0[HG_LENGTH] = crate::nodes::Value::Float(0.4);
        values.0[HG_LENGTH_VARIANCE] = crate::nodes::Value::Float(0.0);
        values.0[HG_DROOP] = crate::nodes::Value::Float(0.0);
        grow(
            &surface,
            values.f(HG_DENSITY),
            values.iv(HG_SEGMENTS) as usize,
            values.f(HG_LENGTH),
            values.f(HG_LENGTH_VARIANCE),
            values.f(HG_WIDTH),
            values.f(HG_TIP_WIDTH),
            values.f(HG_LIFT),
            values.f(HG_DROOP),
            values.iv(HG_SEED) as u32,
        )
    }

    fn length_of(geometry: &Geometry, guide: &[usize]) -> f32 {
        let mut total = 0.0;
        for pair in guide.windows(2) {
            total += geometry.positions[pair[0]].distance(geometry.positions[pair[1]]);
        }
        total
    }

    #[test]
    fn grow_makes_guides_with_width_rootuv_and_surface_roots() {
        let surface = sphere(0.5, 24);
        let out = grow_default();
        assert!(out.indices.is_empty(), "hair is curves, no polygons");
        let guides = read_guides(&out).expect("hair attributes");
        let area = out.detail_attributes.floats["surface_area"][0];
        assert!(
            (area - 4.0 * std::f32::consts::PI * 0.25).abs() < 0.05,
            "sphere area {area}"
        );
        let expected = (area * 120.0).round() as usize;
        assert_eq!(guides.len(), expected, "density times surface area");
        assert_eq!(out.positions.len(), guides.len() * 7);
        assert_eq!(
            out.detail_attributes.floats["hair_guides"][0],
            guides.len() as f32
        );
        let width = out.attributes.floats.get(A_WIDTH).expect("width");
        let rootuv = out.attributes.vectors.get(A_ROOT_UV).expect("rootuv");
        let guide_flag = out.attributes.floats.get(A_GUIDE).expect("guide flag");
        for guide in &guides {
            let root = out.positions[guide[0]];
            assert!(
                (root.length() - 0.5).abs() < 0.02,
                "root on the sphere: {}",
                root.length()
            );
            let tip = out.positions[*guide.last().unwrap()];
            let radial = tip.length();
            assert!(radial > 0.5 + 0.35, "guide grows outward: {radial}");
            assert!(
                (length_of(&out, guide) - 0.4).abs() < 0.02,
                "length control"
            );
            assert!(
                width[guide[0]] > width[*guide.last().unwrap()],
                "width tapers to the tip"
            );
            let uv = rootuv[guide[0]];
            assert!(
                (0.0..=1.0).contains(&uv.x) && (0.0..=1.0).contains(&uv.y),
                "root uv in unit square"
            );
            assert_eq!(guide_flag[guide[0]], 1.0);
        }
        // Deterministic for a seed, different for another seed.
        let again = grow_default();
        assert_eq!(out.positions, again.positions);
        let mut other = default_values(crate::nodes::NodeKind::HairGrow);
        other.0[HG_DENSITY] = crate::nodes::Value::Float(120.0);
        other.0[HG_SEED] = crate::nodes::Value::Int(9);
        let seeded = grow(&surface, 120.0, 6, 0.4, 0.0, 0.008, 0.001, 1.0, 0.0, 9);
        assert_ne!(out.positions[0], seeded.positions[0]);
    }

    #[test]
    fn grow_from_points_and_cook_errors() {
        // A point-only input grows one guide per point.
        let mut cloud = Geometry::new();
        cloud.add_point(Vec3::new(0.0, 1.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        cloud.add_point(Vec3::new(1.0, 1.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        let out = grow(&cloud, 500.0, 4, 0.5, 0.0, 0.01, 0.001, 1.0, 0.0, 1);
        assert_eq!(read_guides(&out).unwrap().len(), 2);
        // No input reports a cook error.
        crate::cook::clear_all();
        let missing = eval_hair_grow(&[], &default_values(crate::nodes::NodeKind::HairGrow));
        assert!(missing.positions.is_empty());
        assert!(crate::cook::error_for("").is_none());
    }

    #[test]
    fn comb_bends_tips_toward_direction_and_keeps_lengths() {
        let hair = grow_default();
        let guides = read_guides(&hair).unwrap();
        let before_length = length_of(&hair, &guides[0]);
        let out = comb(&hair, Vec3::X, 60.0, 1.0, "mask", "").unwrap();
        let after_guides = read_guides(&out).unwrap();
        let mut moved = 0;
        for (index, guide) in guides.iter().enumerate() {
            let root_before = hair.positions[guide[0]];
            let root_after = out.positions[after_guides[index][0]];
            assert!(root_before.distance(root_after) < 1e-6, "root stays put");
            let tip_before = hair.positions[*guide.last().unwrap()];
            let tip_after = out.positions[*after_guides[index].last().unwrap()];
            let delta_before = (tip_before - root_before).normalize();
            let delta_after = (tip_after - root_after).normalize();
            if delta_before.x < delta_after.x - 0.01 {
                moved += 1;
            }
            let length_after = length_of(&out, &after_guides[index]);
            assert!(
                (length_after - length_of(&hair, guide)).abs() < 1e-3,
                "comb keeps segment lengths"
            );
        }
        assert!(
            moved > guides.len() / 2,
            "comb turns most guides toward +X: {moved}"
        );
        assert!((length_of(&out, &after_guides[0]) - before_length).abs() < 1e-3);
        // Strength zero leaves the guides untouched.
        let zero = comb(&hair, Vec3::X, 0.0, 1.0, "mask", "").unwrap();
        assert_eq!(zero.positions, hair.positions);
    }

    #[test]
    fn comb_respects_mask_group_and_direction_validation() {
        let hair = grow_default();
        let mut masked = hair.clone();
        let count = hair.positions.len();
        let mut mask = vec![1.0f32; count];
        let guides = read_guides(&hair).unwrap();
        for point in &guides[0] {
            mask[*point] = 0.0;
        }
        masked.attributes.floats.insert("mask".to_string(), mask);
        let out = comb(&masked, Vec3::X, 80.0, 1.0, "mask", "").unwrap();
        for point in &guides[0] {
            assert!(
                (out.positions[*point] - hair.positions[*point]).length() < 1e-6,
                "mask 0 guide is untouched"
            );
        }
        assert!(
            (out.positions[guides[1].last().copied().unwrap()]
                - hair.positions[guides[1].last().copied().unwrap()])
            .length()
                > 1e-3,
            "mask 1 guide is combed"
        );
        // Group selection on a named point group touches only that guide.
        let mut grouped = hair.clone();
        grouped.groups.points.insert(
            "first".to_string(),
            guides[0].iter().map(|&p| p as u32).collect(),
        );
        let out = comb(&grouped, Vec3::X, 80.0, 1.0, "", "first").unwrap();
        for index in 1..4 {
            for &point in &guides[index] {
                assert!(
                    (out.positions[point] - hair.positions[point]).length() < 1e-6,
                    "ungrouped guide untouched"
                );
            }
        }
        // Unknown group selects nothing; unknown group is an error-free no-op.
        let none = comb(&hair, Vec3::X, 80.0, 1.0, "", "missing").unwrap();
        assert_eq!(none.positions, hair.positions);
        // A zero direction is a no-op, and non-hair input is a readable error.
        let zero_dir = comb(&hair, Vec3::ZERO, 80.0, 1.0, "", "").unwrap();
        assert_eq!(zero_dir.positions, hair.positions);
        let error = comb(&sphere(0.5, 8), Vec3::X, 30.0, 1.0, "", "").unwrap_err();
        assert!(error.contains("not hair"), "{error}");
    }

    #[test]
    fn brush_pushes_pulls_and_smooths_inside_the_radius() {
        let hair = grow_default();
        let guides = read_guides(&hair).unwrap();
        // A brush ball centred on one guide's middle station.
        let guide = &guides[3];
        let midpoint = hair.positions[guide[3]];
        // Offset the ball centre from the point so push and pull have a clear
        // direction and the point sits inside the ball.
        let center = midpoint + Vec3::new(0.02, 0.0, 0.0);
        let radius = 0.12f32;
        let pushed = brush(&hair, BrushMode::Push, center, radius, 0.8, 0.5, "mask", "").unwrap();
        let moved = pushed.positions[guide[3]].distance(midpoint);
        assert!(moved > 0.01, "push moves the point in the ball: {moved}");
        let outward = (pushed.positions[guide[3]] - center).normalize();
        let original_outward = (midpoint - center).normalize();
        assert!(
            outward.dot(original_outward) > 0.5,
            "push moves away from the centre"
        );
        assert!(
            pushed.positions[guide[0]].distance(hair.positions[guide[0]]) < 1e-6,
            "root stays put"
        );
        // Points outside the ball are untouched.
        let far = guides
            .iter()
            .flat_map(|g| g.iter().copied())
            .find(|&point| hair.positions[point].distance(center) > radius * 1.5)
            .unwrap();
        assert!((pushed.positions[far] - hair.positions[far]).length() < 1e-6);

        let pulled = brush(&hair, BrushMode::Pull, center, radius, 0.8, 0.5, "mask", "").unwrap();
        assert!(
            pulled.positions[guide[3]].distance(center) < midpoint.distance(center) - 1e-4,
            "pull moves toward the centre"
        );

        // Smoothing an artificially kinked guide lowers its bend energy.
        let mut kinked = hair.clone();
        let spike = kinked.positions[guide[2]] + Vec3::new(0.12, 0.0, 0.0);
        kinked.positions[guide[3]] = spike;
        let energy = |geo: &Geometry| {
            let mut sum = 0.0;
            for step in 1..guide.len() - 1 {
                let a = geo.positions[guide[step - 1]];
                let b = geo.positions[guide[step]];
                let c = geo.positions[guide[step + 1]];
                sum += ((a + c) * 0.5 - b).length_squared();
            }
            sum
        };
        let smoothed = brush(
            &kinked,
            BrushMode::Smooth,
            spike,
            0.25,
            1.0,
            0.1,
            "mask",
            "",
        )
        .unwrap();
        assert!(
            energy(&smoothed) < energy(&kinked),
            "smooth lowers the bend energy"
        );
        // Brush defaults are valid values and a zero radius is clamped safely.
        let small = brush(&hair, BrushMode::Push, center, 0.0, 0.5, 1.0, "", "").unwrap();
        assert!(small.positions.iter().all(|p| p.is_finite()));
    }

    #[test]
    fn clump_pulls_tips_to_clump_centres_with_shape_and_falloff() {
        let hair = grow_default();
        let guides = read_guides(&hair).unwrap();
        let out = clump(&hair, 6, 0.9, 2.0, 0.5, "mask", "").unwrap();
        // With six clumps over many guides, tips gather: the mean distance of
        // every tip to its nearest clump representative tip drops.
        let reps = {
            let roots: Vec<Vec3> = guides.iter().map(|g| hair.positions[g[0]]).collect();
            let mut reps = vec![0usize];
            let mut nearest: Vec<f32> =
                roots.iter().map(|r| r.distance_squared(roots[0])).collect();
            while reps.len() < 6.min(guides.len()) {
                let (next, _) = nearest
                    .iter()
                    .copied()
                    .enumerate()
                    .fold((0, -1.0f32), |b, (i, v)| if v > b.1 { (i, v) } else { b });
                reps.push(next);
                for (i, r) in roots.iter().enumerate() {
                    nearest[i] = nearest[i].min(r.distance_squared(roots[next]));
                }
            }
            reps
        };
        let spread = |geo: &Geometry| -> f32 {
            let mut total = 0.0;
            for guide in &guides {
                let tip = geo.positions[*guide.last().unwrap()];
                let nearest = reps
                    .iter()
                    .map(|&r| tip.distance(geo.positions[*guides[r].last().unwrap()]))
                    .fold(f32::INFINITY, f32::min);
                total += nearest;
            }
            total / guides.len() as f32
        };
        assert!(
            spread(&out) < spread(&hair) * 0.85,
            "clump gathers tips: {} -> {}",
            spread(&hair),
            spread(&out)
        );
        for guide in &guides {
            assert!(
                out.positions[guide[0]].distance(hair.positions[guide[0]]) < 1e-6,
                "clump keeps roots"
            );
        }
        // Shape 0 (cone) and shape 1 (clump guide curve) give different mids.
        let cone = clump(&hair, 6, 0.9, 2.0, 0.0, "mask", "").unwrap();
        let curve = clump(&hair, 6, 0.9, 2.0, 1.0, "mask", "").unwrap();
        let mut differs = 0;
        for guide in &guides {
            let mid = guide[guide.len() / 2];
            if cone.positions[mid].distance(curve.positions[mid]) > 1e-4 {
                differs += 1;
            }
        }
        assert!(
            differs > guides.len() / 2,
            "shape changes the clump silhouette"
        );
        // Falloff keeps the root anchored and strength zero is a no-op.
        let zero = clump(&hair, 6, 0.0, 2.0, 0.5, "", "").unwrap();
        assert_eq!(zero.positions, hair.positions);
        // One clump converges every tip toward the same point.
        let one = clump(&hair, 1, 1.0, 4.0, 0.0, "", "").unwrap();
        let target = one.positions[*guides[0].last().unwrap()];
        let worst = guides
            .iter()
            .map(|g| one.positions[*g.last().unwrap()].distance(target))
            .fold(0.0f32, f32::max);
        assert!(worst < 0.02, "one clump gathers the tips: {worst}");
        // Mask zero disables the guide.
        let mut masked = hair.clone();
        let mut mask = vec![1.0f32; hair.positions.len()];
        for point in &guides[0] {
            mask[*point] = 0.0;
        }
        masked.attributes.floats.insert("mask".to_string(), mask);
        let masked_out = clump(&masked, 6, 0.9, 2.0, 0.5, "mask", "").unwrap();
        for point in &guides[0] {
            assert!((masked_out.positions[*point] - hair.positions[*point]).length() < 1e-6);
        }
    }

    #[test]
    fn frizz_adds_seeded_noise_that_grows_to_the_tip() {
        let hair = grow_default();
        let guides = read_guides(&hair).unwrap();
        let out = frizz(&hair, 0.05, 8.0, 1.5, 4, "mask", "").unwrap();
        let again = frizz(&hair, 0.05, 8.0, 1.5, 4, "mask", "").unwrap();
        assert_eq!(
            out.positions, again.positions,
            "frizz is deterministic for a seed"
        );
        let other = frizz(&hair, 0.05, 8.0, 1.5, 9, "mask", "").unwrap();
        assert_ne!(
            out.positions, other.positions,
            "another seed moves the strands"
        );
        let mut max_root = 0.0f32;
        let mut max_tip = 0.0f32;
        for guide in &guides {
            max_root = max_root.max(out.positions[guide[0]].distance(hair.positions[guide[0]]));
            max_tip = max_tip.max(
                out.positions[*guide.last().unwrap()]
                    .distance(hair.positions[*guide.last().unwrap()]),
            );
        }
        assert!(max_root < 1e-6, "roots are pinned");
        assert!(max_tip > 0.005, "tips move: {max_tip}");
        assert!(max_tip <= 0.06 * 2.0, "amplitude bounds the noise");
        let zero = frizz(&hair, 0.0, 8.0, 1.5, 4, "mask", "").unwrap();
        assert_eq!(zero.positions, hair.positions);
        assert!(out.positions.iter().all(|p| p.is_finite()));
    }

    #[test]
    fn width_sets_root_and_tip_width_and_respects_mask_and_group() {
        let hair = grow_default();
        let guides = read_guides(&hair).unwrap();
        let out = width(&hair, 0.02, 0.002, "", "").unwrap();
        let column = out.attributes.floats.get(A_WIDTH).unwrap();
        for guide in &guides {
            assert!((column[guide[0]] - 0.02).abs() < 1e-6, "root width");
            assert!(
                (column[*guide.last().unwrap()] - 0.002).abs() < 1e-6,
                "tip width"
            );
        }
        // Mask 0 keeps the old width, group limits the change to one guide.
        let mut masked = hair.clone();
        let mut mask = vec![1.0f32; hair.positions.len()];
        for point in &guides[0] {
            mask[*point] = 0.0;
        }
        masked.attributes.floats.insert("mask".to_string(), mask);
        let masked_out = width(&masked, 0.02, 0.002, "mask", "").unwrap();
        let old = masked.attributes.floats.get(A_WIDTH).unwrap();
        let column = masked_out.attributes.floats.get(A_WIDTH).unwrap();
        assert_eq!(column[guides[0][0]], old[guides[0][0]]);
        assert!((column[guides[1][0]] - 0.02).abs() < 1e-6);
        let mut grouped = hair.clone();
        grouped.groups.points.insert(
            "one".to_string(),
            guides[0].iter().map(|&p| p as u32).collect(),
        );
        let grouped_out = width(&grouped, 0.03, 0.003, "", "one").unwrap();
        let column = grouped_out.attributes.floats.get(A_WIDTH).unwrap();
        assert!((column[guides[0][0]] - 0.03).abs() < 1e-6);
        assert!(column[guides[1][0]] != 0.03);
        // Negative values are clamped to a usable width, not NaN.
        let clamped = width(&hair, -1.0, -1.0, "", "").unwrap();
        assert!(
            clamped.attributes.floats[A_WIDTH]
                .iter()
                .all(|v| *v >= 0.0001)
        );
    }

    #[test]
    fn interpolation_keeps_guides_and_adds_strands_from_root_uv() {
        let hair = grow_default();
        let guides = read_guides(&hair).unwrap();
        let mut values = default_values(crate::nodes::NodeKind::HairInterp);
        values.0[HI_HAIR_COUNT] = crate::nodes::Value::Int(guides.len() as i32 + 150);
        values.0[HI_SEGMENTS] = crate::nodes::Value::Int(5);
        let out = interpolate(&hair, guides.len() + 150, 5, 3, "mask", "").unwrap();
        let strands = read_guides(&out).unwrap();
        assert_eq!(strands.len(), guides.len() + 150, "hair count reached");
        assert_eq!(out.positions.len(), strands.len() * 6);
        assert_eq!(
            out.detail_attributes.floats["hair_guides"][0],
            guides.len() as f32
        );
        assert_eq!(out.detail_attributes.floats["hair_interpolated"][0], 150.0);
        let guide_flag = out.attributes.floats.get(A_GUIDE).expect("guide flag");
        let rootuv = out.attributes.vectors.get(A_ROOT_UV).expect("root uv");
        for (index, strand) in strands.iter().enumerate() {
            let flag = guide_flag[strand[0]];
            if index < guides.len() {
                assert_eq!(flag, 1.0, "input guides come first and stay marked");
                let uv = rootuv[strand[0]];
                assert!((0.0..=1.0).contains(&uv.x) && (0.0..=1.0).contains(&uv.y));
            } else {
                assert_eq!(flag, 0.0, "interpolated strand");
                let uv = rootuv[strand[0]];
                assert!(
                    (0.0..=1.0).contains(&uv.x) && (0.0..=1.0).contains(&uv.y),
                    "root uv in the unit square"
                );
            }
            let curveu = out.attributes.floats.get(A_CURVE_U).unwrap();
            assert_eq!(curveu[strand[0]], 0.0);
            assert_eq!(curveu[*strand.last().unwrap()], 1.0);
            assert!(strand.len() == 6);
        }
        // The interpolated roots fill the UV square: no strand is far from a guide.
        let mut max_distance = 0.0f32;
        for strand in &strands[guides.len()..] {
            let root = out.positions[strand[0]];
            let uv = rootuv[strand[0]];
            assert!(uv.x.is_finite() && uv.y.is_finite());
            let nearest = (0..guides.len())
                .map(|g| rootuv[strands[g][0]])
                .map(|g_uv| ((g_uv.x - uv.x).powi(2) + (g_uv.y - uv.y).powi(2)).sqrt())
                .fold(f32::INFINITY, f32::min);
            max_distance = max_distance.max(nearest);
            assert!(root.is_finite());
        }
        assert!(
            max_distance < 0.35,
            "interpolated roots sit near guides in UV space: {max_distance}"
        );
        // Deterministic for a seed, and a count below the guide count keeps all guides.
        let again = interpolate(&hair, guides.len() + 150, 5, 3, "mask", "").unwrap();
        assert_eq!(out.positions, again.positions);
        let few = interpolate(&hair, 2, 5, 3, "mask", "").unwrap();
        assert_eq!(read_guides(&few).unwrap().len(), guides.len());
        // Non-hair input reports an error.
        let error = interpolate(&sphere(0.5, 8), 100, 4, 1, "", "").unwrap_err();
        assert!(error.contains("not hair"), "{error}");
        // Masked-out guide is not an interpolation source.
        let mut masked = hair.clone();
        let mut mask = vec![1.0f32; hair.positions.len()];
        for guide in &guides {
            for point in guide {
                mask[*point] = 0.0;
            }
        }
        masked.attributes.floats.insert("mask".to_string(), mask);
        let dry = interpolate(&masked, guides.len() + 20, 4, 1, "mask", "").unwrap();
        assert!(
            dry.positions.iter().all(|p| p.is_finite()),
            "masked sources fall back to IDW"
        );
    }

    fn grown_for_cache() -> Geometry {
        let hair = grow_default();
        interpolate(&hair, read_guides(&hair).unwrap().len() + 12, 5, 2, "", "").unwrap()
    }

    #[test]
    fn cache_round_trip_restores_guides_strands_and_attributes() {
        let mut hair = grown_for_cache();
        hair.groups
            .points
            .insert("roots".to_string(), vec![0, 1, 2]);
        hair.attributes.strings.insert(
            "note".to_string(),
            vec!["a".to_string(); hair.positions.len()],
        );
        hair.detail_attributes
            .strings
            .insert("author".to_string(), vec!["groom".to_string()]);
        let bytes = encode_cache(&hair);
        let back = decode_cache(&bytes).expect("decode");
        assert_eq!(back.positions, hair.positions);
        assert_eq!(back.normals, hair.normals);
        assert_eq!(back.colors, hair.colors);
        assert_eq!(back.pscale, hair.pscale);
        assert_eq!(back.attributes.floats, hair.attributes.floats);
        assert_eq!(back.attributes.vectors, hair.attributes.vectors);
        assert_eq!(back.attributes.strings, hair.attributes.strings);
        assert_eq!(back.groups.points, hair.groups.points);
        assert_eq!(back.detail_attributes.floats, hair.detail_attributes.floats);
        assert_eq!(
            back.detail_attributes.strings,
            hair.detail_attributes.strings
        );
        let guides = read_guides(&back).unwrap();
        assert_eq!(guides.len(), read_guides(&hair).unwrap().len());
        assert!(
            back.indices.is_empty(),
            "a cache stores curves, not polygons"
        );
    }

    #[test]
    fn cache_rejects_malformed_truncated_and_corrupt_files() {
        let bytes = encode_cache(&grown_for_cache());
        assert!(decode_cache(&[]).unwrap_err().contains("truncated"));
        assert!(
            decode_cache(b"not a cache at all")
                .unwrap_err()
                .contains("bad magic")
        );
        let mut truncated = bytes.clone();
        truncated.truncate(bytes.len() / 2);
        let error = decode_cache(&truncated).unwrap_err();
        assert!(
            error.contains("truncated") || error.contains("checksum"),
            "{error}"
        );
        let mut corrupt = bytes.clone();
        let middle = corrupt.len() / 2;
        corrupt[middle] ^= 0x55;
        assert!(decode_cache(&corrupt).unwrap_err().contains("checksum"));
        let mut missing_checksum = bytes.clone();
        missing_checksum.truncate(bytes.len() - 4);
        assert!(decode_cache(&missing_checksum).is_err());
        let mut version = bytes.clone();
        version[8] = 9;
        let fixed_checksum = fnv1a(&version[..version.len() - 4]);
        let tail = version.len() - 4;
        version[tail..].copy_from_slice(&fixed_checksum.to_le_bytes());
        assert!(
            decode_cache(&version)
                .unwrap_err()
                .contains("unsupported version")
        );
    }

    #[test]
    fn hair_cache_node_saves_and_reloads_guides_and_strands_with_the_scene() {
        crate::cook::clear_all();
        let hair = grown_for_cache();
        let file = std::env::temp_dir().join(format!(
            "stream-groom-cache-test-{}.groom",
            std::process::id()
        ));
        let path = file.to_string_lossy().to_string();
        let _ = std::fs::remove_file(&file);
        let mut values = default_values(crate::nodes::NodeKind::HairCache);
        values.0[HCACHE_MODE] = crate::nodes::Value::Enum(0);
        values.0[HCACHE_FILE] = crate::nodes::Value::Text(path.clone());
        let saved = eval_hair_cache(&[Some(&hair)], &values);
        assert_eq!(
            saved.positions, hair.positions,
            "save passes the hair through"
        );
        assert_eq!(
            saved.detail_attributes.strings["groom_cache"][0], path,
            "the cache path is recorded on the geometry"
        );
        assert!(file.exists(), "cache file written");
        // A scene stores the Hair Cache node in Load mode. Reopen a fresh graph
        // and cook it: the cached guides and strands come back without the
        // groom nodes above it.
        let mut graph = crate::graph::Graph::new();
        let node = graph.add_node(crate::nodes::NodeKind::HairCache, [0.0, 0.0]);
        {
            let n = graph.node_mut(node).unwrap();
            n.title = "groom_cache".to_string();
            n.params.0[HCACHE_MODE] = crate::nodes::Value::Enum(1);
            n.params.0[HCACHE_FILE] = crate::nodes::Value::Text(path.clone());
        }
        graph.set_display(Some(node));
        let text = graph
            .to_scene_json(&crate::anim::Playback::default())
            .unwrap();
        let (mut reopened, playback) = crate::graph::Graph::from_scene_json(&text).unwrap();
        let _ = playback;
        let restored = reopened.evaluate().expect("cached groom evaluates");
        let restored = (*restored).clone();
        assert_eq!(
            restored.positions, hair.positions,
            "guides and strands restored on scene reopen"
        );
        for (name, column) in &hair.attributes.floats {
            assert_eq!(
                restored.attributes.floats.get(name),
                Some(column),
                "float attribute {name} survives the cache and scene reopen"
            );
        }
        for (name, column) in &hair.attributes.vectors {
            assert_eq!(
                restored.attributes.vectors.get(name),
                Some(column),
                "vector attribute {name} survives the cache and scene reopen"
            );
        }
        assert_eq!(
            restored.detail_attributes.floats["hair_guides"][0],
            hair.detail_attributes.floats["hair_guides"][0]
        );
        assert!(crate::cook::error_for("groom_cache").is_none());
        // Deleting the cache file is reported, not silently empty.
        let _ = std::fs::remove_file(&file);
        drop(reopened);
        let mut missing = crate::graph::Graph::new();
        let node = missing.add_node(crate::nodes::NodeKind::HairCache, [0.0, 0.0]);
        {
            let n = missing.node_mut(node).unwrap();
            n.title = "groom_cache".to_string();
            n.params.0[HCACHE_MODE] = crate::nodes::Value::Enum(1);
            n.params.0[HCACHE_FILE] = crate::nodes::Value::Text(path.clone());
        }
        missing.set_display(Some(node));
        let empty = missing.evaluate().map(|g| (*g).clone()).unwrap_or_default();
        assert!(empty.positions.is_empty());
        let error = crate::cook::error_for("groom_cache").expect("missing cache error");
        assert!(error.contains("cannot read"), "{error}");
        // A corrupt file is reported with its cause.
        std::fs::write(&file, b"STRGROM1\x01\x00\x00\x00broken").unwrap();
        drop(missing);
        let mut corrupt = crate::graph::Graph::new();
        let node = corrupt.add_node(crate::nodes::NodeKind::HairCache, [0.0, 0.0]);
        {
            let n = corrupt.node_mut(node).unwrap();
            n.title = "groom_cache".to_string();
            n.params.0[HCACHE_MODE] = crate::nodes::Value::Enum(1);
            n.params.0[HCACHE_FILE] = crate::nodes::Value::Text(path.clone());
        }
        corrupt.set_display(Some(node));
        let bad = corrupt.evaluate().map(|g| (*g).clone()).unwrap_or_default();
        assert!(bad.positions.is_empty());
        let error = crate::cook::error_for("groom_cache").expect("corrupt cache error");
        assert!(error.contains("groom cache"), "{error}");
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn ribbon_geometry_expands_hair_into_thin_shaded_strips() {
        let hair = grown_for_cache();
        let guides = read_guides(&hair).unwrap();
        assert!(
            ribbon_geometry(&hair).is_some(),
            "hair curves have a ribbon proxy"
        );
        assert!(
            ribbon_geometry(&sphere(0.5, 8)).is_none(),
            "a mesh has no ribbon proxy"
        );
        assert!(ribbon_geometry(&Geometry::new()).is_none());
        let ribbons = ribbon_geometry(&hair).unwrap();
        assert_eq!(ribbons.positions.len(), hair.positions.len() * 2);
        // Two triangles per station gap of every guide.
        let expected_triangles: usize = guides.iter().map(|g| (g.len() - 1) * 2).sum();
        assert_eq!(ribbons.indices.len(), expected_triangles * 3);
        assert_eq!(ribbons.colors.len(), ribbons.positions.len());
        assert_eq!(ribbons.normals.len(), ribbons.positions.len());
        // A wider strand gives a wider ribbon.
        let wide = width(&hair, 0.04, 0.04, "", "").unwrap();
        let narrow = width(&hair, 0.004, 0.004, "", "").unwrap();
        let wide_ribbon = ribbon_geometry(&wide).unwrap();
        let narrow_ribbon = ribbon_geometry(&narrow).unwrap();
        let station = |ribbon: &Geometry, guide: &[usize]| {
            let a = ribbon.positions[guide[0] * 2];
            let b = ribbon.positions[guide[0] * 2 + 1];
            a.distance(b)
        };
        assert!((station(&wide_ribbon, &guides[0]) - 0.04).abs() < 1e-4);
        assert!((station(&narrow_ribbon, &guides[0]) - 0.004).abs() < 1e-4);
        // Colours written by a fur shader travel onto the ribbon vertices.
        let mut painted = hair.clone();
        painted.colors = vec![Vec3::new(0.8, 0.5, 0.2); hair.positions.len()];
        let ribbons = ribbon_geometry(&painted).unwrap();
        assert!(ribbons.colors.iter().all(|c| (c.x - 0.8).abs() < 1e-5));
        assert!(ribbons.positions.iter().all(|p| p.is_finite()));
    }

    #[test]
    fn ribbon_proxy_appends_to_a_merged_surface() {
        let hair = grown_for_cache();
        let surface = sphere(0.5, 12);
        let mut merged = surface.clone();
        let base = merged.positions.len();
        merged.positions.extend_from_slice(&hair.positions);
        merged.normals.extend_from_slice(&hair.normals);
        merged.colors.extend_from_slice(&hair.colors);
        merged.pscale.extend_from_slice(&hair.pscale);
        for (name, column) in &hair.attributes.floats {
            let mut extended = vec![0.0f32; base];
            extended.extend_from_slice(column);
            merged.attributes.floats.insert(name.clone(), extended);
        }
        for (name, column) in &hair.attributes.vectors {
            let mut extended = vec![Vec3::ZERO; base];
            extended.extend_from_slice(column);
            merged.attributes.vectors.insert(name.clone(), extended);
        }
        let ribbons = ribbon_geometry(&merged).expect("merged geometry gets ribbons");
        let ribbon_triangles = read_guides(&hair)
            .unwrap()
            .iter()
            .map(|g| (g.len() - 1) * 2)
            .sum::<usize>();
        assert_eq!(
            ribbons.indices.len(),
            surface.indices.len() + ribbon_triangles * 3
        );
        // The merged surface points and curve points stay, and every hair point
        // becomes two ribbon vertices on top of them.
        assert_eq!(
            ribbons.positions.len(),
            merged.positions.len() + hair.positions.len() * 2
        );
    }
}
