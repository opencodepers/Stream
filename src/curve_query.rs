//! Curve and surface queries for the SOP graph.
//!
//! The **Curve/Surface Query** SOP answers geometric questions about polygon,
//! NURBS and Bezier curves and surfaces: closest point, curve/curve and
//! curve/surface intersections, real arc length and carving by length, stable
//! curve frames, curve and surface curvature, and parameter or UV evaluation
//! of NURBS and Bezier primitives. Everything here is pure geometry code so
//! the desktop and browser builds give the same answer.
//!
//! Attribute names written by the SOP:
//! - Closest Point: point `closest`, `query`, `dist`, `u` and for surfaces `v`.
//! - Curve/Curve Intersect: point `u` (first curve), `v` (second curve),
//!   `hit` (1 on an output point) and `off` (0 when the intersection lies on
//!   both curves, 1 when it lies on the extension of an open end segment).
//! - Curve/Surface Intersect: point `curveu`, `u`, `v`, `hit` and `off`.
//! - Arc Length: point `arclength`, `curve_length`; detail `curve_length`,
//!   `curve_count`.
//! - Carve by Length: point `arclength`, `curve_length`, `curveid`; detail
//!   `carve_count`, `carve_length`, `source_length`.
//! - Frames: point `u`, `arclength`, `tangent`, `normal`, `up`, `curveid`.
//! - Curvature: point `curvature` (mean curvature for surfaces, curvature for
//!   curves) and `gaussian`; detail `curvature_points`, `curvature_max`.
//! - Evaluate: point `u`, `v`, `off`, `hit`, `normal`, `tangent`, `tangentv`.

use std::f32::consts::TAU;

use glam::{Quat, Vec3};

use crate::geometry::{Geometry, Topology, TopologyPrim};
use crate::nodes::Values;
use crate::nurbs::SurfacePrim;

pub const MODES: [&str; 8] = [
    "Closest Point",
    "Curve/Curve Intersect",
    "Curve/Surface Intersect",
    "Arc Length",
    "Carve by Length",
    "Frames",
    "Curvature",
    "Evaluate",
];

pub const P_MODE: usize = 0;
pub const P_POSITION: usize = 1;
pub const P_START: usize = 2;
pub const P_END: usize = 3;
pub const P_UP: usize = 4;
pub const P_TWIST: usize = 5;
pub const P_U: usize = 6;
pub const P_V: usize = 7;
pub const P_SAMPLES: usize = 8;

const GOLD: Vec3 = Vec3::new(0.96, 0.62, 0.22);

fn fail(message: impl Into<String>) -> Geometry {
    crate::cook::report_current(format!("Curve/Surface Query: {}", message.into()));
    Geometry::new()
}

fn point_output(positions: &[Vec3]) -> Geometry {
    let mut geo = Geometry::with_capacity(positions.len(), 0);
    for point in positions {
        geo.add_point(*point, Vec3::Y, Vec3::ONE, 1.0);
    }
    geo
}

fn detail_float(geo: &mut Geometry, name: &str, value: f32) {
    geo.detail_attributes
        .floats
        .insert(name.to_string(), vec![value]);
}

fn detail_text(geo: &mut Geometry, name: &str, value: &str) {
    geo.detail_attributes
        .strings
        .insert(name.to_string(), vec![value.to_string()]);
}

// ---- curves -------------------------------------------------------------------

/// One sampled curve with its parameter values and cumulative arc length.
#[derive(Clone, Debug)]
pub struct Curve {
    /// Polyline samples in curve order. A closed curve repeats its first point
    /// at the end, so the seam is an explicit segment.
    pub points: Vec<Vec3>,
    /// Parameter at every sample: the native curve parameter in `[0, 1]` for a
    /// NURBS or Bezier curve, the normalised arc length for polygon curves.
    pub params: Vec<f32>,
    /// Cumulative arc length at every sample.
    pub arc: Vec<f32>,
    /// Total arc length.
    pub length: f32,
    pub closed: bool,
    /// The parametric primitive when the curve came from a NURBS or Bezier SOP.
    pub analytic: Option<SurfacePrim>,
}

impl Curve {
    pub fn from_points(
        mut points: Vec<Vec3>,
        mut params: Option<Vec<f32>>,
        closed: bool,
        analytic: Option<SurfacePrim>,
    ) -> Option<Self> {
        if points.len() < 2 {
            return None;
        }
        let mut sampled_closed = false;
        if points.first().unwrap().distance(*points.last().unwrap()) < 1e-6 {
            sampled_closed = true;
        } else if closed {
            points.push(points[0]);
            if let Some(list) = params.as_mut() {
                let last = list.last().copied().unwrap_or(1.0);
                list.push((last + 1.0).max(1.0));
            }
            sampled_closed = true;
        }
        let mut arc = Vec::with_capacity(points.len());
        let mut total = 0.0f32;
        arc.push(0.0);
        for index in 1..points.len() {
            total += points[index].distance(points[index - 1]);
            arc.push(total);
        }
        if total <= 1e-9 {
            return None;
        }
        let params = match params {
            Some(list) if list.len() == points.len() => list,
            Some(mut list) if !list.is_empty() => {
                list.resize(points.len(), 1.0);
                list
            }
            _ => arc.iter().map(|value| value / total).collect(),
        };
        Some(Self {
            points,
            params,
            arc,
            length: total,
            closed: closed || sampled_closed,
            analytic,
        })
    }

    fn locate_length(&self, s: f32) -> (usize, f32) {
        let segments = self.points.len().saturating_sub(1);
        if segments == 0 {
            return (0, 0.0);
        }
        if s <= 0.0 {
            return (0, 0.0);
        }
        if s >= self.length {
            return (segments - 1, 1.0);
        }
        let upper = self.arc.partition_point(|value| *value <= s);
        let index = upper.saturating_sub(1).min(segments - 1);
        let span = (self.arc[index + 1] - self.arc[index]).max(1e-12);
        (index, ((s - self.arc[index]) / span).clamp(0.0, 1.0))
    }

    /// Position, unit tangent and native parameter at arc length `s`.
    pub fn sample_at_length(&self, s: f32) -> (Vec3, Vec3, f32) {
        let (index, frac) = self.locate_length(s);
        let a = self.points[index];
        let b = self.points[index + 1];
        let param = self.params[index] + (self.params[index + 1] - self.params[index]) * frac;
        if let Some(prim) = &self.analytic {
            let t = if prim.closed_u {
                param.rem_euclid(1.0)
            } else {
                param.clamp(0.0, 1.0)
            };
            if let Some(sample) = prim.eval_curve(t) {
                let tangent = sample.tangent.normalize_or_zero();
                let tangent = if tangent.length_squared() < 0.5 {
                    (b - a).normalize_or_zero()
                } else {
                    tangent
                };
                return (sample.position, tangent, param);
            }
        }
        let tangent = (b - a).normalize_or_zero();
        (a.lerp(b, frac), tangent, param)
    }

    /// Evaluate the curve at parameter `t` in `[0, 1]`.
    #[allow(dead_code)]
    pub fn eval_param(&self, t: f32) -> (Vec3, Vec3) {
        if let Some(prim) = &self.analytic {
            let t = if prim.closed_u {
                t.rem_euclid(1.0)
            } else {
                t.clamp(0.0, 1.0)
            };
            if let Some(sample) = prim.eval_curve(t) {
                return (sample.position, sample.tangent.normalize_or_zero());
            }
        }
        let (index, frac) = self.locate_param(t);
        let a = self.points[index];
        let b = self.points[index + 1];
        (a.lerp(b, frac), (b - a).normalize_or_zero())
    }

    fn locate_param(&self, t: f32) -> (usize, f32) {
        let segments = self.points.len().saturating_sub(1);
        if segments == 0 {
            return (0, 0.0);
        }
        let t = t.clamp(self.params[0], self.params[segments]);
        let upper = self.params.partition_point(|value| *value <= t);
        let index = upper.saturating_sub(1).min(segments - 1);
        let span = self.params[index + 1] - self.params[index];
        let frac = if span.abs() < 1e-12 {
            0.0
        } else {
            ((t - self.params[index]) / span).clamp(0.0, 1.0)
        };
        (index, frac)
    }

    /// Arc length at native parameter `t`.
    pub fn arc_at_param(&self, t: f32) -> f32 {
        let (index, frac) = self.locate_param(t);
        self.arc[index] + (self.arc[index + 1] - self.arc[index]) * frac
    }

    /// Cumulative curvature at every sample for a polygon curve (Menger
    /// curvature through each vertex). Analytic curves use their derivative
    /// formula instead.
    #[allow(dead_code)]
    pub fn discrete_curvature(&self) -> Vec<f32> {
        polyline_curvatures(&self.points, self.closed)
    }
}

fn polyline_curvatures(points: &[Vec3], closed: bool) -> Vec<f32> {
    let count = points.len();
    let mut out = vec![0.0f32; count];
    if count < 3 {
        return out;
    }
    let looped = closed && points[0].distance(points[count - 1]) < 1e-6;
    let unique = if looped { count - 1 } else { count };
    if unique < 3 {
        return out;
    }
    let menger = |prev: Vec3, here: Vec3, next: Vec3| -> f32 {
        let a = here.distance(prev);
        let b = next.distance(here);
        let c = next.distance(prev);
        let area2 = (here - prev).cross(next - prev).length();
        let denom = a * b * c;
        if denom < 1e-15 {
            0.0
        } else {
            2.0 * area2 / denom
        }
    };
    for index in 0..unique {
        let value = if index == 0 && !looped {
            menger(points[0], points[1], points[2.min(unique - 1)])
        } else if index == unique - 1 && !looped {
            menger(points[unique - 3], points[unique - 2], points[unique - 1])
        } else {
            let prev = (index + unique - 1) % unique;
            let next = (index + 1) % unique;
            menger(points[prev], points[index], points[next])
        };
        out[index] = value;
    }
    if looped {
        out[count - 1] = out[0];
    }
    out
}

/// Sample curves from a geometry: NURBS and Bezier curve primitives first,
/// then polygon and spline curve primitives, then the curve sidecar when the
/// topology has no curves.
pub fn extract_curves(geometry: &Geometry) -> Vec<Curve> {
    let mut out = Vec::new();
    let mut analytic_curves = 0usize;
    for prim in &geometry.surfaces {
        if prim.is_curve() {
            analytic_curves += 1;
            if let Some(curve) = curve_from_analytic(prim) {
                out.push(curve);
            }
        }
    }
    let has_surface_curves = analytic_curves > 0;
    if let Some(topology) = geometry.active_topology() {
        for prim in &topology.prims {
            if !prim.triangles.is_empty() || prim.points.len() < 2 {
                continue;
            }
            let chain: Vec<Vec3> = prim
                .points
                .iter()
                .filter_map(|index| geometry.positions.get(*index as usize).copied())
                .collect();
            if chain.len() < 2 {
                continue;
            }
            match prim.kind.as_str() {
                "nurbs" | "bezier" => {
                    if has_surface_curves || !geometry.surfaces.is_empty() {
                        continue;
                    }
                    let closed =
                        chain.len() > 2 && chain[0].distance(chain[chain.len() - 1]) < 1e-6;
                    if let Some(curve) = Curve::from_points(chain, None, closed, None) {
                        out.push(curve);
                    }
                }
                "spline" => {
                    let closed =
                        chain.len() > 2 && chain[0].distance(chain[chain.len() - 1]) < 1e-6;
                    let sampled = crate::sop_spline::sample_spline(&chain, closed, 8);
                    if let Some(curve) = Curve::from_points(sampled, None, closed, None) {
                        out.push(curve);
                    }
                }
                "polyline" | "line" | "curve" => {
                    let closed =
                        chain.len() > 2 && chain[0].distance(chain[chain.len() - 1]) < 1e-6;
                    if let Some(curve) = Curve::from_points(chain, None, closed, None) {
                        out.push(curve);
                    }
                }
                _ => {}
            }
        }
    }
    if out.is_empty() {
        for curve in &geometry.curves {
            let chain: Vec<Vec3> = curve
                .points
                .iter()
                .filter_map(|index| geometry.positions.get(*index as usize).copied())
                .collect();
            if let Some(raw) = Curve::from_points(chain, None, curve.closed, None) {
                out.push(raw);
            }
        }
    }
    out
}

fn analytic_curve_tolerance(prim: &SurfacePrim) -> f32 {
    (prim.tolerance * 0.25).clamp(0.0004, 0.002)
}

fn curve_from_analytic(prim: &SurfacePrim) -> Option<Curve> {
    let mesh = prim.tessellate_curve(analytic_curve_tolerance(prim))?;
    if mesh.points.len() < 2 {
        return None;
    }
    let mut params = mesh.params;
    if params.len() != mesh.points.len() {
        params = (0..mesh.points.len())
            .map(|index| index as f32 / (mesh.points.len() - 1).max(1) as f32)
            .collect();
    }
    Curve::from_points(mesh.points, Some(params), prim.closed_u, Some(prim.clone()))
}

/// Make a curve from an explicit polyline, closed or open.
#[allow(dead_code)]
pub fn polyline_curve(points: Vec<Vec3>, closed: bool) -> Option<Curve> {
    Curve::from_points(points, None, closed, None)
}

/// Real arc length along a polyline or parametric curve.
#[allow(dead_code)]
pub fn curve_arc_length(curve: &Curve) -> f32 {
    curve.length
}

fn project_on_segment(p: Vec3, a: Vec3, b: Vec3) -> (Vec3, f32) {
    let dir = b - a;
    let len2 = dir.length_squared();
    if len2 < 1e-16 {
        return (a, 0.0);
    }
    let t = ((p - a).dot(dir) / len2).clamp(0.0, 1.0);
    (a + dir * t, t)
}

/// Closest point on a curve: `(position, parameter, distance)`.
pub fn closest_on_curve(curve: &Curve, p: Vec3) -> (Vec3, f32, f32) {
    if let Some(prim) = &curve.analytic {
        // Coarse sample over the dense tessellation then golden-section refine
        // the analytic parameter.
        let mut best_index = 0usize;
        let mut best_dist = f32::INFINITY;
        for (index, sample) in curve.points.iter().enumerate() {
            let d = sample.distance_squared(p);
            if d < best_dist {
                best_dist = d;
                best_index = index;
            }
        }
        let segments = curve.points.len() - 1;
        let (low, high) = if prim.closed_u {
            let t = curve.params[best_index];
            let step = 1.0 / segments.max(1) as f32;
            (t - step, t + step)
        } else {
            let lo = curve.params[best_index.saturating_sub(1)];
            let hi = curve.params[(best_index + 1).min(segments)];
            (lo, hi)
        };
        let eval = |t: f32| -> f32 {
            let t = if prim.closed_u {
                t.rem_euclid(1.0)
            } else {
                t.clamp(0.0, 1.0)
            };
            prim.eval_curve(t)
                .map(|s| s.position.distance_squared(p))
                .unwrap_or(f32::INFINITY)
        };
        let phi = 0.618_034f32;
        let mut a = low;
        let mut b = high;
        let mut c = b - phi * (b - a);
        let mut d = a + phi * (b - a);
        let mut fc = eval(c);
        let mut fd = eval(d);
        for _ in 0..48 {
            if fc < fd {
                b = d;
                d = c;
                fd = fc;
                c = b - phi * (b - a);
                fc = eval(c);
            } else {
                a = c;
                c = d;
                fc = fd;
                d = a + phi * (b - a);
                fd = eval(d);
            }
        }
        let mut param = 0.5 * (a + b);
        if prim.closed_u {
            param = param.rem_euclid(1.0);
        } else {
            param = param.clamp(0.0, 1.0);
        }
        // Compare against the endpoints for open curves.
        let mut candidates = vec![param];
        if !prim.closed_u {
            candidates.push(0.0);
            candidates.push(1.0);
        }
        let mut best = (Vec3::ZERO, 0.0f32, f32::INFINITY);
        for candidate in candidates {
            if let Some(sample) = prim.eval_curve(candidate) {
                let dist = sample.position.distance(p);
                if dist < best.2 {
                    best = (sample.position, candidate, dist);
                }
            }
        }
        return best;
    }
    let mut best = (curve.points[0], curve.params[0], f32::INFINITY);
    for index in 0..curve.points.len() - 1 {
        let a = curve.points[index];
        let b = curve.points[index + 1];
        let (position, frac) = project_on_segment(p, a, b);
        let dist = position.distance(p);
        if dist < best.2 {
            let param =
                curve.params[index] + (curve.params[index + 1] - curve.params[index]) * frac;
            best = (position, param, dist);
        }
    }
    best
}

/// Closest point over a list of curves.
pub fn closest_on_curves(curves: &[Curve], p: Vec3) -> Option<(Vec3, f32, f32, usize)> {
    let mut best: Option<(Vec3, f32, f32, usize)> = None;
    for (index, curve) in curves.iter().enumerate() {
        let (position, param, dist) = closest_on_curve(curve, p);
        if best.is_none_or(|current| dist < current.2) {
            best = Some((position, param, dist, index));
        }
    }
    best
}

/// Curvature of an analytic NURBS or Bezier curve at parameter `t`.
pub fn analytic_curve_curvature(prim: &SurfacePrim, t: f32) -> f32 {
    if !prim.is_curve() {
        return 0.0;
    }
    let h = 0.002f32;
    let at = |s: f32| -> Option<Vec3> {
        let s = if prim.closed_u {
            s.rem_euclid(1.0)
        } else {
            s.clamp(0.0, 1.0)
        };
        prim.eval_curve(s).map(|sample| sample.position)
    };
    let t = if prim.closed_u {
        t.rem_euclid(1.0)
    } else {
        t.clamp(h, 1.0 - h)
    };
    let (Some(a), Some(b), Some(c)) = (at(t - h), at(t), at(t + h)) else {
        return 0.0;
    };
    let first = (c - a) / (2.0 * h);
    let second = (c - 2.0 * b + a) / (h * h);
    let speed = first.length();
    if speed < 1e-9 {
        return 0.0;
    }
    let curvature = first.cross(second).length() / speed.powi(3);
    if curvature.is_finite() {
        curvature
    } else {
        0.0
    }
}

/// Curvature along a curve at parameter `t` (analytic for NURBS and Bezier
/// curves, Menger curvature interpolation for polygon curves).
#[allow(dead_code)]
pub fn curve_curvature(curve: &Curve, t: f32) -> f32 {
    if t < 0.0 || t > 1.0 {
        return 0.0;
    }
    if let Some(prim) = &curve.analytic {
        return analytic_curve_curvature(prim, t);
    }
    let values = curve.discrete_curvature();
    if values.is_empty() {
        return 0.0;
    }
    let (index, frac) = curve.locate_param(t);
    values[index] + (values[index + 1] - values[index]) * frac
}

/// A frame along a curve: position with an orthonormal tangent, normal and up
/// vector.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub position: Vec3,
    pub tangent: Vec3,
    pub normal: Vec3,
    pub up: Vec3,
    pub u: f32,
    pub arclength: f32,
}

fn seed_normal(tangent: Vec3, up: Vec3) -> Vec3 {
    let projected = up - tangent * up.dot(tangent);
    if projected.length_squared() > 1e-8 {
        return projected.normalize();
    }
    let axis = if tangent.x.abs() < 0.9 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let fallback = axis - tangent * axis.dot(tangent);
    if fallback.length_squared() > 1e-8 {
        fallback.normalize()
    } else {
        Vec3::Y
    }
}

fn double_reflection(p0: Vec3, p1: Vec3, t0: Vec3, t1: Vec3, r0: Vec3) -> Vec3 {
    let v1 = p1 - p0;
    let c1 = v1.length_squared();
    if c1 < 1e-14 {
        return r0;
    }
    let r_l = r0 - v1 * (2.0 / c1) * v1.dot(r0);
    let t_l = t0 - v1 * (2.0 / c1) * v1.dot(t0);
    let v2 = t1 - t_l;
    let c2 = v2.length_squared();
    if c2 < 1e-14 {
        return r_l;
    }
    r_l - v2 * (2.0 / c2) * v2.dot(r_l)
}

/// Rotation-minimising frames along a curve, seeded from an up vector, with a
/// twist in degrees from the root to the tip. Consecutive frames never flip.
pub fn curve_frames(curve: &Curve, count: usize, up: Vec3, twist_deg: f32) -> Vec<Frame> {
    let count = count.clamp(2, 512);
    let up_ref = if up.length_squared() > 1e-8 {
        up.normalize()
    } else {
        Vec3::Y
    };
    let mut samples: Vec<(Vec3, Vec3, f32, f32)> = Vec::with_capacity(count);
    for index in 0..count {
        let s = curve.length * index as f32 / (count - 1) as f32;
        let (position, tangent, param) = curve.sample_at_length(s);
        let tangent = if tangent.length_squared() > 0.5 {
            tangent.normalize()
        } else {
            Vec3::X
        };
        samples.push((position, tangent, param, s));
    }
    let mut frames = Vec::with_capacity(count);
    let mut normal = seed_normal(samples[0].1, up_ref);
    let twist = twist_deg.to_radians();
    for index in 0..count {
        let (position, tangent, param, s) = samples[index];
        if index > 0 {
            let (prev_position, prev_tangent, _, _) = samples[index - 1];
            let transported =
                double_reflection(prev_position, position, prev_tangent, tangent, normal);
            let projected = transported - tangent * transported.dot(tangent);
            normal = if projected.length_squared() > 1e-8 {
                projected.normalize()
            } else {
                seed_normal(tangent, up_ref)
            };
        }
        let along = if curve.length > 0.0 {
            (s / curve.length).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let angle = twist * along;
        let rotated = if angle.abs() > 1e-6 {
            Quat::from_axis_angle(tangent, angle) * normal
        } else {
            normal
        };
        let frame_normal = rotated - tangent * rotated.dot(tangent);
        let frame_normal = if frame_normal.length_squared() > 1e-8 {
            frame_normal.normalize()
        } else {
            seed_normal(tangent, up_ref)
        };
        let frame_up = tangent.cross(frame_normal).normalize_or_zero();
        frames.push(Frame {
            position,
            tangent,
            normal: frame_normal,
            up: frame_up,
            u: param,
            arclength: s,
        });
    }
    frames
}

/// The carved portion of a curve between two real arc-length distances:
/// `(points, cumulative arc length at each point)`.
pub fn carve_curve(curve: &Curve, start: f32, end: f32) -> Option<(Vec<Vec3>, Vec<f32>)> {
    let s0 = start.clamp(0.0, curve.length);
    let s1 = end.clamp(0.0, curve.length);
    if s1 - s0 <= 1e-6 {
        return None;
    }
    let average_step = (curve.length / curve.points.len().max(1) as f32).max(1e-6);
    let segments = ((s1 - s0) / average_step).ceil().clamp(2.0, 512.0) as usize;
    let mut points = Vec::with_capacity(segments + 1);
    let mut arc = Vec::with_capacity(segments + 1);
    for index in 0..=segments {
        let s = s0 + (s1 - s0) * index as f32 / segments as f32;
        let (position, _, _) = curve.sample_at_length(s);
        points.push(position);
        arc.push(s - s0);
    }
    Some((points, arc))
}

// ---- intersections ------------------------------------------------------------

fn line_closest(
    p1: Vec3,
    q1: Vec3,
    p2: Vec3,
    q2: Vec3,
    tolerance: f32,
) -> Option<(f32, f32, Vec3, Vec3)> {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let a = d1.length_squared();
    let c = d2.length_squared();
    if a < 1e-14 || c < 1e-14 {
        return None;
    }
    let b = d1.dot(d2);
    let r = p1 - p2;
    let d = d1.dot(r);
    let e = d2.dot(r);
    let denom = a * c - b * b;
    if denom <= 1e-10 * a * c {
        // Parallel or collinear lines have no isolated crossing.
        return None;
    }
    let s = (b * e - c * d) / denom;
    let t = (a * e - b * d) / denom;
    let c1 = p1 + d1 * s;
    let c2 = p2 + d2 * t;
    if c1.distance(c2) <= tolerance {
        Some((s, t, c1, c2))
    } else {
        None
    }
}

/// Result of a curve/curve intersection.
#[derive(Clone, Debug)]
pub struct CurveCross {
    pub position: Vec3,
    pub u: f32,
    pub v: f32,
    pub off: bool,
}

/// Closest points between two finite segments. Returns `None` for parallel or
/// collinear segments (their crossing is not an isolated point) or when the
/// segments are farther apart than `tolerance`.
fn segment_closest(
    p1: Vec3,
    q1: Vec3,
    p2: Vec3,
    q2: Vec3,
    tolerance: f32,
) -> Option<(f32, f32, Vec3, Vec3, f32)> {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let a = d1.length_squared();
    let e = d2.length_squared();
    if a <= 1e-14 || e <= 1e-14 {
        return None;
    }
    let cross = d1.cross(d2).length();
    if cross <= 1e-4 * a.sqrt() * e.sqrt() {
        return None;
    }
    let r = p1 - p2;
    let c = d1.dot(r);
    let f = d2.dot(r);
    let b = d1.dot(d2);
    let denom = a * e - b * b;
    let mut s = if denom.abs() > 1e-12 * a * e {
        ((b * f - c * e) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut t = (b * s + f) / e;
    if t < 0.0 {
        t = 0.0;
        s = (-c / a).clamp(0.0, 1.0);
    } else if t > 1.0 {
        t = 1.0;
        s = ((b - c) / a).clamp(0.0, 1.0);
    }
    let c1 = p1 + d1 * s;
    let c2 = p2 + d2 * t;
    let dist = c1.distance(c2);
    if dist <= tolerance {
        Some((s, t, c1, c2, dist))
    } else {
        None
    }
}

/// Pattern-search refinement of a curve/curve crossing over the two curve
/// parameters, so tangencies and analytic crossings report the exact point.
fn refine_curve_cross(a: &Curve, b: &Curve, mut u: f32, mut v: f32) -> (Vec3, f32, f32) {
    let eval = |u: f32, v: f32| -> (Vec3, f32) {
        let pa = a.eval_param(u).0;
        let pb = b.eval_param(v).0;
        ((pa + pb) * 0.5, pa.distance_squared(pb))
    };
    let (mut position, mut best) = eval(u, v);
    let mut step = 0.02f32;
    let offsets = [
        (1.0f32, 0.0f32),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (1.0, 1.0),
        (1.0, -1.0),
        (-1.0, 1.0),
        (-1.0, -1.0),
    ];
    for _ in 0..90 {
        let mut improved = false;
        for (du, dv) in offsets {
            let nu = (u + du * step).clamp(0.0, 1.0);
            let nv = (v + dv * step).clamp(0.0, 1.0);
            let (candidate, dist) = eval(nu, nv);
            if dist < best {
                best = dist;
                u = nu;
                v = nv;
                position = candidate;
                improved = true;
            }
        }
        if !improved {
            step *= 0.5;
            if step < 1e-6 {
                break;
            }
        }
    }
    (position, u, v)
}

fn push_unique_cross(out: &mut Vec<CurveCross>, hit: CurveCross, tolerance: f32) {
    let merge = tolerance.max(1e-4) * 4.0;
    if out
        .iter()
        .any(|existing| existing.position.distance(hit.position) <= merge)
    {
        return;
    }
    out.push(hit);
}

fn curve_scale(curves: &[&Curve]) -> f32 {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for curve in curves {
        for point in &curve.points {
            min = min.min(*point);
            max = max.max(*point);
        }
    }
    if min.is_finite() && max.is_finite() {
        (max - min).length().max(1e-3)
    } else {
        1.0
    }
}

/// Intersections between two curves. On-curve crossings are reported with
/// `off = false`. For open curves the first and last segments are extended by
/// one segment length and crossings on those extensions are reported with
/// `off = true`. Parallel or collinear lines and curves that do not meet
/// produce no points.
pub fn intersect_curves(a: &Curve, b: &Curve, tolerance: f32) -> Vec<CurveCross> {
    let tolerance = tolerance.max(1e-4);
    let mut out: Vec<CurveCross> = Vec::new();
    for i in 0..a.points.len() - 1 {
        let p1 = a.points[i];
        let q1 = a.points[i + 1];
        for j in 0..b.points.len() - 1 {
            let p2 = b.points[j];
            let q2 = b.points[j + 1];
            if let Some((s, t, _, _, _)) = segment_closest(p1, q1, p2, q2, tolerance) {
                let u = a.params[i] + (a.params[i + 1] - a.params[i]) * s;
                let v = b.params[j] + (b.params[j + 1] - b.params[j]) * t;
                let (position, u, v) = refine_curve_cross(a, b, u, v);
                push_unique_cross(
                    &mut out,
                    CurveCross {
                        position,
                        u,
                        v,
                        off: false,
                    },
                    tolerance,
                );
            }
        }
    }
    // Extensions of the open ends: (start point, direction, parameter at
    // start, parameter change per unit of the extension) for each end.
    let extensions = |curve: &Curve| -> Vec<(Vec3, Vec3, f32, f32)> {
        if curve.closed || curve.points.len() < 2 {
            return Vec::new();
        }
        let n = curve.points.len();
        let start_dir = curve.points[0] - curve.points[1];
        let end_dir = curve.points[n - 1] - curve.points[n - 2];
        let start_param = curve.params[0];
        let end_param = curve.params[n - 1];
        vec![
            (
                curve.points[0],
                start_dir,
                start_param,
                start_param - curve.params[1],
            ),
            (
                curve.points[n - 1],
                end_dir,
                end_param,
                end_param - curve.params[n - 2],
            ),
        ]
    };
    if !a.closed && a.points.len() >= 2 {
        for (ext_start, ext_dir, ext_param, ext_span) in extensions(a) {
            let ext_end = ext_start + ext_dir;
            for j in 0..b.points.len() - 1 {
                if let Some((s, t, c1, c2)) =
                    line_closest(ext_start, ext_end, b.points[j], b.points[j + 1], tolerance)
                    && s >= -1e-4
                    && s <= 1.0 + 1e-4
                    && t >= -1e-4
                    && t <= 1.0 + 1e-4
                {
                    push_unique_cross(
                        &mut out,
                        CurveCross {
                            position: (c1 + c2) * 0.5,
                            u: ext_param + ext_span * s.clamp(0.0, 1.0),
                            v: b.params[j] + (b.params[j + 1] - b.params[j]) * t.clamp(0.0, 1.0),
                            off: true,
                        },
                        tolerance,
                    );
                }
            }
        }
    }
    if !b.closed && b.points.len() >= 2 {
        for (ext_start, ext_dir, ext_param, ext_span) in extensions(b) {
            let ext_end = ext_start + ext_dir;
            for i in 0..a.points.len() - 1 {
                if let Some((s, t, c1, c2)) =
                    line_closest(a.points[i], a.points[i + 1], ext_start, ext_end, tolerance)
                    && s >= -1e-4
                    && s <= 1.0 + 1e-4
                    && t >= -1e-4
                    && t <= 1.0 + 1e-4
                {
                    push_unique_cross(
                        &mut out,
                        CurveCross {
                            position: (c1 + c2) * 0.5,
                            u: a.params[i] + (a.params[i + 1] - a.params[i]) * s.clamp(0.0, 1.0),
                            v: ext_param + ext_span * t.clamp(0.0, 1.0),
                            off: true,
                        },
                        tolerance,
                    );
                }
            }
        }
    }
    out
}

// ---- surfaces -----------------------------------------------------------------

/// One triangle of a surface with (u, v) parameters at each corner.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceTri {
    pub a: Vec3,
    pub b: Vec3,
    pub c: Vec3,
    pub ua: [f32; 2],
    pub ub: [f32; 2],
    pub uc: [f32; 2],
}

fn quad_tris(out: &mut Vec<SurfaceTri>, mesh: &crate::nurbs::SurfaceMesh) {
    let nu = mesh.u_params.len();
    let nv = mesh.v_params.len();
    for iu in 0..nu.saturating_sub(1) {
        for iv in 0..nv.saturating_sub(1) {
            let ia = iu * nv + iv;
            let ib = iu * nv + iv + 1;
            let ic = (iu + 1) * nv + iv + 1;
            let id = (iu + 1) * nv + iv;
            let ua = [mesh.u_params[iu], mesh.v_params[iv]];
            let ub = [mesh.u_params[iu], mesh.v_params[iv + 1]];
            let uc = [mesh.u_params[iu + 1], mesh.v_params[iv + 1]];
            let ud = [mesh.u_params[iu + 1], mesh.v_params[iv]];
            out.push(SurfaceTri {
                a: mesh.positions[ia],
                b: mesh.positions[ib],
                c: mesh.positions[ic],
                ua,
                ub,
                uc,
            });
            out.push(SurfaceTri {
                a: mesh.positions[ia],
                b: mesh.positions[ic],
                c: mesh.positions[id],
                ua,
                ub: uc,
                uc: ud,
            });
        }
    }
}

/// Tessellated triangles for analytic NURBS and Bezier surfaces at a chosen
/// tolerance, carrying the parametric UV grid.
pub fn analytic_surface_tris(prims: &[SurfacePrim], tolerance: f32) -> Vec<SurfaceTri> {
    let mut out = Vec::new();
    for prim in prims {
        if !prim.is_surface() {
            continue;
        }
        let tol = prim.tolerance.min(tolerance).clamp(0.002, 0.05);
        if let Some(mesh) = prim.tessellate_surface(tol) {
            quad_tris(&mut out, &mesh);
        }
    }
    out
}

/// Triangles of a polygon surface geometry. When the geometry carries point
/// attributes `u` and `v` they are interpolated at each corner; otherwise the
/// parameters are the triangle's barycentric weights.
pub fn mesh_surface_tris(geometry: &Geometry) -> Vec<SurfaceTri> {
    let us = geometry.attributes.floats.get("u");
    let vs = geometry.attributes.floats.get("v");
    let uv_at = |index: u32| -> Option<[f32; 2]> {
        let index = index as usize;
        Some([*us?.get(index)?, *vs?.get(index)?])
    };
    let mut out = Vec::new();
    for tri in geometry.indices.chunks_exact(3) {
        let (Some(&a), Some(&b), Some(&c)) = (
            geometry.positions.get(tri[0] as usize),
            geometry.positions.get(tri[1] as usize),
            geometry.positions.get(tri[2] as usize),
        ) else {
            continue;
        };
        let (ua, ub, uc) = match (uv_at(tri[0]), uv_at(tri[1]), uv_at(tri[2])) {
            (Some(ua), Some(ub), Some(uc)) => (ua, ub, uc),
            _ => ([1.0, 0.0], [0.0, 1.0], [0.0, 0.0]),
        };
        out.push(SurfaceTri {
            a,
            b,
            c,
            ua,
            ub,
            uc,
        });
    }
    out
}

/// Analytic surface primitives on a geometry.
pub fn surface_prims(geometry: &Geometry) -> Vec<SurfacePrim> {
    geometry
        .surfaces
        .iter()
        .filter(|prim| prim.is_surface())
        .cloned()
        .collect()
}

/// Result of a curve/surface intersection.
#[derive(Clone, Debug)]
pub struct SurfaceCross {
    pub position: Vec3,
    pub curve_u: f32,
    pub u: f32,
    pub v: f32,
    pub off: bool,
}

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
        let v = d1 / (d1 - d3).max(1e-16);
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
        let w = d2 / (d2 - d6).max(1e-16);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let denom = (d4 - d3) + (d5 - d6);
        let w = if denom.abs() < 1e-16 {
            0.0
        } else {
            (d4 - d3) / denom
        };
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = va + vb + vc;
    if denom.abs() < 1e-16 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let v = vb / denom;
    let w = vc / denom;
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

fn bary_uv(tri: &SurfaceTri, weights: [f32; 3]) -> [f32; 2] {
    [
        tri.ua[0] * weights[0] + tri.ub[0] * weights[1] + tri.uc[0] * weights[2],
        tri.ua[1] * weights[0] + tri.ub[1] * weights[1] + tri.uc[1] * weights[2],
    ]
}

fn refine_analytic_closest(
    prim: &SurfacePrim,
    p: Vec3,
    mut u: f32,
    mut v: f32,
    mut step: f32,
) -> (Vec3, f32, f32, f32) {
    let mut best = prim
        .eval_surface(u, v)
        .map(|sample| sample.position)
        .unwrap_or(Vec3::ZERO);
    let mut best_dist = best.distance_squared(p);
    let offsets = [
        (1.0f32, 0.0f32),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (1.0, 1.0),
        (1.0, -1.0),
        (-1.0, 1.0),
        (-1.0, -1.0),
    ];
    for _ in 0..48 {
        let mut improved = false;
        for (du, dv) in offsets {
            let nu = (u + du * step).clamp(0.0, 1.0);
            let nv = (v + dv * step).clamp(0.0, 1.0);
            if let Some(sample) = prim.eval_surface(nu, nv) {
                let dist = sample.position.distance_squared(p);
                if dist < best_dist {
                    best = sample.position;
                    best_dist = dist;
                    u = nu;
                    v = nv;
                    improved = true;
                }
            }
        }
        if !improved {
            step *= 0.5;
            if step < 1e-7 {
                break;
            }
        }
    }
    (best, u, v, best_dist.sqrt())
}

/// Closest point on analytic surfaces or a triangle list:
/// `(position, u, v, distance)`.
pub fn closest_on_surface(
    prims: &[SurfacePrim],
    tris: &[SurfaceTri],
    p: Vec3,
) -> Option<(Vec3, f32, f32, f32)> {
    let mut best: Option<(Vec3, f32, f32, f32)> = None;
    if !prims.is_empty() {
        for prim in prims {
            if !prim.is_surface() {
                continue;
            }
            let grid = 24usize;
            let mut best_uv = (0.0f32, 0.0f32);
            let mut best_d = f32::INFINITY;
            for iu in 0..=grid {
                let u = iu as f32 / grid as f32;
                for iv in 0..=grid {
                    let v = iv as f32 / grid as f32;
                    if let Some(sample) = prim.eval_surface(u, v) {
                        let d = sample.position.distance_squared(p);
                        if d < best_d {
                            best_d = d;
                            best_uv = (u, v);
                        }
                    }
                }
            }
            let (position, u, v, dist) =
                refine_analytic_closest(prim, p, best_uv.0, best_uv.1, 1.0 / grid as f32);
            if best.is_none_or(|current| dist < current.3) {
                best = Some((position, u, v, dist));
            }
        }
    }
    if best.is_none() && !tris.is_empty() {
        for tri in tris {
            let (position, weights) = closest_on_triangle(p, tri.a, tri.b, tri.c);
            let dist = position.distance(p);
            if best.is_none_or(|current| dist < current.3) {
                let uv = bary_uv(tri, weights);
                best = Some((position, uv[0], uv[1], dist));
            }
        }
    }
    best
}

fn ray_triangle(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<(f32, f32, f32)> {
    let e1 = b - a;
    let e2 = c - a;
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = origin - a;
    let u = inv * s.dot(h);
    if u < -1e-5 || u > 1.0 + 1e-5 {
        return None;
    }
    let q = s.cross(e1);
    let v = inv * dir.dot(q);
    if v < -1e-5 || u + v > 1.0 + 1e-5 {
        return None;
    }
    let t = inv * e2.dot(q);
    Some((t, u, v))
}

fn push_unique_surface_cross(out: &mut Vec<SurfaceCross>, hit: SurfaceCross, tolerance: f32) {
    let merge = tolerance.max(1e-4) * 3.0;
    if out
        .iter()
        .any(|existing| existing.position.distance(hit.position) <= merge)
    {
        return;
    }
    out.push(hit);
}

/// Intersections between a curve and a surface (analytic primitives or a
/// triangle list). Crossing hits come from segment/triangle tests; touches and
/// tangencies come from closest-point contacts within the tolerance.
pub fn intersect_curve_surface(
    curve: &Curve,
    prims: &[SurfacePrim],
    tris: &[SurfaceTri],
    tolerance: f32,
) -> Vec<SurfaceCross> {
    let tolerance = tolerance.max(1e-4);
    let mut out = Vec::new();
    for i in 0..curve.points.len() - 1 {
        let p = curve.points[i];
        let q = curve.points[i + 1];
        let dir = q - p;
        if dir.length_squared() < 1e-16 {
            continue;
        }
        for tri in tris {
            if let Some((t_hit, u_bary, v_bary)) = ray_triangle(p, dir, tri.a, tri.b, tri.c)
                && t_hit >= -1e-4
                && t_hit <= 1.0 + 1e-4
            {
                let clamped = t_hit.clamp(0.0, 1.0);
                let position = p + dir * clamped;
                let uv = bary_uv(tri, [1.0 - u_bary - v_bary, u_bary, v_bary]);
                let curve_u = curve.params[i] + (curve.params[i + 1] - curve.params[i]) * clamped;
                push_unique_surface_cross(
                    &mut out,
                    SurfaceCross {
                        position,
                        curve_u,
                        u: uv[0],
                        v: uv[1],
                        off: false,
                    },
                    tolerance,
                );
            }
        }
    }
    // Contacts and tangencies: curve samples that lie on or very near the
    // surface.
    let mut probes: Vec<Vec<(Vec3, f32)>> = Vec::new();
    probes.push(
        curve
            .points
            .iter()
            .enumerate()
            .map(|(index, point)| (*point, curve.params[index]))
            .collect(),
    );
    for probe in probes {
        for (point, param) in probe {
            let contact = if prims.is_empty() {
                let mut best: Option<(Vec3, f32, f32, f32)> = None;
                for tri in tris {
                    let (position, weights) = closest_on_triangle(point, tri.a, tri.b, tri.c);
                    let dist = position.distance(point);
                    if best.is_none_or(|current| dist < current.3) {
                        let uv = bary_uv(tri, weights);
                        best = Some((position, uv[0], uv[1], dist));
                    }
                }
                best
            } else {
                closest_on_surface(prims, tris, point)
            };
            if let Some((position, u, v, dist)) = contact
                && dist <= tolerance
            {
                push_unique_surface_cross(
                    &mut out,
                    SurfaceCross {
                        position,
                        curve_u: param,
                        u,
                        v,
                        off: false,
                    },
                    tolerance,
                );
            }
        }
    }
    out
}

/// Mean and Gaussian curvature of an analytic NURBS or Bezier surface at
/// `(u, v)`, from the first and second fundamental forms (finite differences
/// of the analytic position evaluation). Mean curvature is returned unsigned.
pub fn surface_curvature(prim: &SurfacePrim, u: f32, v: f32) -> (f32, f32) {
    if !prim.is_surface() {
        return (0.0, 0.0);
    }
    // 3e-3 keeps the mixed second-difference cancellation error small in f32.
    let h = 3e-3f32;
    let uc = u.clamp(h, 1.0 - h);
    let vc = v.clamp(h, 1.0 - h);
    let at = |a: f32, b: f32| prim.eval_surface(a, b).map(|sample| sample.position);
    let (Some(p0), Some(pu1), Some(pu0), Some(pv1), Some(pv0)) = (
        at(uc, vc),
        at(uc + h, vc),
        at(uc - h, vc),
        at(uc, vc + h),
        at(uc, vc - h),
    ) else {
        return (0.0, 0.0);
    };
    let (Some(pp), Some(pm), Some(mp), Some(mm)) = (
        at(uc + h, vc + h),
        at(uc + h, vc - h),
        at(uc - h, vc + h),
        at(uc - h, vc - h),
    ) else {
        return (0.0, 0.0);
    };
    let su = (pu1 - pu0) / (2.0 * h);
    let sv = (pv1 - pv0) / (2.0 * h);
    let suu = (pu1 - 2.0 * p0 + pu0) / (h * h);
    let svv = (pv1 - 2.0 * p0 + pv0) / (h * h);
    let suv = (pp - pm - mp + mm) / (4.0 * h * h);
    let normal = prim
        .eval_surface(uc, vc)
        .map(|sample| sample.normal)
        .unwrap_or_else(|| sv.cross(su).normalize_or_zero());
    let e = su.dot(su);
    let f = su.dot(sv);
    let g = sv.dot(sv);
    let l = suu.dot(normal);
    let m = suv.dot(normal);
    let n = svv.dot(normal);
    let denom = e * g - f * f;
    if denom.abs() < 1e-14 {
        return (0.0, 0.0);
    }
    let mean = (e * n - 2.0 * f * m + g * l) / (2.0 * denom);
    let gaussian = (l * n - m * m) / denom;
    if !mean.is_finite() || !gaussian.is_finite() {
        (0.0, 0.0)
    } else {
        (mean.abs(), gaussian)
    }
}

/// Discrete mean and Gaussian curvature for a triangle mesh. Mean curvature
/// uses the cotangent Laplace-Beltrami operator, Gaussian curvature the angle
/// defect over the barycentric vertex area.
pub fn mesh_curvature(geometry: &Geometry) -> (Vec<f32>, Vec<f32>) {
    let count = geometry.point_count();
    let mut mean = vec![0.0f32; count];
    let mut gaussian = vec![0.0f32; count];
    if geometry.tri_count() == 0 || count == 0 {
        return (mean, gaussian);
    }
    let mut lap = vec![Vec3::ZERO; count];
    let mut area = vec![0.0f32; count];
    let mut angle_sum = vec![0.0f32; count];
    let mut on_mesh = vec![false; count];
    let mut normal_sum = vec![Vec3::ZERO; count];
    let cot = |angle: f32| -> f32 {
        let s = angle.sin();
        if s.abs() < 1e-5 { 0.0 } else { angle.cos() / s }
    };
    for tri in geometry.indices.chunks_exact(3) {
        let (Some(&pa), Some(&pb), Some(&pc)) = (
            geometry.positions.get(tri[0] as usize),
            geometry.positions.get(tri[1] as usize),
            geometry.positions.get(tri[2] as usize),
        ) else {
            continue;
        };
        let indices = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let points = [pa, pb, pc];
        let cross = (pb - pa).cross(pc - pa);
        let face_area = 0.5 * cross.length();
        let face_normal = cross.normalize_or_zero();
        if face_area < 1e-14 {
            continue;
        }
        for k in 0..3 {
            let i = indices[k];
            let a = points[(k + 1) % 3];
            let b = points[(k + 2) % 3];
            let origin = points[k];
            on_mesh[i] = true;
            area[i] += face_area / 3.0;
            normal_sum[i] += face_normal * face_area;
            let u = (a - origin).normalize_or_zero();
            let v = (b - origin).normalize_or_zero();
            let angle = u.dot(v).clamp(-1.0, 1.0).acos();
            angle_sum[i] += angle;
            let w = cot(angle);
            if w.is_finite() {
                let left = indices[(k + 1) % 3];
                let right = indices[(k + 2) % 3];
                lap[left] += (b - a) * w;
                lap[right] += (a - b) * w;
            }
        }
    }
    for index in 0..count {
        if !on_mesh[index] {
            continue;
        }
        let a = area[index];
        if a <= 1e-14 {
            continue;
        }
        let normal = if geometry
            .normals
            .get(index)
            .is_some_and(|n| n.length_squared() > 0.25)
        {
            geometry.normals[index].normalize_or_zero()
        } else {
            normal_sum[index].normalize_or_zero()
        };
        let laplacian = lap[index] / (2.0 * a);
        let signed = 0.5 * laplacian.dot(normal);
        mean[index] = if signed.is_finite() {
            signed.abs()
        } else {
            0.0
        };
        let full = TAU;
        let defect = full - angle_sum[index];
        let k = defect / a;
        gaussian[index] = if k.is_finite() { k } else { 0.0 };
    }
    (mean, gaussian)
}

// ---- parameters -----------------------------------------------------------------

/// Evaluate NURBS/Bezier primitives at `(u, v)` (curves use `u`).
fn evaluate_mode(first: &Geometry, second: Option<&Geometry>, p: &Values) -> Geometry {
    let prims: Vec<&SurfacePrim> = first.surfaces.iter().collect();
    if prims.is_empty() {
        return fail(
            "Evaluate needs NURBS or Bezier curves or surfaces on input 1; connect NURBS Surface, Bezier Patch, NURBS Curve or Bezier Curve.",
        );
    }
    let queries: Vec<[f32; 2]> = match second {
        Some(query) if query.point_count() > 0 => {
            let us = query.attributes.floats.get("u");
            let vs = query.attributes.floats.get("v");
            query
                .positions
                .iter()
                .enumerate()
                .map(|(index, _)| {
                    let u = us
                        .and_then(|column| column.get(index).copied())
                        .unwrap_or(p.f(P_U));
                    let v = vs
                        .and_then(|column| column.get(index).copied())
                        .unwrap_or(p.f(P_V));
                    [u, v]
                })
                .collect()
        }
        _ => vec![[p.f(P_U), p.f(P_V)]],
    };
    let mut positions = Vec::new();
    let mut us = Vec::new();
    let mut vs = Vec::new();
    let mut tangents = Vec::new();
    let mut tangent_vs = Vec::new();
    let mut normals = Vec::new();
    let mut offs = Vec::new();
    let mut query_ids = Vec::new();
    let mut hits = Vec::new();
    let mut kinds: Vec<String> = Vec::new();
    for (query_index, query) in queries.iter().enumerate() {
        let [u, v] = *query;
        for prim in &prims {
            if prim.is_surface() {
                let cu = u.clamp(0.0, 1.0);
                let cv = v.clamp(0.0, 1.0);
                let off = (u - cu).abs() > 1e-5 || (v - cv).abs() > 1e-5;
                if let Some(sample) = prim.eval_surface(cu, cv) {
                    positions.push(sample.position);
                    us.push(cu);
                    vs.push(cv);
                    tangents.push(sample.tangent_u);
                    tangent_vs.push(sample.tangent_v);
                    normals.push(sample.normal);
                    offs.push(if off { 1.0 } else { 0.0 });
                    query_ids.push(query_index as f32);
                    hits.push(1.0);
                    if !kinds.contains(&prim.kind) {
                        kinds.push(prim.kind.clone());
                    }
                }
            } else if prim.is_curve() {
                let cu = u.clamp(0.0, 1.0);
                let off = (u - cu).abs() > 1e-5;
                if let Some(sample) = prim.eval_curve(cu) {
                    positions.push(sample.position);
                    us.push(cu);
                    vs.push(0.0);
                    tangents.push(sample.tangent);
                    tangent_vs.push(Vec3::ZERO);
                    normals.push(sample.normal);
                    offs.push(if off { 1.0 } else { 0.0 });
                    query_ids.push(query_index as f32);
                    hits.push(1.0);
                    if !kinds.contains(&prim.kind) {
                        kinds.push(prim.kind.clone());
                    }
                }
            }
        }
    }
    let mut out = point_output(&positions);
    out.attributes.floats.insert("u".to_string(), us);
    out.attributes.floats.insert("v".to_string(), vs);
    out.attributes
        .vectors
        .insert("tangent".to_string(), tangents);
    out.attributes
        .vectors
        .insert("tangentv".to_string(), tangent_vs);
    out.attributes.vectors.insert("normal".to_string(), normals);
    out.attributes
        .floats
        .insert("off".to_string(), offs.clone());
    out.attributes.floats.insert("hit".to_string(), hits);
    out.attributes.floats.insert("query".to_string(), query_ids);
    let off_count = offs.iter().filter(|value| **value > 0.5).count();
    detail_float(&mut out, "eval_count", positions.len() as f32);
    detail_float(&mut out, "off_count", off_count as f32);
    detail_text(
        &mut out,
        "surface_kind",
        &if kinds.is_empty() {
            "none".to_string()
        } else {
            kinds.join(", ")
        },
    );
    out
}

// ---- modes ----------------------------------------------------------------------

fn closest_point_mode(first: &Geometry, second: Option<&Geometry>, p: &Values) -> Geometry {
    let curves = extract_curves(first);
    let mut prims = surface_prims(first);
    let has_mesh = first.tri_count() > 0;
    let use_curve = !curves.is_empty() && prims.is_empty() && !has_mesh;
    if use_curve {
        let queries: Vec<Vec3> = match second {
            Some(query) if query.point_count() > 0 => query.positions.clone(),
            _ => vec![p.v(P_POSITION)],
        };
        if queries.len() > 100_000 {
            return fail("Closest Point: too many query points (limit 100000).");
        }
        let mut out_positions = Vec::with_capacity(queries.len());
        let mut closest = Vec::with_capacity(queries.len());
        let mut dists = Vec::with_capacity(queries.len());
        let mut us = Vec::with_capacity(queries.len());
        let mut misses = Vec::new();
        for query in &queries {
            match closest_on_curves(&curves, *query) {
                Some((position, param, dist, index)) => {
                    out_positions.push(position);
                    closest.push(position);
                    dists.push(dist);
                    us.push(param);
                    misses.push(index as f32);
                }
                None => {
                    out_positions.push(Vec3::ZERO);
                    closest.push(Vec3::ZERO);
                    dists.push(-1.0);
                    us.push(0.0);
                    misses.push(-1.0);
                }
            }
        }
        let mut out = point_output(&out_positions);
        out.attributes
            .vectors
            .insert("closest".to_string(), closest);
        out.attributes
            .vectors
            .insert("query".to_string(), queries.clone());
        out.attributes.floats.insert("dist".to_string(), dists);
        out.attributes.floats.insert("u".to_string(), us);
        out.attributes.floats.insert("curve".to_string(), misses);
        detail_float(&mut out, "query_count", queries.len() as f32);
        detail_text(&mut out, "target", "curve");
        return out;
    }
    let tris = if prims.is_empty() {
        if !has_mesh {
            let _ = &mut prims;
            return fail("Closest Point: the input has no curves or surfaces to query.");
        }
        mesh_surface_tris(first)
    } else {
        analytic_surface_tris(&prims, 0.006)
    };
    let queries: Vec<Vec3> = match second {
        Some(query) if query.point_count() > 0 => query.positions.clone(),
        _ => vec![p.v(P_POSITION)],
    };
    if queries.len() > 100_000 {
        return fail("Closest Point: too many query points (limit 100000).");
    }
    let mut out_positions = Vec::with_capacity(queries.len());
    let mut closest = Vec::with_capacity(queries.len());
    let mut dists = Vec::with_capacity(queries.len());
    let mut us = Vec::with_capacity(queries.len());
    let mut vs = Vec::with_capacity(queries.len());
    for query in &queries {
        match closest_on_surface(&prims, &tris, *query) {
            Some((position, u, v, dist)) => {
                out_positions.push(position);
                closest.push(position);
                dists.push(dist);
                us.push(u);
                vs.push(v);
            }
            None => {
                out_positions.push(Vec3::ZERO);
                closest.push(Vec3::ZERO);
                dists.push(-1.0);
                us.push(0.0);
                vs.push(0.0);
            }
        }
    }
    let mut out = point_output(&out_positions);
    out.attributes
        .vectors
        .insert("closest".to_string(), closest);
    out.attributes
        .vectors
        .insert("query".to_string(), queries.clone());
    out.attributes.floats.insert("dist".to_string(), dists);
    out.attributes.floats.insert("u".to_string(), us);
    out.attributes.floats.insert("v".to_string(), vs);
    detail_float(&mut out, "query_count", queries.len() as f32);
    detail_text(&mut out, "target", "surface");
    out
}

fn curve_curve_mode(first: &Geometry, second: Option<&Geometry>) -> Geometry {
    let Some(second) = second else {
        return fail(
            "Curve/Curve Intersect: input 2 is not connected. Connect a second curve geometry.",
        );
    };
    let curves_a = extract_curves(first);
    let curves_b = extract_curves(second);
    if curves_a.is_empty() || curves_b.is_empty() {
        return fail(
            "Curve/Curve Intersect: both inputs need curve primitives (polygon, spline, NURBS or Bezier curves).",
        );
    }
    let refs: Vec<&Curve> = curves_a.iter().chain(curves_b.iter()).collect();
    let scale = curve_scale(&refs);
    let tolerance = (scale * 1e-3).max(2e-4);
    let mut hits: Vec<CurveCross> = Vec::new();
    for a in &curves_a {
        for b in &curves_b {
            for hit in intersect_curves(a, b, tolerance) {
                push_unique_cross(&mut hits, hit, tolerance);
            }
        }
    }
    let positions: Vec<Vec3> = hits.iter().map(|hit| hit.position).collect();
    let mut out = point_output(&positions);
    out.attributes
        .floats
        .insert("u".to_string(), hits.iter().map(|hit| hit.u).collect());
    out.attributes
        .floats
        .insert("v".to_string(), hits.iter().map(|hit| hit.v).collect());
    out.attributes
        .floats
        .insert("hit".to_string(), vec![1.0; hits.len()]);
    out.attributes.floats.insert(
        "off".to_string(),
        hits.iter()
            .map(|hit| if hit.off { 1.0 } else { 0.0 })
            .collect(),
    );
    let on_count = hits.iter().filter(|hit| !hit.off).count();
    detail_float(&mut out, "hit_count", on_count as f32);
    detail_float(&mut out, "off_count", (hits.len() - on_count) as f32);
    detail_float(&mut out, "intersection_count", hits.len() as f32);
    detail_text(&mut out, "kind", "curve/curve");
    out
}

fn curve_surface_mode(first: &Geometry, second: Option<&Geometry>) -> Geometry {
    let Some(second) = second else {
        return fail(
            "Curve/Surface Intersect: input 2 is not connected. Connect curves and a surface on the two inputs.",
        );
    };
    // Pick which input holds the curves and which the surface.
    let (curves, surface) = {
        let curves_first = extract_curves(first);
        let prims_second = surface_prims(second);
        let tris_second = if prims_second.is_empty() {
            mesh_surface_tris(second)
        } else {
            Vec::new()
        };
        if !curves_first.is_empty() && (!prims_second.is_empty() || !tris_second.is_empty()) {
            (curves_first, (prims_second, tris_second))
        } else {
            let curves_second = extract_curves(second);
            let prims_first = surface_prims(first);
            let tris_first = if prims_first.is_empty() {
                mesh_surface_tris(first)
            } else {
                Vec::new()
            };
            if !curves_second.is_empty() && (!prims_first.is_empty() || !tris_first.is_empty()) {
                (curves_second, (prims_first, tris_first))
            } else {
                return fail(
                    "Curve/Surface Intersect: one input needs curve primitives and the other needs a surface (NURBS/Bezier surface or polygon mesh).",
                );
            }
        }
    };
    let (prims, mut tris) = surface;
    if !prims.is_empty() {
        tris = analytic_surface_tris(&prims, 0.006);
    }
    let mut scale = 1.0f32;
    {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for curve in &curves {
            for point in &curve.points {
                min = min.min(*point);
                max = max.max(*point);
            }
        }
        for tri in &tris {
            for point in [tri.a, tri.b, tri.c] {
                min = min.min(point);
                max = max.max(point);
            }
        }
        if min.is_finite() && max.is_finite() {
            scale = (max - min).length().max(1e-3);
        }
    }
    let tolerance = (scale * 1e-3).max(2e-4);
    let mut hits: Vec<SurfaceCross> = Vec::new();
    for curve in &curves {
        for hit in intersect_curve_surface(curve, &prims, &tris, tolerance.max(0.004)) {
            push_unique_surface_cross(&mut hits, hit, tolerance);
        }
    }
    let positions: Vec<Vec3> = hits.iter().map(|hit| hit.position).collect();
    let mut out = point_output(&positions);
    out.attributes.floats.insert(
        "curveu".to_string(),
        hits.iter().map(|hit| hit.curve_u).collect(),
    );
    out.attributes
        .floats
        .insert("u".to_string(), hits.iter().map(|hit| hit.u).collect());
    out.attributes
        .floats
        .insert("v".to_string(), hits.iter().map(|hit| hit.v).collect());
    out.attributes
        .floats
        .insert("hit".to_string(), vec![1.0; hits.len()]);
    out.attributes.floats.insert(
        "off".to_string(),
        hits.iter()
            .map(|hit| if hit.off { 1.0 } else { 0.0 })
            .collect(),
    );
    let on_count = hits.iter().filter(|hit| !hit.off).count();
    detail_float(&mut out, "hit_count", on_count as f32);
    detail_float(&mut out, "off_count", (hits.len() - on_count) as f32);
    detail_float(&mut out, "intersection_count", hits.len() as f32);
    detail_text(&mut out, "kind", "curve/surface");
    out
}

fn assign_arclength_columns(out: &mut Geometry, curves: &[Curve]) -> f32 {
    let count = out.point_count();
    let mut arclength = vec![0.0f32; count];
    let mut lengths = vec![0.0f32; count];
    let mut assigned = vec![false; count];
    // Analytic curves: their geometry keeps sampled point ids in the curve
    // sidecar and the native parameter in `curveu`.
    let mut analytic_index = 0usize;
    for side in &out.curves {
        let curve = curves.get(analytic_index);
        let is_parametric = matches!(side.kind.as_str(), "nurbs" | "bezier");
        if !is_parametric {
            continue;
        }
        let Some(curve) = curve else {
            break;
        };
        analytic_index += 1;
        let curveu = out.attributes.floats.get("curveu").cloned();
        let samples = side.points.len();
        for (j, &point) in side.points.iter().enumerate() {
            let index = point as usize;
            if index >= count {
                continue;
            }
            let param = curveu
                .as_ref()
                .and_then(|column| column.get(index).copied())
                .unwrap_or_else(|| j as f32 / samples.saturating_sub(1).max(1) as f32);
            arclength[index] = curve.arc_at_param(param);
            lengths[index] = curve.length;
            assigned[index] = true;
        }
        for &handle in &side.handles {
            let index = handle as usize;
            if index < count && !assigned[index] {
                lengths[index] = curve.length;
            }
        }
    }
    // Polygon and spline chains in the topology.
    if let Some(topology) = out.active_topology() {
        for prim in &topology.prims {
            if !prim.triangles.is_empty() || prim.points.len() < 2 {
                continue;
            }
            if prim.is_polyline() && matches!(prim.kind.as_str(), "nurbs" | "bezier") {
                continue;
            }
            let chain: Vec<usize> = prim
                .points
                .iter()
                .map(|index| *index as usize)
                .filter(|index| *index < count)
                .collect();
            if chain.len() < 2 {
                continue;
            }
            let sampled: Vec<(usize, Vec3)> = if prim.kind == "spline" {
                let controls: Vec<Vec3> = chain.iter().map(|index| out.positions[*index]).collect();
                let closed =
                    controls.len() > 2 && controls[0].distance(controls[controls.len() - 1]) < 1e-6;
                let samples = crate::sop_spline::sample_spline(&controls, closed, 8);
                // Map every control point to its nearest sample.
                chain
                    .iter()
                    .map(|index| {
                        let point = out.positions[*index];
                        let nearest = samples
                            .iter()
                            .copied()
                            .min_by(|a, b| {
                                a.distance_squared(point)
                                    .partial_cmp(&b.distance_squared(point))
                                    .unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .unwrap_or(point);
                        (*index, nearest)
                    })
                    .collect()
            } else {
                chain
                    .iter()
                    .map(|index| (*index, out.positions[*index]))
                    .collect()
            };
            let mut total = 0.0f32;
            let mut running = vec![0.0f32; sampled.len()];
            for j in 1..sampled.len() {
                let step = sampled[j].1.distance(sampled[j - 1].1);
                total += step;
                running[j] = total;
            }
            for (j, (index, _)) in sampled.iter().enumerate() {
                if !assigned[*index] {
                    arclength[*index] = running[j];
                    lengths[*index] = total;
                    assigned[*index] = true;
                }
            }
        }
    }
    // Anything still unassigned (a sidecar-only geometry): use the curves in
    // order across the remaining points.
    if assigned.iter().all(|value| !value) {
        let mut cursor = 0usize;
        for curve in curves {
            let take = curve.points.len().min(count.saturating_sub(cursor));
            for j in 0..take {
                arclength[cursor + j] = curve.arc[j];
                lengths[cursor + j] = curve.length;
            }
            cursor += take;
            if cursor >= count {
                break;
            }
        }
    }
    out.attributes
        .floats
        .insert("arclength".to_string(), arclength);
    out.attributes
        .floats
        .insert("curve_length".to_string(), lengths);
    curves.iter().map(|curve| curve.length).sum()
}

fn arc_length_mode(first: &Geometry) -> Geometry {
    let curves = extract_curves(first);
    if curves.is_empty() {
        return fail("Arc Length: the input has no curves to measure.");
    }
    let mut out = first.clone();
    let total = assign_arclength_columns(&mut out, &curves);
    let max_arclength = out
        .attributes
        .floats
        .get("arclength")
        .and_then(|column| {
            column
                .iter()
                .copied()
                .fold(None, |acc: Option<f32>, value| {
                    Some(acc.map_or(value, |a| a.max(value)))
                })
        })
        .unwrap_or(0.0);
    detail_float(&mut out, "curve_length", total);
    detail_float(&mut out, "curve_count", curves.len() as f32);
    detail_float(&mut out, "arclength_max", max_arclength);
    out
}

fn carve_mode(first: &Geometry, p: &Values) -> Geometry {
    let curves = extract_curves(first);
    if curves.is_empty() {
        return fail("Carve by Length: the input has no curves to carve.");
    }
    let start = p.f(P_START).max(0.0);
    let end = p.f(P_END);
    if !end.is_finite() || end <= start {
        return fail(format!(
            "Carve by Length: End ({end}) must be greater than Start ({start})."
        ));
    }
    let mut out = Geometry::new();
    let mut prims: Vec<TopologyPrim> = Vec::new();
    let mut arclength: Vec<f32> = Vec::new();
    let mut lengths: Vec<f32> = Vec::new();
    let mut ids: Vec<f32> = Vec::new();
    let mut carved_total = 0.0f32;
    let mut carved_count = 0usize;
    for (curve_index, curve) in curves.iter().enumerate() {
        let Some((points, arc)) = carve_curve(curve, start, end) else {
            continue;
        };
        let piece_length = arc.last().copied().unwrap_or(0.0);
        if points.len() < 2 || piece_length <= 1e-6 {
            continue;
        }
        let base = out.point_count() as u32;
        for point in &points {
            out.add_point(*point, Vec3::Y, GOLD, 1.0);
        }
        let ring: Vec<u32> = (0..points.len() as u32).map(|index| base + index).collect();
        prims.push(TopologyPrim {
            kind: "polyline".to_string(),
            points: ring,
            triangles: Vec::new(),
        });
        arclength.extend_from_slice(&arc);
        lengths.extend(std::iter::repeat_n(piece_length, points.len()));
        ids.extend(std::iter::repeat_n(curve_index as f32, points.len()));
        carved_total += piece_length;
        carved_count += 1;
    }
    out.topology = Some(Topology { prims });
    out.attributes
        .floats
        .insert("arclength".to_string(), arclength);
    out.attributes
        .floats
        .insert("curve_length".to_string(), lengths);
    out.attributes.floats.insert("curveid".to_string(), ids);
    detail_float(&mut out, "carve_count", carved_count as f32);
    detail_float(&mut out, "carve_length", carved_total);
    detail_float(
        &mut out,
        "source_length",
        curves.iter().map(|curve| curve.length).sum(),
    );
    out
}

fn frames_mode(first: &Geometry, p: &Values) -> Geometry {
    let curves = extract_curves(first);
    if curves.is_empty() {
        return fail("Frames: the input has no curves.");
    }
    let count = p.iv(P_SAMPLES).clamp(2, 512) as usize;
    let up = p.v(P_UP);
    let twist = p.f(P_TWIST);
    let mut positions = Vec::new();
    let mut us = Vec::new();
    let mut arclengths = Vec::new();
    let mut tangents = Vec::new();
    let mut normals = Vec::new();
    let mut ups = Vec::new();
    let mut ids = Vec::new();
    let mut frame_ids = Vec::new();
    for (curve_index, curve) in curves.iter().enumerate() {
        let frames = curve_frames(curve, count, up, twist);
        for (frame_index, frame) in frames.iter().enumerate() {
            positions.push(frame.position);
            us.push(frame.u);
            arclengths.push(frame.arclength);
            tangents.push(frame.tangent);
            normals.push(frame.normal);
            ups.push(frame.up);
            ids.push(curve_index as f32);
            frame_ids.push(frame_index as f32);
        }
    }
    let mut out = point_output(&positions);
    out.attributes.floats.insert("u".to_string(), us);
    out.attributes
        .floats
        .insert("arclength".to_string(), arclengths);
    out.attributes
        .vectors
        .insert("tangent".to_string(), tangents);
    out.attributes.vectors.insert("normal".to_string(), normals);
    out.attributes.vectors.insert("up".to_string(), ups);
    out.attributes.floats.insert("curveid".to_string(), ids);
    out.attributes.floats.insert("frame".to_string(), frame_ids);
    detail_float(&mut out, "frame_count", positions.len() as f32);
    detail_float(&mut out, "curve_count", curves.len() as f32);
    detail_float(&mut out, "samples_per_curve", count as f32);
    out
}

fn curvature_mode(first: &Geometry) -> Geometry {
    let mut out = first.clone();
    let count = out.point_count();
    if count == 0 {
        return fail("Curvature: the input geometry is empty.");
    }
    let mut mean = vec![0.0f32; count];
    let mut gaussian = vec![0.0f32; count];
    let mut assigned = vec![false; count];
    let prims: Vec<&SurfacePrim> = out.surfaces.iter().collect();
    let analytic_surfaces: Vec<&SurfacePrim> =
        prims.iter().copied().filter(|p| p.is_surface()).collect();
    let analytic_curves: Vec<&SurfacePrim> =
        prims.iter().copied().filter(|p| p.is_curve()).collect();
    // Analytic surfaces: map grid blocks by the `u`/`v` columns or directly
    // when there is one surface.
    if !analytic_surfaces.is_empty() {
        let us = out.attributes.floats.get("u").cloned();
        let vs = out.attributes.floats.get("v").cloned();
        if let (Some(ucol), Some(vcol)) = (us, vs) {
            if analytic_surfaces.len() == 1 {
                let prim = analytic_surfaces[0];
                for index in 0..count {
                    if let (Some(&u), Some(&v)) = (ucol.get(index), vcol.get(index))
                        && u.is_finite()
                        && v.is_finite()
                    {
                        let (h, k) = surface_curvature(prim, u, v);
                        mean[index] = h;
                        gaussian[index] = k;
                        assigned[index] = true;
                    }
                }
            } else {
                let mut cursor = 0usize;
                for prim in &analytic_surfaces {
                    let Some(mesh) = prim.tessellate_surface(prim.tolerance.min(0.05)) else {
                        continue;
                    };
                    let block = mesh.u_params.len() * mesh.v_params.len();
                    if cursor + block > count {
                        break;
                    }
                    let matches = ucol
                        .get(cursor)
                        .zip(vcol.get(cursor))
                        .is_some_and(|(u, v)| {
                            (*u - mesh.u_params[0]).abs() < 1e-3
                                && (*v - mesh.v_params[0]).abs() < 1e-3
                        })
                        && ucol
                            .get(cursor + block - 1)
                            .zip(vcol.get(cursor + block - 1))
                            .is_some_and(|(u, v)| {
                                (*u - mesh.u_params[mesh.u_params.len() - 1]).abs() < 1e-3
                                    && (*v - mesh.v_params[mesh.v_params.len() - 1]).abs() < 1e-3
                            });
                    if matches {
                        for index in cursor..cursor + block {
                            let u = ucol[index];
                            let v = vcol[index];
                            let (h, k) = surface_curvature(prim, u, v);
                            mean[index] = h;
                            gaussian[index] = k;
                            assigned[index] = true;
                        }
                        cursor += block;
                    }
                }
            }
        }
    }
    // Analytic curves: their sampled point ids live in the curve sidecar.
    let mut analytic_index = 0usize;
    if !analytic_curves.is_empty() {
        let curveu = out.attributes.floats.get("curveu").cloned();
        for side in &out.curves {
            let is_parametric = matches!(side.kind.as_str(), "nurbs" | "bezier");
            if !is_parametric {
                continue;
            }
            let Some(prim) = analytic_curves.get(analytic_index) else {
                break;
            };
            analytic_index += 1;
            let samples = side.points.len();
            for (j, &point) in side.points.iter().enumerate() {
                let index = point as usize;
                if index >= count || assigned[index] {
                    continue;
                }
                let param = curveu
                    .as_ref()
                    .and_then(|column| column.get(index).copied())
                    .unwrap_or_else(|| j as f32 / samples.saturating_sub(1).max(1) as f32);
                mean[index] = analytic_curve_curvature(prim, param);
                assigned[index] = true;
            }
        }
        if analytic_curves.len() == 1 && out.curves.is_empty() && count == 1 {
            mean[0] = analytic_curve_curvature(analytic_curves[0], 0.0);
            assigned[0] = true;
        }
    }
    // Polygon and spline curves: discrete curvature per chain vertex.
    if let Some(topology) = out.active_topology() {
        for prim in &topology.prims {
            if !prim.triangles.is_empty() || prim.points.len() < 3 {
                continue;
            }
            if prim.is_polyline() && matches!(prim.kind.as_str(), "nurbs" | "bezier") {
                continue;
            }
            if prim.kind == "spline" {
                let controls: Vec<Vec3> = prim
                    .points
                    .iter()
                    .filter_map(|index| out.positions.get(*index as usize).copied())
                    .collect();
                if controls.len() < 3 {
                    continue;
                }
                let closed = controls[0].distance(controls[controls.len() - 1]) < 1e-6;
                let samples = crate::sop_spline::sample_spline(&controls, closed, 8);
                let values = polyline_curvatures(&samples, closed);
                for &index in &prim.points {
                    let idx = index as usize;
                    if idx >= count || assigned[idx] {
                        continue;
                    }
                    let point = out.positions[idx];
                    let nearest = samples
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| {
                            a.distance_squared(point)
                                .partial_cmp(&b.distance_squared(point))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    mean[idx] = values.get(nearest).copied().unwrap_or(0.0);
                    assigned[idx] = true;
                }
                continue;
            }
            if !prim.is_polyline() {
                continue;
            }
            let chain: Vec<usize> = prim
                .points
                .iter()
                .map(|index| *index as usize)
                .filter(|index| *index < count)
                .collect();
            if chain.len() < 3 {
                continue;
            }
            let points: Vec<Vec3> = chain.iter().map(|index| out.positions[*index]).collect();
            let closed = points[0].distance(points[points.len() - 1]) < 1e-6;
            let values = polyline_curvatures(&points, closed);
            for (j, &index) in chain.iter().enumerate() {
                if !assigned[index] {
                    mean[index] = values[j];
                    assigned[index] = true;
                }
            }
        }
    }
    // Triangle mesh surfaces: discrete cotangent curvature for every point
    // that is not already covered by an analytic surface or curve.
    if out.tri_count() > 0 && assigned.iter().any(|value| !value) {
        let (mesh_mean, mesh_gauss) = mesh_curvature(&out);
        let mut on_mesh = vec![false; count];
        for tri in out.indices.chunks_exact(3) {
            for index in tri {
                if let Some(flag) = on_mesh.get_mut(*index as usize) {
                    *flag = true;
                }
            }
        }
        for index in 0..count {
            if !assigned[index] && on_mesh[index] {
                mean[index] = mesh_mean[index];
                gaussian[index] = mesh_gauss[index];
            }
        }
    }
    for value in mean.iter_mut().chain(gaussian.iter_mut()) {
        if !value.is_finite() {
            *value = 0.0;
        }
    }
    let max_curvature = mean.iter().copied().fold(0.0f32, f32::max);
    out.attributes.floats.insert("curvature".to_string(), mean);
    out.attributes
        .floats
        .insert("gaussian".to_string(), gaussian);
    detail_float(&mut out, "curvature_points", count as f32);
    detail_float(&mut out, "curvature_max", max_curvature);
    detail_text(&mut out, "curvature_domain", "curve and surface");
    out
}

/// Evaluate the Curve/Surface Query SOP. Returns `None` for every other kind.
pub fn eval_query(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let mode = p.ev(P_MODE).min(MODES.len() - 1);
    let first = inputs.first().copied().flatten();
    let second = inputs.get(1).copied().flatten();
    let Some(first) = first else {
        return fail("input 1 is not connected.");
    };
    match mode {
        0 => closest_point_mode(first, second, p),
        1 => curve_curve_mode(first, second),
        2 => curve_surface_mode(first, second),
        3 => arc_length_mode(first),
        4 => carve_mode(first, p),
        5 => frames_mode(first, p),
        6 => curvature_mode(first),
        _ => evaluate_mode(first, second, p),
    }
}

#[cfg(test)]
#[path = "curve_query_tests.rs"]
mod tests;
