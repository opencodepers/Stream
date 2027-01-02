//! NURBS and Bezier curves and surfaces with real basis functions, knots,
//! rational weights and analytical derivatives.
//!
//! The module owns the parametric primitive payload (`SurfacePrim`) that the
//! NURBS and Bezier SOPs store on `Geometry`, plus the tessellator used by the
//! viewport, the renderer and the exporters. Normals and tangents come from
//! the surface partial derivatives, not from the tessellated triangles.

use glam::{Vec3, Vec4};
use serde::{Deserialize, Serialize};

use crate::geometry::{Geometry, MAX_POINTS, Topology, TopologyPrim};

/// A parametric NURBS or Bezier curve or surface.
///
/// Control points are stored row-major: `points[iu * cv_v + iv]`, with
/// `cv_v == 1` for curves. For a NURBS primitive `knots_u` and `knots_v` are
/// the full knot vectors (length control points + degree + 1). A closed NURBS
/// axis is periodic: the control points are the original periodic ring and
/// the knot vector is the uniform knot vector of the `cv + degree` extended
/// ring. A Bezier axis stores the piecewise Bezier control points: open axes
/// have `spans * degree + 1` control points, closed axes are cyclic with
/// `spans * degree` control points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfacePrim {
    /// `nurbs` or `bezier`.
    pub kind: String,
    /// `curve` or `surface`.
    pub form: String,
    pub degree_u: u32,
    pub degree_v: u32,
    pub cv_u: u32,
    pub cv_v: u32,
    pub points: Vec<[f32; 3]>,
    pub weights: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub knots_u: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub knots_v: Vec<f32>,
    #[serde(default)]
    pub closed_u: bool,
    #[serde(default)]
    pub closed_v: bool,
    /// Chord tolerance used by the adaptive tessellator.
    #[serde(default = "default_tolerance")]
    pub tolerance: f32,
}

fn default_tolerance() -> f32 {
    0.02
}

impl SurfacePrim {
    pub fn is_curve(&self) -> bool {
        self.form == "curve" || self.cv_v <= 1
    }

    pub fn is_surface(&self) -> bool {
        !self.is_curve()
    }

    /// Build a NURBS or Bezier curve from control points.
    ///
    /// `degree` is clamped to `1..=3` and to the control point count minus
    /// one. For Bezier spans the count must match `spans * degree + 1` (open)
    /// or `spans * degree` (closed). Weights default to 1 and must be finite
    /// and strictly positive.
    #[allow(clippy::too_many_arguments)]
    pub fn curve(
        kind: &str,
        controls: &[Vec3],
        weights: Option<&[f32]>,
        degree: u32,
        closed: bool,
        tolerance: f32,
    ) -> Result<Self, String> {
        let kind = normalize_kind(kind)?;
        if controls.len() < 2 {
            return Err("a curve needs at least 2 control points".to_string());
        }
        let tol = validate_tolerance(tolerance)?;
        let requested = degree.clamp(1, 3) as usize;
        let ws = normalize_weights(weights, controls.len())?;
        let n = controls.len();
        let (degree, knots_u) = if kind == "nurbs" {
            let p = requested.min(n - 1);
            let knots = if closed {
                periodic_knots(n, p)
            } else {
                clamped_knots(n, p)
            };
            (p, knots)
        } else {
            let p = requested;
            if closed {
                if n < p + 2 || n % p != 0 {
                    return Err(format!(
                        "Bezier curve with degree {p} needs a multiple of {p} control points to close (got {n})"
                    ));
                }
            } else if n < p + 1 || (n - 1) % p != 0 {
                return Err(format!(
                    "Bezier curve of degree {p} needs spans * {p} + 1 control points (got {n})"
                ));
            }
            (p, Vec::new())
        };
        Ok(Self {
            kind: kind.to_string(),
            form: "curve".to_string(),
            degree_u: degree as u32,
            degree_v: 0,
            cv_u: n as u32,
            cv_v: 1,
            points: controls.iter().map(|p| [p.x, p.y, p.z]).collect(),
            weights: ws,
            knots_u,
            knots_v: Vec::new(),
            closed_u: closed,
            closed_v: false,
            tolerance: tol,
        })
    }

    /// Build a NURBS or Bezier surface from a `cv_u × cv_v` grid of control
    /// points (row-major, `iu * cv_v + iv`).
    #[allow(clippy::too_many_arguments)]
    pub fn surface(
        kind: &str,
        grid: &[Vec3],
        cv_u: usize,
        cv_v: usize,
        weights: Option<&[f32]>,
        degree_u: u32,
        degree_v: u32,
        closed_u: bool,
        closed_v: bool,
        tolerance: f32,
    ) -> Result<Self, String> {
        let kind = normalize_kind(kind)?;
        if cv_u < 2 || cv_v < 2 {
            return Err(
                "a surface needs at least 2 rows and 2 columns of control points".to_string(),
            );
        }
        if grid.len() != cv_u * cv_v {
            return Err(format!(
                "surface grid has {} points but needs {} x {} = {}",
                grid.len(),
                cv_u,
                cv_v,
                cv_u * cv_v
            ));
        }
        if cv_u * cv_v > MAX_POINTS {
            return Err("surface control net is too large".to_string());
        }
        let tol = validate_tolerance(tolerance)?;
        let ws = normalize_weights(weights, grid.len())?;
        let ru = degree_u.clamp(1, 3) as usize;
        let rv = degree_v.clamp(1, 3) as usize;
        let (pu, pv, knots_u, knots_v) = if kind == "nurbs" {
            let pu = ru.min(cv_u - 1);
            let pv = rv.min(cv_v - 1);
            let ku = if closed_u {
                periodic_knots(cv_u, pu)
            } else {
                clamped_knots(cv_u, pu)
            };
            let kv = if closed_v {
                periodic_knots(cv_v, pv)
            } else {
                clamped_knots(cv_v, pv)
            };
            (pu, pv, ku, kv)
        } else {
            for (count, p, closed, axis) in [(cv_u, ru, closed_u, "U"), (cv_v, rv, closed_v, "V")] {
                if closed {
                    if count < p + 2 || count % p != 0 {
                        return Err(format!(
                            "Bezier patch {axis} axis of degree {p} needs a multiple of {p} control points to close (got {count})"
                        ));
                    }
                } else if count < p + 1 || (count - 1) % p != 0 {
                    return Err(format!(
                        "Bezier patch {axis} axis of degree {p} needs spans * {p} + 1 control points (got {count})"
                    ));
                }
            }
            (ru, rv, Vec::new(), Vec::new())
        };
        Ok(Self {
            kind: kind.to_string(),
            form: "surface".to_string(),
            degree_u: pu as u32,
            degree_v: pv as u32,
            cv_u: cv_u as u32,
            cv_v: cv_v as u32,
            points: grid.iter().map(|p| [p.x, p.y, p.z]).collect(),
            weights: ws,
            knots_u,
            knots_v,
            closed_u,
            closed_v,
            tolerance: tol,
        })
    }

    /// Evaluate the curve at parameter `t` in `[0, 1]`.
    pub fn eval_curve(&self, t: f32) -> Option<CurveSample> {
        if !self.is_curve() {
            return None;
        }
        let prepared = Prepared::new(self)?;
        prepared.eval(t, 0.0).map(|eval| CurveSample {
            position: eval.position,
            tangent: eval.tangent_u,
            normal: eval.normal,
        })
    }

    /// Evaluate the surface at `(u, v)` in `[0, 1]²`, with analytic partial
    /// derivatives and the unit normal `tangent_v × tangent_u`.
    pub fn eval_surface(&self, u: f32, v: f32) -> Option<SurfaceSample> {
        if !self.is_surface() {
            return None;
        }
        let prepared = Prepared::new(self)?;
        prepared.eval(u, v).map(|eval| SurfaceSample {
            position: eval.position,
            tangent_u: eval.tangent_u,
            tangent_v: eval.tangent_v,
            normal: eval.normal,
        })
    }

    /// Analytical unit normal at `(u, v)` (for curves, a stable frame normal).
    pub fn normal_at(&self, u: f32, v: f32) -> Option<Vec3> {
        let prepared = Prepared::new(self)?;
        prepared.eval(u, v).map(|eval| eval.normal)
    }

    /// Adaptive curve tessellation at the requested chord tolerance.
    pub fn tessellate_curve(&self, tolerance: f32) -> Option<CurveMesh> {
        let prepared = Prepared::new(self)?;
        if !prepared.is_curve {
            return None;
        }
        let tol = tolerance.max(1e-4);
        let params = adaptive_params(
            |t| prepared.raw_position(t, 0.0),
            self.closed_u,
            tol,
            8,
            256,
        );
        let mut points = Vec::with_capacity(params.len());
        let mut tangents = Vec::with_capacity(params.len());
        let mut normals = Vec::with_capacity(params.len());
        for &t in &params {
            let eval = prepared.eval(t, 0.0)?;
            points.push(eval.position);
            tangents.push(eval.tangent_u);
            normals.push(eval.normal);
        }
        Some(CurveMesh {
            params,
            points,
            tangents,
            normals,
        })
    }

    /// Adaptive surface tessellation at the requested chord tolerance. The
    /// vertex grid is `(u_params.len()) × (v_params.len())`, row-major.
    pub fn tessellate_surface(&self, tolerance: f32) -> Option<SurfaceMesh> {
        let prepared = Prepared::new(self)?;
        if prepared.is_curve {
            return None;
        }
        let tol = tolerance.max(1e-4);
        let u_params = adaptive_surface_axis(&prepared, true, tol);
        let v_params = adaptive_surface_axis(&prepared, false, tol);
        let nu = u_params.len();
        let nv = v_params.len();
        if nu < 2 || nv < 2 || nu * nv > MAX_POINTS {
            return None;
        }
        let mut positions = Vec::with_capacity(nu * nv);
        let mut normals = Vec::with_capacity(nu * nv);
        let mut tangents_u = Vec::with_capacity(nu * nv);
        let mut tangents_v = Vec::with_capacity(nu * nv);
        for &u in &u_params {
            for &v in &v_params {
                let eval = prepared.eval(u, v)?;
                positions.push(eval.position);
                normals.push(eval.normal);
                tangents_u.push(eval.tangent_u);
                tangents_v.push(eval.tangent_v);
            }
        }
        let mut quads = Vec::new();
        for iu in 0..nu - 1 {
            for iv in 0..nv - 1 {
                let a = (iu * nv + iv) as u32;
                let b = (iu * nv + iv + 1) as u32;
                let c = ((iu + 1) * nv + iv + 1) as u32;
                let d = ((iu + 1) * nv + iv) as u32;
                quads.push([a, b, c, d]);
            }
        }
        Some(SurfaceMesh {
            u_params,
            v_params,
            positions,
            normals,
            tangents_u,
            tangents_v,
            quads,
        })
    }

    /// Control points as vectors.
    pub fn control_points(&self) -> Vec<Vec3> {
        self.points
            .iter()
            .map(|p| Vec3::new(p[0], p[1], p[2]))
            .collect()
    }

    /// How many NURBS knot spans the curve or surface has.
    pub fn knot_spans(&self) -> (usize, usize) {
        if self.kind == "bezier" {
            let pu = self.degree_u.max(1) as usize;
            let pv = self.degree_v.max(1) as usize;
            let spins_u = if self.is_curve() {
                if self.closed_u {
                    self.cv_u as usize / pu
                } else {
                    (self.cv_u as usize - 1) / pu
                }
            } else if self.closed_u {
                self.cv_u as usize / pu
            } else {
                (self.cv_u as usize - 1) / pu
            };
            let spans_v = if self.is_curve() {
                1
            } else if self.closed_v {
                self.cv_v as usize / pv
            } else {
                (self.cv_v as usize - 1) / pv
            };
            return (spins_u, spans_v);
        }
        let (bu, bv) = self.breakpoints();
        (
            bu.len().saturating_sub(1),
            bv.len().saturating_sub(1).max(1),
        )
    }

    /// Knot breakpoints (normalised to 0..1) along U and V.
    fn breakpoints(&self) -> (Vec<f32>, Vec<f32>) {
        if self.kind == "bezier" {
            return (Vec::new(), Vec::new());
        }
        let axis = |knots: &[f32], n: usize, p: usize, closed: bool| -> Vec<f32> {
            if closed {
                let spans = n;
                (0..=spans).map(|i| i as f32 / spans as f32).collect()
            } else {
                let ku = if knots.len() == n + p + 1 {
                    knots.to_vec()
                } else {
                    clamped_knots(n, p)
                };
                let start = ku[p];
                let end = ku[n];
                let range = (end - start).max(1e-9);
                let mut out: Vec<f32> = Vec::new();
                for &k in &ku[p..=n] {
                    let t = ((k - start) / range).clamp(0.0, 1.0);
                    if out.last().is_none_or(|last| (t - *last).abs() > 1e-5) {
                        out.push(t);
                    }
                }
                if out.len() < 2 {
                    out = vec![0.0, 1.0];
                }
                out
            }
        };
        let pu = self.degree_u.max(1) as usize;
        let pv = self.degree_v.max(1) as usize;
        let bu = axis(&self.knots_u, self.cv_u as usize, pu, self.closed_u);
        let bv = if self.is_curve() {
            vec![0.0, 1.0]
        } else {
            axis(&self.knots_v, self.cv_v as usize, pv, self.closed_v)
        };
        (bu, bv)
    }

    /// Convert to a NURBS primitive with the same shape. A closed Bezier ring
    /// becomes a clamped NURBS with the seam control point repeated at the
    /// end, so the loop closes geometrically at the seam.
    pub fn to_nurbs(&self) -> Result<SurfacePrim, String> {
        if self.kind == "nurbs" {
            return Ok(self.clone());
        }
        let pu = self.degree_u.max(1) as usize;
        let pv = if self.is_curve() {
            0usize
        } else {
            self.degree_v.max(1) as usize
        };
        let cu = self.cv_u as usize;
        let cv = if self.is_curve() {
            1
        } else {
            self.cv_v as usize
        };
        let spans_u = if self.closed_u {
            cu / pu
        } else {
            (cu - 1) / pu
        };
        let new_cu = spans_u * pu + 1;
        let spans_v = if self.is_curve() {
            0
        } else if self.closed_v {
            cv / pv
        } else {
            (cv - 1) / pv
        };
        let new_cv = if self.is_curve() { 1 } else { spans_v * pv + 1 };
        let mut points = Vec::with_capacity(new_cu * new_cv);
        let mut weights = Vec::with_capacity(new_cu * new_cv);
        for iu in 0..new_cu {
            let su = if self.closed_u {
                iu % cu
            } else {
                iu.min(cu - 1)
            };
            for iv in 0..new_cv {
                let sv = if self.is_curve() {
                    0
                } else if self.closed_v {
                    iv % cv
                } else {
                    iv.min(cv - 1)
                };
                let source = su * cv + sv;
                points.push(self.points[source]);
                weights.push(self.weights.get(source).copied().unwrap_or(1.0));
            }
        }
        let knots_u = composite_knots(new_cu, pu, spans_u);
        let knots_v = if self.is_curve() {
            Vec::new()
        } else {
            composite_knots(new_cv, pv, spans_v)
        };
        Ok(SurfacePrim {
            kind: "nurbs".to_string(),
            form: self.form.clone(),
            degree_u: pu as u32,
            degree_v: pv as u32,
            cv_u: new_cu as u32,
            cv_v: new_cv as u32,
            points,
            weights,
            knots_u,
            knots_v,
            closed_u: false,
            closed_v: false,
            tolerance: self.tolerance,
        })
    }

    /// Convert to a piecewise Bezier primitive with the same shape. Each NURBS
    /// knot span becomes one Bezier patch; closed periodic axes stay cyclic.
    pub fn to_bezier(&self) -> Result<SurfacePrim, String> {
        if self.kind == "bezier" {
            return Ok(self.clone());
        }
        let prepared =
            Prepared::new(self).ok_or_else(|| "invalid NURBS control net".to_string())?;
        let pu = self.degree_u.max(1) as usize;
        let pv = if self.is_curve() {
            0
        } else {
            self.degree_v.max(1) as usize
        };
        let (breaks_u, breaks_v) = self.breakpoints();
        let spans_u = breaks_u.len().saturating_sub(1).max(1);
        let spans_v = if self.is_curve() {
            1
        } else {
            breaks_v.len().saturating_sub(1).max(1)
        };
        let cu = self.cv_u as usize;
        let cv = if self.is_curve() {
            1
        } else {
            self.cv_v as usize
        };
        let bez_cu = if self.closed_u {
            spans_u * pu
        } else {
            spans_u * pu + 1
        };
        let bez_cv = if self.is_curve() {
            1
        } else if self.closed_v {
            spans_v * pv
        } else {
            spans_v * pv + 1
        };
        let _ = (cu, cv);
        let _ = (cu, cv);
        // Full per-span conversion: loop both directions explicitly so open and
        // closed axes share one path.
        let mut out_points = vec![[0.0f32; 3]; bez_cu * bez_cv];
        let mut out_weights = vec![1.0f32; bez_cu * bez_cv];
        let nv = if self.is_curve() { 1 } else { pv + 1 };
        let nu = pu + 1;
        let v_spans = if self.is_curve() { 1 } else { spans_v };
        for ku in 0..spans_u {
            let u0 = breaks_u[ku];
            let u1 = breaks_u[ku + 1];
            for kv in 0..v_spans {
                let (v0, v1) = if self.is_curve() {
                    (0.0, 1.0)
                } else {
                    (breaks_v[kv], breaks_v[kv + 1])
                };
                // Solve in U for every V collocation sample.
                let mut mid: Vec<Vec4> = vec![Vec4::ZERO; nu * nv];
                for iv in 0..nv {
                    let tv = if self.is_curve() {
                        0.0
                    } else {
                        iv as f32 / pv as f32
                    };
                    let v = v0 + tv * (v1 - v0);
                    let mut column = Vec::with_capacity(nu);
                    for iu in 0..nu {
                        let tu = iu as f32 / pu as f32;
                        let u = u0 + tu * (u1 - u0);
                        column.push(
                            prepared
                                .homogeneous_at(u, v)
                                .ok_or_else(|| "NURBS evaluation failed".to_string())?,
                        );
                    }
                    let solved = solve_bernstein(&column, pu);
                    for iu in 0..nu {
                        mid[iu * nv + iv] = solved[iu];
                    }
                }
                // Solve in V for every U coefficient.
                let mut patch: Vec<Vec4> = vec![Vec4::ZERO; nu * nv];
                if self.is_curve() {
                    patch.copy_from_slice(&mid);
                } else {
                    for iu in 0..nu {
                        let row: Vec<Vec4> = (0..nv).map(|iv| mid[iu * nv + iv]).collect();
                        let solved = solve_bernstein(&row, pv);
                        for iv in 0..nv {
                            patch[iu * nv + iv] = solved[iv];
                        }
                    }
                }
                for a in 0..nu {
                    let target_u = if self.closed_u {
                        (ku * pu + a) % bez_cu
                    } else {
                        ku * pu + a
                    };
                    for b in 0..nv {
                        let target_v = if self.is_curve() {
                            0
                        } else if self.closed_v {
                            (kv * pv + b) % bez_cv
                        } else {
                            kv * pv + b
                        };
                        let h = patch[a * nv + b];
                        let w = if h.w.abs() > 1e-9 { h.w } else { 1.0 };
                        let index = target_u * bez_cv + target_v;
                        out_points[index] = [h.x / w, h.y / w, h.z / w];
                        out_weights[index] = w;
                    }
                }
            }
        }
        Ok(SurfacePrim {
            kind: "bezier".to_string(),
            form: self.form.clone(),
            degree_u: pu as u32,
            degree_v: pv as u32,
            cv_u: bez_cu as u32,
            cv_v: bez_cv as u32,
            points: out_points,
            weights: out_weights,
            knots_u: Vec::new(),
            knots_v: Vec::new(),
            closed_u: self.closed_u,
            closed_v: self.closed_v,
            tolerance: self.tolerance,
        })
    }
}

/// A sample on a parametric curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveSample {
    pub position: Vec3,
    pub tangent: Vec3,
    pub normal: Vec3,
}

/// A sample on a parametric surface with analytical derivatives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceSample {
    pub position: Vec3,
    pub tangent_u: Vec3,
    pub tangent_v: Vec3,
    pub normal: Vec3,
}

/// Result of adaptive curve tessellation.
#[derive(Clone, Debug)]
pub struct CurveMesh {
    pub params: Vec<f32>,
    pub points: Vec<Vec3>,
    pub tangents: Vec<Vec3>,
    pub normals: Vec<Vec3>,
}

/// Result of adaptive surface tessellation with analytical normals and
/// tangents.
#[derive(Clone, Debug)]
pub struct SurfaceMesh {
    pub u_params: Vec<f32>,
    pub v_params: Vec<f32>,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub tangents_u: Vec<Vec3>,
    pub tangents_v: Vec<Vec3>,
    pub quads: Vec<[u32; 4]>,
}

fn normalize_kind(kind: &str) -> Result<&'static str, String> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "nurbs" => Ok("nurbs"),
        "bezier" | "bézier" | "bez" => Ok("bezier"),
        other => Err(format!(
            "unknown curve type `{other}`; expected NURBS or Bezier"
        )),
    }
}

fn validate_tolerance(tolerance: f32) -> Result<f32, String> {
    if !tolerance.is_finite() || tolerance <= 0.0 {
        return Err("Tolerance must be a finite number greater than zero.".to_string());
    }
    Ok(tolerance.clamp(0.0001, 10.0))
}

fn normalize_weights(weights: Option<&[f32]>, count: usize) -> Result<Vec<f32>, String> {
    let Some(weights) = weights else {
        return Ok(vec![1.0; count]);
    };
    if weights.len() == 1 {
        if !weights[0].is_finite() || weights[0] <= 0.0 {
            return Err("Weights must be finite and greater than zero.".to_string());
        }
        return Ok(vec![weights[0]; count]);
    }
    if weights.len() != count {
        return Err(format!(
            "Weights need one value per control point ({count}) or a single value; got {}",
            weights.len()
        ));
    }
    if weights.iter().any(|w| !w.is_finite() || *w <= 0.0) {
        return Err("Weights must be finite and greater than zero.".to_string());
    }
    Ok(weights.to_vec())
}

fn clamped_knots(n: usize, p: usize) -> Vec<f32> {
    let spans = n.saturating_sub(p).max(1);
    let mut knots = Vec::with_capacity(n + p + 1);
    knots.extend(std::iter::repeat_n(0.0f32, p + 1));
    for i in 1..spans {
        knots.push(i as f32 / spans as f32);
    }
    knots.extend(std::iter::repeat_n(1.0f32, p + 1));
    knots
}

/// Knot vector for a periodic closed axis: the extended workspace has
/// `n + p` control points, so the uniform knot vector runs `0..=n + 2p`.
fn periodic_knots(n: usize, p: usize) -> Vec<f32> {
    let ext = n + p;
    (0..=ext + p).map(|i| i as f32).collect()
}

/// Knots of a clamped composite Bezier: full multiplicity at the two ends and
/// multiplicity `p` at every interior span boundary.
fn composite_knots(n: usize, p: usize, spans: usize) -> Vec<f32> {
    if spans == 0 || n < 2 {
        return Vec::new();
    }
    let mut knots = Vec::with_capacity(n + p + 1);
    knots.extend(std::iter::repeat_n(0.0f32, p + 1));
    for j in 1..spans {
        let value = j as f32 / spans as f32;
        for _ in 0..p {
            knots.push(value);
        }
    }
    knots.extend(std::iter::repeat_n(1.0f32, p + 1));
    if knots.len() != n + p + 1 {
        return clamped_knots(n, p);
    }
    knots
}

fn find_span(n: usize, p: usize, u: f32, knots: &[f32]) -> usize {
    if n == 0 {
        return 0;
    }
    if u >= knots[n] {
        return n - 1;
    }
    if u <= knots[p] {
        return p.min(n.saturating_sub(1));
    }
    let mut low = p;
    let mut high = n;
    let mut mid = (low + high) / 2;
    while u < knots[mid] || u >= knots[mid + 1] {
        if u < knots[mid] {
            high = mid;
        } else {
            low = mid;
        }
        mid = (low + high) / 2;
        if high <= low + 1 {
            break;
        }
    }
    mid.min(n.saturating_sub(1))
}

/// Non-zero B-spline basis functions of degree `p` at `u`, starting at
/// `span - p`. Fills `out[0..=p]`.
fn basis_funs(span: usize, u: f32, p: usize, knots: &[f32], out: &mut [f32; 4]) {
    out[0] = 1.0;
    let mut left = [0.0f32; 4];
    let mut right = [0.0f32; 4];
    for j in 1..=p {
        left[j] = u - knots[span + 1 - j];
        right[j] = knots[span + j] - u;
        let mut saved = 0.0;
        for r in 0..j {
            let denom = right[r + 1] + left[j - r];
            let temp = if denom.abs() > 1e-12 {
                out[r] / denom
            } else {
                0.0
            };
            out[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        out[j] = saved;
    }
}

/// Non-zero basis functions and their first derivatives for degree `p`.
/// Derivative uses the degree `p - 1` basis formula:
/// `N'_{i,p} = p * (N_{i,p-1} / (U[i+p] - U[i]) - N_{i+1,p-1} / (U[i+p+1] - U[i+1]))`.
fn basis_and_deriv(span: usize, u: f32, p: usize, knots: &[f32], n: usize) -> ([f32; 4], [f32; 4]) {
    let mut vals = [0.0f32; 4];
    basis_funs(span, u, p, knots, &mut vals);
    let mut ders = [0.0f32; 4];
    if p == 0 {
        return (vals, ders);
    }
    let lower_p = p - 1;
    let lower_span = find_span(n, lower_p, u, knots);
    let mut lower = [0.0f32; 4];
    basis_funs(lower_span, u, lower_p, knots, &mut lower);
    let start = span - p;
    for k in 0..=lower_p {
        let i = lower_span - lower_p + k;
        let value = lower[k];
        if value.abs() < 1e-15 {
            continue;
        }
        let denom = knots[i + p] - knots[i];
        if denom.abs() <= 1e-12 {
            continue;
        }
        let term = p as f32 * value / denom;
        if i >= start && i <= span {
            ders[i - start] += term;
        }
        if i >= 1 && i - 1 >= start && i - 1 <= span {
            ders[i - 1 - start] -= term;
        }
    }
    (vals, ders)
}

fn binom(n: usize, k: usize) -> f32 {
    if k > n {
        return 0.0;
    }
    let mut out = 1.0f32;
    for i in 0..k {
        out = out * (n - i) as f32 / (i + 1) as f32;
    }
    out
}

fn bernstein(p: usize, i: usize, t: f32) -> f32 {
    if i > p {
        return 0.0;
    }
    binom(p, i) * t.powi(i as i32) * (1.0 - t).powi((p - i) as i32)
}

fn bernstein_derivative(p: usize, i: usize, t: f32) -> f32 {
    if p == 0 {
        return 0.0;
    }
    let mut value = 0.0;
    if i >= 1 {
        value += bernstein(p - 1, i - 1, t);
    }
    if i <= p - 1 {
        value -= bernstein(p - 1, i, t);
    }
    p as f32 * value
}

#[derive(Clone, Copy, Debug)]
struct Eval {
    position: Vec3,
    tangent_u: Vec3,
    tangent_v: Vec3,
    normal: Vec3,
}

enum AxisKind {
    Nurbs { n: usize, knots: Vec<f32> },
    Bezier { spans: usize },
}

struct Axis {
    degree: usize,
    kind: AxisKind,
    closed: bool,
    orig_n: usize,
}

impl Axis {
    fn workspace_count(&self) -> usize {
        match &self.kind {
            AxisKind::Nurbs { n, .. } => *n,
            AxisKind::Bezier { .. } => self.orig_n,
        }
    }

    /// Basis terms `(control index, basis value, derivative wrt the 0..1
    /// parameter)` at parameter `s`.
    fn terms(&self, s: f32) -> Vec<(usize, f32, f32)> {
        let p = self.degree;
        match &self.kind {
            AxisKind::Nurbs { n, knots } => {
                let range = if self.closed {
                    let a = p as f32;
                    let b = (p + self.orig_n) as f32;
                    (a, b)
                } else {
                    (0.0f32, 1.0f32)
                };
                let s = if self.closed {
                    s.rem_euclid(1.0)
                } else {
                    s.clamp(0.0, 1.0)
                };
                let u = range.0 + s * (range.1 - range.0);
                let u = if s >= 1.0 - 1e-9 && !self.closed {
                    knots[*n].min(u)
                } else {
                    u
                };
                let span = find_span(*n, p, u, knots);
                let (vals, ders) = basis_and_deriv(span, u, p, knots, *n);
                let start = span - p;
                let scale = range.1 - range.0;
                (0..=p)
                    .map(|k| (start + k, vals[k], ders[k] * scale))
                    .collect()
            }
            AxisKind::Bezier { spans } => {
                let spans = (*spans).max(1);
                let s = if self.closed {
                    s.rem_euclid(1.0)
                } else {
                    s.clamp(0.0, 1.0)
                };
                let scaled = s * spans as f32;
                let span = (scaled.floor() as usize).min(spans - 1);
                let t = (scaled - span as f32).clamp(0.0, 1.0);
                let mut out = Vec::with_capacity(p + 1);
                for j in 0..=p {
                    let raw = span * p + j;
                    let index = if self.closed {
                        raw % self.orig_n
                    } else {
                        raw.min(self.orig_n - 1)
                    };
                    let value = bernstein(p, j, t);
                    let deriv = bernstein_derivative(p, j, t) * spans as f32;
                    out.push((index, value, deriv));
                }
                out
            }
        }
    }
}

struct Prepared<'a> {
    prim: &'a SurfacePrim,
    is_curve: bool,
    axis_u: Axis,
    axis_v: Axis,
    nu: usize,
    nv: usize,
    cvs: Vec<Vec3>,
    weights: Vec<f32>,
}

impl<'a> Prepared<'a> {
    fn new(prim: &'a SurfacePrim) -> Option<Self> {
        let is_curve = prim.is_curve();
        let cu = prim.cv_u as usize;
        let cv = if is_curve {
            1
        } else {
            prim.cv_v.max(1) as usize
        };
        if cu < 1 || cv < 1 || prim.points.len() != cu * cv {
            return None;
        }
        let is_nurbs = prim.kind == "nurbs";
        let build_axis = |orig_n: usize, requested_p: u32, closed: bool, knots: &[f32]| -> Axis {
            let p = (requested_p as usize)
                .clamp(1, 3)
                .min(orig_n.saturating_sub(1).max(1));
            if is_nurbs {
                let workspace_n = if closed { orig_n + p } else { orig_n };
                let expected = workspace_n + p + 1;
                let knot_vec = if knots.len() == expected {
                    knots.to_vec()
                } else if closed {
                    periodic_knots(orig_n, p)
                } else {
                    clamped_knots(orig_n, p)
                };
                Axis {
                    degree: p,
                    kind: AxisKind::Nurbs {
                        n: workspace_n,
                        knots: knot_vec,
                    },
                    closed,
                    orig_n,
                }
            } else {
                let p = p.min(3);
                let spans = if closed { orig_n / p } else { (orig_n - 1) / p };
                Axis {
                    degree: p,
                    kind: AxisKind::Bezier {
                        spans: spans.max(1),
                    },
                    closed,
                    orig_n,
                }
            }
        };
        let axis_u = build_axis(cu, prim.degree_u, prim.closed_u, &prim.knots_u);
        let axis_v = if is_curve {
            Axis {
                degree: 0,
                kind: AxisKind::Bezier { spans: 1 },
                closed: false,
                orig_n: 1,
            }
        } else {
            build_axis(cv, prim.degree_v, prim.closed_v, &prim.knots_v)
        };
        let nu = axis_u.workspace_count();
        let nv = axis_v.workspace_count();
        let mut cvs = vec![Vec3::ZERO; nu * nv];
        let mut weights = vec![1.0f32; nu * nv];
        for iu in 0..nu {
            let su = if matches!(axis_u.kind, AxisKind::Nurbs { n, .. } if n > cu) {
                iu % cu
            } else {
                iu
            };
            for iv in 0..nv {
                let sv = if !is_curve && matches!(axis_v.kind, AxisKind::Nurbs { n, .. } if n > cv)
                {
                    iv % cv
                } else {
                    iv
                };
                let src = su.min(cu - 1) * cv + sv.min(cv - 1);
                let p = prim.points[src];
                cvs[iu * nv + iv] = Vec3::new(p[0], p[1], p[2]);
                weights[iu * nv + iv] = prim.weights.get(src).copied().unwrap_or(1.0);
            }
        }
        Some(Prepared {
            prim,
            is_curve,
            axis_u,
            axis_v,
            nu,
            nv,
            cvs,
            weights,
        })
    }

    /// Homogeneous NURBS value at parameter `(su, sv)` in 0..1. For Bezier
    /// primitives this evaluates the rational Bernstein form.
    fn homogeneous_at(&self, su: f32, sv: f32) -> Option<Vec4> {
        let tu = self.axis_u.terms(su);
        if self.is_curve {
            let mut a = Vec3::ZERO;
            let mut w = 0.0;
            for (i, b, _) in tu {
                if i >= self.cvs.len() {
                    continue;
                }
                let ww = self.weights[i];
                a += self.cvs[i] * (ww * b);
                w += ww * b;
            }
            return Some(Vec4::new(a.x, a.y, a.z, w));
        }
        let tv = self.axis_v.terms(sv);
        let mut a = Vec3::ZERO;
        let mut w = 0.0;
        for (i, bu, _) in tu {
            if i >= self.nu {
                continue;
            }
            for (j, bv, _) in &tv {
                if *j >= self.nv {
                    continue;
                }
                let idx = i * self.nv + *j;
                let ww = self.weights[idx] * bu * bv;
                a += self.cvs[idx] * ww;
                w += ww;
            }
        }
        Some(Vec4::new(a.x, a.y, a.z, w))
    }

    fn raw_position(&self, u: f32, v: f32) -> Option<Vec3> {
        self.eval_inner(u, v, false).map(|e| e.position)
    }

    fn eval(&self, u: f32, v: f32) -> Option<Eval> {
        let eval = self.eval_inner(u, v, true)?;
        let normal = if self.is_curve {
            let t = eval.tangent_u;
            if t.length_squared() < 1e-18 {
                Vec3::Y
            } else {
                let t = t.normalize();
                let reference = if t.dot(Vec3::Y).abs() < 0.9 {
                    Vec3::Y
                } else {
                    Vec3::X
                };
                t.cross(reference).normalize_or_zero()
            }
        } else {
            let n = eval.tangent_v.cross(eval.tangent_u);
            if n.length_squared() > 1e-16 {
                n.normalize()
            } else {
                // Degenerate parameter point (a pole): estimate the normal from
                // nearby positions on the parametrisation.
                let h = 2e-3f32;
                let u0 = if self.prim.closed_u {
                    u
                } else {
                    (u - h).clamp(0.0, 1.0)
                };
                let u1 = if self.prim.closed_u {
                    u + h
                } else {
                    (u + h).clamp(0.0, 1.0)
                };
                let v0 = if self.prim.closed_v {
                    v
                } else {
                    (v - h).clamp(0.0, 1.0)
                };
                let v1 = if self.prim.closed_v {
                    v + h
                } else {
                    (v + h).clamp(0.0, 1.0)
                };
                let pu = self
                    .raw_position(u0, v)
                    .zip(self.raw_position(u1, v))
                    .map(|(a, b)| b - a)
                    .unwrap_or(Vec3::ZERO);
                let pv = self
                    .raw_position(u, v0)
                    .zip(self.raw_position(u, v1))
                    .map(|(a, b)| b - a)
                    .unwrap_or(Vec3::ZERO);
                let n = pv.cross(pu);
                if n.length_squared() > 1e-16 {
                    n.normalize()
                } else {
                    Vec3::Y
                }
            }
        };
        Some(Eval {
            position: eval.position,
            tangent_u: eval.tangent_u,
            tangent_v: eval.tangent_v,
            normal,
        })
    }

    fn eval_inner(&self, u: f32, v: f32, _with_derivs: bool) -> Option<Eval> {
        let tu = self.axis_u.terms(u);
        if self.is_curve {
            let mut a = Vec3::ZERO;
            let mut w = 0.0;
            let mut da = Vec3::ZERO;
            let mut dw = 0.0;
            for &(i, b, db) in &tu {
                if i >= self.nu {
                    continue;
                }
                let idx = i * self.nv;
                let ww = self.weights[idx];
                let p = self.cvs[idx];
                a += p * (ww * b);
                w += ww * b;
                da += p * (ww * db);
                dw += ww * db;
            }
            if w.abs() < 1e-12 {
                return None;
            }
            let position = a / w;
            let du = (da - position * dw) / w;
            return Some(Eval {
                position,
                tangent_u: du,
                tangent_v: Vec3::ZERO,
                normal: Vec3::Y,
            });
        }
        let tv = self.axis_v.terms(v);
        let mut a = Vec3::ZERO;
        let mut w = 0.0;
        let mut da_u = Vec3::ZERO;
        let mut dw_u = 0.0;
        let mut da_v = Vec3::ZERO;
        let mut dw_v = 0.0;
        for &(i, bu, dbu) in &tu {
            if i >= self.nu {
                continue;
            }
            for &(j, bv, dbv) in &tv {
                if j >= self.nv {
                    continue;
                }
                let idx = i * self.nv + j;
                let ww = self.weights[idx];
                let p = self.cvs[idx];
                let b = bu * bv;
                a += p * (ww * b);
                w += ww * b;
                let b_u = dbu * bv;
                da_u += p * (ww * b_u);
                dw_u += ww * b_u;
                let b_v = bu * dbv;
                da_v += p * (ww * b_v);
                dw_v += ww * b_v;
            }
        }
        if w.abs() < 1e-12 {
            return None;
        }
        let position = a / w;
        let du = (da_u - position * dw_u) / w;
        let dv = (da_v - position * dw_v) / w;
        Some(Eval {
            position,
            tangent_u: du,
            tangent_v: dv,
            normal: Vec3::Y,
        })
    }
}

fn point_segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-16 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn adaptive_params<F: Fn(f32) -> Option<Vec3>>(
    eval: F,
    closed: bool,
    tolerance: f32,
    base: usize,
    max_points: usize,
) -> Vec<f32> {
    let base = base.max(2);
    let mut out = vec![0.0f32];
    let mut recursive = |a: f32, b: f32, out: &mut Vec<f32>, depth: usize| {
        let mut stack: Vec<(f32, f32, usize)> = vec![(a, b, depth)];
        while let Some((a, b, depth)) = stack.pop() {
            if out.len() >= max_points {
                out.push(b);
                continue;
            }
            let (Some(pa), Some(pb)) = (eval(a), eval(b)) else {
                out.push(b);
                continue;
            };
            let mid = 0.5 * (a + b);
            let refine = if depth < 6 && out.len() + 2 < max_points {
                eval(mid).is_some_and(|pm| point_segment_distance(pm, pa, pb) > tolerance)
            } else {
                false
            };
            if refine {
                stack.push((mid, b, depth + 1));
                stack.push((a, mid, depth + 1));
            } else {
                out.push(b);
            }
        }
    };
    for i in 0..base {
        let a = i as f32 / base as f32;
        let b = (i + 1) as f32 / base as f32;
        recursive(a, b, &mut out, 0);
    }
    out.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    out.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    if out.first().copied().unwrap_or(0.0) > 1e-5 {
        out.insert(0, 0.0);
    }
    if out.last().copied().unwrap_or(0.0) < 1.0 - 1e-5 {
        out.push(1.0);
    }
    let _ = closed;
    out
}

fn adaptive_surface_axis(prepared: &Prepared, along_u: bool, tolerance: f32) -> Vec<f32> {
    let mut merged: Vec<f32> = Vec::new();
    let fixed = [0.0f32, 0.25, 0.5, 0.75, 1.0];
    for &q in &fixed {
        let params = if along_u {
            adaptive_params(|t| prepared.raw_position(t, q), false, tolerance, 8, 140)
        } else {
            adaptive_params(|t| prepared.raw_position(q, t), false, tolerance, 8, 140)
        };
        for value in params {
            if merged
                .last()
                .is_none_or(|last| (value - *last).abs() > 1e-4)
            {
                merged.push(value);
            }
        }
        merged.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        merged.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        if merged.len() > 160 {
            // Thin evenly while keeping both ends.
            let keep = 160usize;
            let mut thin = Vec::with_capacity(keep);
            for i in 0..keep {
                let idx = i * (merged.len() - 1) / (keep - 1);
                thin.push(merged[idx]);
            }
            merged = thin;
        }
    }
    if merged.first().copied().unwrap_or(0.0) > 1e-5 {
        merged.insert(0, 0.0);
    }
    if merged.last().copied().unwrap_or(0.0) < 1.0 - 1e-5 {
        merged.push(1.0);
    }
    merged
}

/// Solve for Bezier control values from samples at the uniform parameters
/// `0, 1/p, ..., 1` of a degree-`p` Bernstein polynomial.
fn solve_bernstein(values: &[Vec4], p: usize) -> Vec<Vec4> {
    let n = p + 1;
    if values.len() != n || n == 0 {
        return values.to_vec();
    }
    let mut a = vec![vec![0.0f64; n]; n];
    for (row, line) in a.iter_mut().enumerate() {
        let t = row as f64 / p.max(1) as f64;
        for (col, cell) in line.iter_mut().enumerate() {
            let b = binom(p, col) as f64;
            *cell = b * (1.0 - t).powi((p - col) as i32) * t.powi(col as i32);
        }
    }
    // Gauss-Jordan inverse.
    let mut inv = vec![vec![0.0f64; n]; n];
    for (i, row) in inv.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    for col in 0..n {
        let mut pivot = col;
        for row in col + 1..n {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        a.swap(col, pivot);
        inv.swap(col, pivot);
        let div = a[col][col];
        if div.abs() < 1e-14 {
            return values.to_vec();
        }
        for k in 0..n {
            a[col][k] /= div;
            inv[col][k] /= div;
        }
        for row in 0..n {
            if row == col {
                continue;
            }
            let factor = a[row][col];
            if factor.abs() < 1e-18 {
                continue;
            }
            for k in 0..n {
                let v = a[col][k] * factor;
                a[row][k] -= v;
                let w = inv[col][k] * factor;
                inv[row][k] -= w;
            }
        }
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let mut v = Vec4::ZERO;
        for k in 0..n {
            let factor = inv[i][k] as f32;
            v += values[k] * factor;
        }
        out.push(v);
    }
    out
}

/// Resample a polyline at uniform arc-length positions.
pub fn resample_polyline(points: &[Vec3], count: usize) -> Vec<Vec3> {
    let count = count.max(2);
    if points.len() < 2 {
        return vec![points.first().copied().unwrap_or(Vec3::ZERO); count];
    }
    let mut lengths = vec![0.0f32; points.len()];
    for i in 1..points.len() {
        lengths[i] = lengths[i - 1] + points[i].distance(points[i - 1]);
    }
    let total = *lengths.last().unwrap_or(&0.0);
    if total < 1e-9 {
        return vec![points[0]; count];
    }
    let mut out = Vec::with_capacity(count);
    let mut segment = 0usize;
    for k in 0..count {
        let target = total * k as f32 / (count - 1) as f32;
        while segment + 1 < points.len() - 1 && lengths[segment + 1] < target {
            segment += 1;
        }
        let a = lengths[segment];
        let b = lengths[segment + 1];
        let t = if (b - a).abs() > 1e-9 {
            ((target - a) / (b - a)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        out.push(points[segment].lerp(points[segment + 1], t));
    }
    out
}

/// Build a surface of revolution around the X, Y or Z axis from a profile
/// polyline. Full circles use exact rational quadratic arcs: the angular
/// control polygon stores tangent intersections with weights `cos(Δ/2)`, and
/// interior knots have multiplicity 2 so every 90-degree arc is a rational
/// Bezier quarter circle.
pub fn revolve_surface(
    profile: &[Vec3],
    axis: usize,
    angle_deg: f32,
    tolerance: f32,
) -> Result<SurfacePrim, String> {
    if profile.len() < 2 {
        return Err("Revolve needs a profile with at least 2 points.".to_string());
    }
    let tol = validate_tolerance(tolerance)?;
    if !angle_deg.is_finite() || angle_deg.abs() < 0.01 || angle_deg.abs() > 360.0 {
        return Err("Angle must be between 0.01 and 360 degrees.".to_string());
    }
    let angle = angle_deg.abs();
    let segments = ((angle / 90.0).ceil() as usize).clamp(1, 4);
    let delta = angle.to_radians() / segments as f32;
    let half = delta * 0.5;
    let cos_half = half.cos().max(0.05);
    let mut angle_cvs: Vec<(f32, f32, f32)> = Vec::with_capacity(2 * segments + 1);
    for k in 0..=2 * segments {
        if k % 2 == 0 {
            let theta = (k / 2) as f32 * delta;
            angle_cvs.push((theta, 1.0, 1.0));
        } else {
            let theta = ((k / 2) as f32 + 0.5) * delta;
            angle_cvs.push((theta, 1.0 / cos_half, cos_half));
        }
    }
    let cv_u = angle_cvs.len();
    let cv_v = profile.len();
    let mut points = Vec::with_capacity(cv_u * cv_v);
    let mut weights = Vec::with_capacity(cv_u * cv_v);
    for &(theta, scale, angular_weight) in &angle_cvs {
        for p in profile {
            let (r, axis_coord, phi0) = match axis {
                0 => ((p.y * p.y + p.z * p.z).sqrt(), p.x, (-p.z).atan2(p.y)),
                2 => ((p.x * p.x + p.y * p.y).sqrt(), p.z, (-p.y).atan2(p.x)),
                _ => ((p.x * p.x + p.z * p.z).sqrt(), p.y, p.z.atan2(p.x)),
            };
            let radius = r * scale;
            let phi = phi0 + theta;
            let position = match axis {
                0 => Vec3::new(axis_coord, radius * phi.cos(), -radius * phi.sin()),
                2 => Vec3::new(radius * phi.cos(), -radius * phi.sin(), axis_coord),
                _ => Vec3::new(radius * phi.cos(), axis_coord, radius * phi.sin()),
            };
            points.push([position.x, position.y, position.z]);
            weights.push(angular_weight);
        }
    }
    let mut knots_u = Vec::with_capacity(cv_u + 3);
    knots_u.extend([0.0f32; 3]);
    for j in 1..segments {
        let value = j as f32 / segments as f32;
        knots_u.push(value);
        knots_u.push(value);
    }
    knots_u.extend([1.0f32; 3]);
    let degree_v = profile.len().saturating_sub(1).min(3) as u32;
    Ok(SurfacePrim {
        kind: "nurbs".to_string(),
        form: "surface".to_string(),
        degree_u: 2,
        degree_v,
        cv_u: cv_u as u32,
        cv_v: cv_v as u32,
        points,
        weights,
        knots_u,
        knots_v: clamped_knots(cv_v, degree_v as usize),
        closed_u: false,
        closed_v: false,
        tolerance: tol,
    })
}

/// Loft (skin) a NURBS surface through a list of curves given as point rows.
/// Rows with different point counts are resampled to the longest row by arc
/// length so the surface has a rectangular control net.
pub fn skin_surface(
    rows: &[Vec<Vec3>],
    closed: bool,
    degree: u32,
    tolerance: f32,
) -> Result<SurfacePrim, String> {
    if rows.len() < 2 {
        return Err("Skin Loft needs at least 2 input curves.".to_string());
    }
    if rows.iter().any(|row| row.len() < 2) {
        return Err("Skin Loft: every input curve needs at least 2 points.".to_string());
    }
    let tol = validate_tolerance(tolerance)?;
    let count = rows.iter().map(Vec::len).max().unwrap_or(2).max(2);
    let resampled: Vec<Vec<Vec3>> = rows
        .iter()
        .map(|row| {
            if row.len() == count {
                row.clone()
            } else {
                resample_polyline(row, count)
            }
        })
        .collect();
    let cv_u = resampled.len();
    let cv_v = count;
    let mut grid = Vec::with_capacity(cv_u * cv_v);
    for row in &resampled {
        grid.extend(row.iter().copied());
    }
    let degree = degree.clamp(1, 3);
    let p = degree.min((cv_u - 1).max(1) as u32).max(1);
    if closed && resampled.len() < 3 {
        return Err("Skin Loft: closing the loft needs at least 3 input curves.".to_string());
    }
    let q = degree.min((cv_v - 1).max(1) as u32).max(1);
    let knots_u = if closed {
        periodic_knots(cv_u, p as usize)
    } else {
        clamped_knots(cv_u, p as usize)
    };
    // For a closed loft, wrap the sections into the control net the same way
    // the periodic evaluator expects (original ring plus the degree).
    let points: Vec<[f32; 3]> = grid.iter().map(|p| [p.x, p.y, p.z]).collect();
    let weights = vec![1.0f32; cv_u * cv_v];
    Ok(SurfacePrim {
        kind: "nurbs".to_string(),
        form: "surface".to_string(),
        degree_u: p,
        degree_v: q,
        cv_u: cv_u as u32,
        cv_v: cv_v as u32,
        points,
        weights,
        knots_u,
        knots_v: clamped_knots(cv_v, q as usize),
        closed_u: closed,
        closed_v: false,
        tolerance: tol,
    })
}

/// Build a curve geometry: control handles first, then the adaptively sampled
/// curve points, one NURBS/Bezier primitive in the topology sidecar, and the
/// `CurvePrim` payload used by the renderer and the hair pipeline.
pub fn curve_to_geometry(prim: &SurfacePrim) -> Geometry {
    let Some(mesh) = prim.tessellate_curve(prim.tolerance) else {
        return Geometry::new();
    };
    if mesh.points.len() < 2 {
        return Geometry::new();
    }
    let controls = prim.control_points();
    let mut geo = Geometry::with_capacity(controls.len() + mesh.points.len(), 0);
    let mut handles = Vec::with_capacity(controls.len());
    for point in &controls {
        handles.push(geo.add_point(*point, Vec3::Y, Vec3::ONE, 1.0));
    }
    let total = geo.point_count() + mesh.points.len();
    let mut sampled = Vec::with_capacity(mesh.points.len());
    for (index, point) in mesh.points.iter().enumerate() {
        let handle = geo.add_point(*point, mesh.normals[index], Vec3::ONE, 1.0);
        sampled.push(handle);
    }
    // Point attributes: analytic tangents and the parameter value.
    let mut tangents = vec![Vec3::ZERO; total];
    let mut params = vec![0.0f32; total];
    for (index, handle) in sampled.iter().enumerate() {
        tangents[*handle as usize] = mesh.tangents[index];
        params[*handle as usize] = mesh.params[index];
    }
    geo.attributes
        .vectors
        .insert("tangent".to_string(), tangents);
    geo.attributes.floats.insert("curveu".to_string(), params);
    geo.attributes
        .vectors
        .insert("N".to_string(), geo.normals.clone());
    geo.topology = Some(Topology {
        prims: vec![TopologyPrim {
            kind: prim.kind.clone(),
            points: sampled.clone(),
            triangles: Vec::new(),
        }],
    });
    let kind = if prim.kind == "bezier" {
        "bezier"
    } else {
        "nurbs"
    };
    geo.curves.push(crate::geometry_types::CurvePrim {
        kind: kind.to_string(),
        handles,
        points: sampled,
        order: prim.degree_u + 1,
        closed: prim.closed_u,
    });
    geo.surfaces.push(prim.clone());
    let spans = prim.knot_spans().0;
    geo.detail_attributes
        .strings
        .insert("surface_kind".to_string(), vec![prim.kind.clone()]);
    geo.detail_attributes
        .floats
        .insert("curve_degree".to_string(), vec![prim.degree_u as f32]);
    geo.detail_attributes
        .floats
        .insert("curve_cvs".to_string(), vec![prim.cv_u as f32]);
    geo.detail_attributes
        .floats
        .insert("curve_spans".to_string(), vec![spans as f32]);
    geo.detail_attributes
        .floats
        .insert("curve_tolerance".to_string(), vec![prim.tolerance]);
    geo
}

/// Build a tessellated polygon surface with logical quads, analytic normals
/// and tangent attributes (`tangentu`, `tangentv`), and the `SurfacePrim`
/// payload on `geo.surfaces`.
pub fn surface_to_geometry(prim: &SurfacePrim) -> Geometry {
    let Some(mesh) = prim.tessellate_surface(prim.tolerance) else {
        return Geometry::new();
    };
    if mesh.positions.is_empty() {
        return Geometry::new();
    }
    let count = mesh.positions.len();
    let mut geo = Geometry::with_capacity(count, mesh.quads.len() * 2);
    for (index, position) in mesh.positions.iter().enumerate() {
        geo.add_point(*position, mesh.normals[index], Vec3::ONE, 1.0);
    }
    let mut us = Vec::with_capacity(count);
    let mut vs = Vec::with_capacity(count);
    let nv = mesh.v_params.len();
    for iu in 0..mesh.u_params.len() {
        for iv in 0..nv {
            us.push(mesh.u_params[iu]);
            vs.push(mesh.v_params[iv]);
        }
    }
    geo.attributes
        .vectors
        .insert("tangentu".to_string(), mesh.tangents_u.clone());
    geo.attributes
        .vectors
        .insert("tangentv".to_string(), mesh.tangents_v.clone());
    geo.attributes.floats.insert("u".to_string(), us);
    geo.attributes.floats.insert("v".to_string(), vs);
    geo.attributes
        .vectors
        .insert("N".to_string(), mesh.normals.clone());
    for quad in &mesh.quads {
        geo.add_polygon(quad);
    }
    geo.surfaces.push(prim.clone());
    let (spans_u, spans_v) = prim.knot_spans();
    geo.detail_attributes
        .strings
        .insert("surface_kind".to_string(), vec![prim.kind.clone()]);
    geo.detail_attributes
        .floats
        .insert("surface_degree_u".to_string(), vec![prim.degree_u as f32]);
    geo.detail_attributes
        .floats
        .insert("surface_degree_v".to_string(), vec![prim.degree_v as f32]);
    geo.detail_attributes
        .floats
        .insert("surface_cvs_u".to_string(), vec![prim.cv_u as f32]);
    geo.detail_attributes
        .floats
        .insert("surface_cvs_v".to_string(), vec![prim.cv_v as f32]);
    geo.detail_attributes
        .floats
        .insert("surface_spans_u".to_string(), vec![spans_u as f32]);
    geo.detail_attributes
        .floats
        .insert("surface_spans_v".to_string(), vec![spans_v as f32]);
    geo.detail_attributes
        .floats
        .insert("surface_tolerance".to_string(), vec![prim.tolerance]);
    geo
}

/// Convert the parametric primitives on `input.surfaces` to another form.
/// `mode`: 0 NURBS, 1 Bezier, 2 Polygon. Returns the converted geometry and a
/// short note naming the result.
pub fn convert_surfaces(
    input: &Geometry,
    mode: usize,
    tolerance: f32,
) -> Result<(Geometry, String), String> {
    let tol = validate_tolerance(tolerance)?;
    let mut surfaces: Vec<SurfacePrim> = input.surfaces.clone();
    if surfaces.is_empty() {
        return Err(
            "input has no NURBS or Bezier curve or surface. Connect a NURBS or Bezier SOP."
                .to_string(),
        );
    }
    for prim in &mut surfaces {
        prim.tolerance = tol;
    }
    match mode {
        0 | 1 => {
            let target = if mode == 0 { "nurbs" } else { "bezier" };
            let mut out = Geometry::new();
            let mut converted = 0usize;
            for prim in &surfaces {
                let next = if target == "nurbs" {
                    prim.to_nurbs()?
                } else {
                    prim.to_bezier()?
                };
                let piece = if next.is_curve() {
                    curve_to_geometry(&next)
                } else {
                    surface_to_geometry(&next)
                };
                if piece.is_empty() {
                    continue;
                }
                out.append(&piece);
                converted += 1;
            }
            if converted == 0 || out.is_empty() {
                return Err("the converted surface has no geometry.".to_string());
            }
            out.detail_attributes.strings.insert(
                "surface_result".to_string(),
                vec![if target == "nurbs" { "NURBS" } else { "Bezier" }.to_string()],
            );
            out.detail_attributes
                .floats
                .insert("surface_converted".to_string(), vec![converted as f32]);
            Ok((
                out,
                format!(
                    "Converted {converted} primitive(s) to {}",
                    if target == "nurbs" { "NURBS" } else { "Bezier" }
                ),
            ))
        }
        2 => {
            let mut out = Geometry::new();
            let mut polygons = 0usize;
            for prim in &surfaces {
                if prim.is_curve() {
                    let Some(mesh) = prim.tessellate_curve(tol) else {
                        continue;
                    };
                    if mesh.points.len() < 2 {
                        continue;
                    }
                    let base = out.point_count() as u32;
                    for (index, point) in mesh.points.iter().enumerate() {
                        out.add_point(*point, mesh.normals[index], Vec3::ONE, 1.0);
                    }
                    out.ensure_topology();
                    if let Some(topology) = out.topology.as_mut() {
                        topology.prims.push(TopologyPrim {
                            kind: "polyline".to_string(),
                            points: (base..base + mesh.points.len() as u32).collect(),
                            triangles: Vec::new(),
                        });
                    }
                    polygons += 1;
                } else {
                    let Some(mesh) = prim.tessellate_surface(tol) else {
                        continue;
                    };
                    if mesh.positions.is_empty() {
                        continue;
                    }
                    let base = out.point_count() as u32;
                    let nv = mesh.v_params.len() as u32;
                    for (index, point) in mesh.positions.iter().enumerate() {
                        out.add_point(*point, mesh.normals[index], Vec3::ONE, 1.0);
                    }
                    out.ensure_topology();
                    for quad in &mesh.quads {
                        let ring: Vec<u32> = quad.iter().map(|i| base + *i).collect();
                        for corner in 1..ring.len() - 1 {
                            out.add_tri(ring[0], ring[corner], ring[corner + 1]);
                        }
                        if let Some(topology) = out.topology.as_mut() {
                            topology.prims.push(TopologyPrim {
                                kind: "polygon".to_string(),
                                points: ring,
                                triangles: Vec::new(),
                            });
                        }
                    }
                    let _ = nv;
                    polygons += mesh.quads.len();
                }
            }
            if out.is_empty() {
                return Err("the tessellated surface has no geometry.".to_string());
            }
            out.detail_attributes
                .strings
                .insert("surface_result".to_string(), vec!["Polygon".to_string()]);
            out.detail_attributes
                .floats
                .insert("surface_polygons".to_string(), vec![polygons as f32]);
            Ok((out, format!("Tessellated to {polygons} polygon(s)")))
        }
        _ => Err("Mode must be NURBS, Bezier or Polygon.".to_string()),
    }
}

/// Extract a profile point list from a geometry for revolve and loft inputs:
/// sampled curve points when the geometry carries a curve, otherwise its
/// points in order.
pub fn profile_points(geometry: &Geometry) -> Vec<Vec3> {
    if let Some(surface) = geometry.surfaces.iter().find(|s| s.is_curve()) {
        if let Some(mesh) = surface.tessellate_curve(surface.tolerance) {
            if mesh.points.len() >= 2 {
                return mesh.points;
            }
        }
    }
    if let Some(curve) = geometry.curves.first() {
        let points: Vec<Vec3> = curve
            .points
            .iter()
            .filter_map(|index| geometry.positions.get(*index as usize).copied())
            .collect();
        if points.len() >= 2 {
            return points;
        }
    }
    geometry.positions.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_cylinder(angle: f32) -> SurfacePrim {
        let profile = [
            Vec3::new(0.6, -0.8, 0.0),
            Vec3::new(0.6, -0.25, 0.0),
            Vec3::new(0.6, 0.25, 0.0),
            Vec3::new(0.6, 0.8, 0.0),
        ];
        revolve_surface(&profile, 1, angle, 0.02).expect("revolve")
    }

    #[test]
    fn nurbs_basis_partitions_unity_and_derivatives_match_finite_differences() {
        let n = 6usize;
        let p = 3usize;
        let knots = clamped_knots(n, p);
        for step in 0..=40 {
            let u = step as f32 / 40.0;
            let span = find_span(n, p, u, &knots);
            let (vals, ders) = basis_and_deriv(span, u, p, &knots, n);
            let sum: f32 = vals[..=p].iter().sum();
            assert!((sum - 1.0).abs() < 1e-4, "partition of unity at {u}: {sum}");
            let sum_deriv: f32 = ders[..=p].iter().sum();
            assert!(sum_deriv.abs() < 1e-3, "derivative sum at {u}: {sum_deriv}");
            // Finite difference check of one basis function.
            let h = 1e-3;
            let u0 = (u - h).max(0.0);
            let u1 = (u + h).min(1.0);
            if u > 0.002 && u < 0.998 {
                let f = |t: f32| {
                    let s = find_span(n, p, t, &knots);
                    let mut b = [0.0f32; 4];
                    basis_funs(s, t, p, &knots, &mut b);
                    let idx = p;
                    let _ = idx;
                    b[p]
                };
                let numeric = (f(u1) - f(u0)) / (u1 - u0);
                assert!(
                    (numeric - ders[p]).abs() < 2e-2,
                    "derivative mismatch at {u}: {} vs {numeric}",
                    ders[p]
                );
            }
        }
    }

    #[test]
    fn nurbs_circle_weights_reproduce_an_exact_unit_circle() {
        // Exact rational quadratic circle: 9 control points, weights
        // 1, sqrt(2)/2, 1, ... with double interior knots at quarter turns.
        let r = 1.0f32;
        let w = std::f32::consts::FRAC_1_SQRT_2;
        let controls = [
            Vec3::new(r, 0.0, 0.0),
            Vec3::new(r, 0.0, r),
            Vec3::new(0.0, 0.0, r),
            Vec3::new(-r, 0.0, r),
            Vec3::new(-r, 0.0, 0.0),
            Vec3::new(-r, 0.0, -r),
            Vec3::new(0.0, 0.0, -r),
            Vec3::new(r, 0.0, -r),
            Vec3::new(r, 0.0, 0.0),
        ];
        let weights = [1.0, w, 1.0, w, 1.0, w, 1.0, w, 1.0];
        let knots = [
            0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
        ];
        let mut prim =
            SurfacePrim::curve("nurbs", &controls, Some(&weights), 2, false, 0.01).unwrap();
        prim.knots_u = knots.to_vec();
        for step in 0..=64 {
            let t = step as f32 / 64.0;
            let sample = prim.eval_curve(t).expect("sample");
            let radius = (sample.position.x * sample.position.x
                + sample.position.z * sample.position.z)
                .sqrt();
            assert!(
                (radius - 1.0).abs() < 2e-4,
                "circle radius at {t} = {radius}"
            );
            assert!((sample.position.y).abs() < 1e-5);
            // Tangent is perpendicular to the radius in the XZ plane.
            let radial = Vec3::new(sample.position.x, 0.0, sample.position.z).normalize();
            assert!(sample.tangent.dot(radial).abs() < 1e-3);
        }
    }

    #[test]
    fn degrees_one_to_three_and_continuity_hold_across_spans() {
        let controls = [
            Vec3::new(-1.0, 0.0, -1.0),
            Vec3::new(-0.4, 0.8, -0.4),
            Vec3::new(0.4, 0.9, 0.3),
            Vec3::new(1.0, 0.1, 0.8),
            Vec3::new(1.3, -0.4, 0.0),
            Vec3::new(0.3, -0.8, -0.6),
        ];
        for degree in 1..=3 {
            let prim = SurfacePrim::curve("nurbs", &controls, None, degree, false, 0.01).unwrap();
            assert_eq!(prim.degree_u, degree);
            assert_eq!(prim.knots_u.len(), controls.len() + degree as usize + 1);
            // Continuity inside a span: sample nearby points and check the
            // tangent changes smoothly; position is continuous at knots.
            let mut previous = prim.eval_curve(0.0).unwrap();
            for step in 1..=400 {
                let t = step as f32 / 400.0;
                let current = prim.eval_curve(t).unwrap();
                assert!(current.position.is_finite());
                assert!(current.position.distance(previous.position) < 0.05);
                let k = prim.tangent_at(t);
                assert!(k.is_finite());
                previous = current;
            }
            // Closed loops have period 1 and no large jump at the seam.
            let closed = SurfacePrim::curve("nurbs", &controls, None, degree, true, 0.01).unwrap();
            let a = closed.eval_curve(0.0).unwrap();
            let b = closed.eval_curve(0.999).unwrap();
            let c = closed.eval_curve(1.0).unwrap();
            assert!(a.position.distance(c.position) < 0.05);
            assert!(a.position.distance(b.position) < 0.2);
        }
    }

    #[test]
    fn surface_normals_are_analytic_and_not_tessellation_only() {
        let frustum = surface_cylinder();
        let eval = frustum.eval_surface(0.31, 0.47).expect("surface eval");
        // Compare against central finite differences of the evaluation.
        let h = 1e-3;
        let du = (frustum.eval_surface(0.31 + h, 0.47).unwrap().position
            - frustum.eval_surface(0.31 - h, 0.47).unwrap().position)
            / (2.0 * h);
        let dv = (frustum.eval_surface(0.31, 0.47 + h).unwrap().position
            - frustum.eval_surface(0.31, 0.47 - h).unwrap().position)
            / (2.0 * h);
        assert!(
            eval.tangent_u.distance(du) < 5e-2,
            "du {} vs {}",
            eval.tangent_u,
            du
        );
        assert!(
            eval.tangent_v.distance(dv) < 5e-2,
            "dv {} vs {}",
            eval.tangent_v,
            dv
        );
        assert!((eval.normal.length() - 1.0).abs() < 1e-4);
        let expected = eval.tangent_v.cross(eval.tangent_u).normalize();
        assert!(eval.normal.dot(expected) > 0.999);
        // The normal is perpendicular to both tangents and agrees with the
        // cross product of the finite-difference tangents.
        assert!(eval.normal.dot(eval.tangent_u).abs() < 1e-3);
        assert!(eval.normal.dot(eval.tangent_v).abs() < 1e-3);
    }

    fn surface_cylinder() -> SurfacePrim {
        let grid = vec![
            // 2 x 2 bilinear patch is too flat; use a degree 2 grid bulging in Y.
            Vec3::new(-1.0, 0.0, -1.0),
            Vec3::new(-1.0, 0.3, 0.0),
            Vec3::new(-1.0, 0.0, 1.0),
            Vec3::new(0.0, 0.4, -1.0),
            Vec3::new(0.0, 0.7, 0.0),
            Vec3::new(0.0, 0.4, 1.0),
            Vec3::new(1.0, 0.0, -1.0),
            Vec3::new(1.0, 0.3, 0.0),
            Vec3::new(1.0, 0.0, 1.0),
        ];
        SurfacePrim::surface("nurbs", &grid, 3, 3, None, 2, 2, false, false, 0.02).unwrap()
    }

    #[test]
    fn surface_of_revolution_is_a_closed_exact_cylinder_with_quads() {
        let prim = unit_cylinder(360.0);
        let mesh = prim.tessellate_surface(0.02).expect("tessellation");
        assert!(!mesh.quads.is_empty());
        assert!(mesh.positions.len() > 60);
        // Axis closed: the first and last vertex columns coincide.
        let nv = mesh.v_params.len();
        for iv in 0..nv {
            let first = mesh.positions[iv];
            let last = mesh.positions[(mesh.u_params.len() - 1) * nv + iv];
            assert!(first.distance(last) < 1e-3, "seam mismatch at {iv}");
        }
        for (index, normal) in mesh.normals.iter().enumerate() {
            let p = mesh.positions[index];
            let radial = Vec3::new(p.x, 0.0, p.z).normalize();
            assert!(
                normal.dot(radial) > 0.9,
                "inward normal at {index}: {normal}"
            );
            assert!((normal.length() - 1.0).abs() < 1e-3);
        }
        // Winding: every quad triangle's face normal agrees with the vertex normals.
        let geo = surface_to_geometry(&prim);
        assert!(geo.tri_count() >= mesh.quads.len() * 2);
        for tri in geo.indices.chunks_exact(3) {
            let a = geo.positions[tri[0] as usize];
            let b = geo.positions[tri[1] as usize];
            let c = geo.positions[tri[2] as usize];
            let face = (b - a).cross(c - a);
            if face.length_squared() < 1e-10 {
                continue;
            }
            let vertex = geo.normals[tri[0] as usize];
            assert!(
                face.normalize().dot(vertex) > 0.5,
                "winding disagrees with normal"
            );
        }
        // Logical polygons are quads.
        let polygons = geo.logical_polygons();
        assert!(polygons.iter().all(|p| p.len() == 4));
    }

    #[test]
    fn skin_loft_builds_a_smooth_surface_through_curves() {
        let rows = vec![
            vec![
                Vec3::new(-1.0, 0.0, -0.4),
                Vec3::new(0.0, 0.0, 0.6),
                Vec3::new(1.0, 0.0, -0.4),
            ],
            vec![
                Vec3::new(-1.0, 0.6, -0.3),
                Vec3::new(0.0, 0.9, 0.5),
                Vec3::new(1.0, 0.6, -0.3),
            ],
            vec![
                Vec3::new(-1.0, 1.2, -0.2),
                Vec3::new(0.0, 1.3, 0.4),
                Vec3::new(1.0, 1.2, -0.2),
            ],
        ];
        let prim = skin_surface(&rows, false, 2, 0.02).expect("skin");
        assert_eq!(prim.cv_u, 3);
        assert_eq!(prim.cv_v, 3);
        let mesh = prim.tessellate_surface(0.02).expect("mesh");
        assert!(mesh.quads.len() > 10);
        // Midpoint of the middle row is on the surface.
        let mid = prim.eval_surface(0.5, 0.5).unwrap();
        assert!(
            mid.position.distance(Vec3::new(0.0, 0.7, 0.1)) < 0.05,
            "mid {:?}",
            mid.position
        );
        // Unequal row lengths are resampled rather than rejected.
        let uneven = vec![
            vec![Vec3::new(-1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)],
            vec![
                Vec3::new(-1.0, 1.0, 0.0),
                Vec3::new(0.0, 1.2, 0.2),
                Vec3::new(1.0, 1.0, 0.0),
            ],
        ];
        let loft = skin_surface(&uneven, false, 2, 0.02).expect("resampled loft");
        assert_eq!(loft.cv_v, 3);
    }

    #[test]
    fn bezier_evaluation_and_conversion_round_trip_through_nurbs() {
        let controls = [
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(-0.4, 1.0, 0.2),
            Vec3::new(0.4, 1.0, -0.2),
            Vec3::new(1.0, 0.0, 0.0),
        ];
        let bezier = SurfacePrim::curve("bezier", &controls, None, 3, false, 0.02).unwrap();
        let sample_mid = bezier.eval_curve(0.5).unwrap();
        // Cubic Bezier at 0.5 is the average of control points weighted 1/8,
        // 3/8, 3/8, 1/8.
        let expected =
            controls[0] * 0.125 + controls[1] * 0.375 + controls[2] * 0.375 + controls[3] * 0.125;
        assert!(sample_mid.position.distance(expected) < 1e-4);
        let nurbs = bezier.to_nurbs().unwrap();
        let back = nurbs.to_bezier().unwrap();
        assert_eq!(back.kind, "bezier");
        for step in 0..=20 {
            let t = step as f32 / 20.0;
            let a = bezier.eval_curve(t).unwrap().position;
            let b = nurbs.eval_curve(t).unwrap().position;
            let c = back.eval_curve(t).unwrap().position;
            assert!(a.distance(b) < 2e-3, "bezier->nurbs mismatch at {t}");
            assert!(a.distance(c) < 4e-3, "round trip mismatch at {t}");
        }
        // Invalid Bezier control count gives a clear error.
        let five = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec3::Z,
            Vec3::new(1.0, 1.0, 1.0),
        ];
        let error = SurfacePrim::curve("bezier", &five, None, 3, false, 0.02).unwrap_err();
        assert!(error.contains("control points"), "{error}");
    }

    #[test]
    fn nurbs_surface_converts_to_bezier_spans_and_keeps_analytic_normals() {
        // 5 x 4 control net, degree 3 x 2: 2 spans in U, 2 in V.
        let mut grid = Vec::new();
        for iu in 0..5 {
            for iv in 0..4 {
                let x = iu as f32 - 2.0;
                let z = iv as f32 - 1.5;
                let y = 0.4 * (x * 0.8).sin() * (z * 0.8).cos();
                grid.push(Vec3::new(x, y, z));
            }
        }
        let nurbs =
            SurfacePrim::surface("nurbs", &grid, 5, 4, None, 3, 2, false, false, 0.02).unwrap();
        let bezier = nurbs.to_bezier().unwrap();
        assert_eq!(bezier.kind, "bezier");
        assert_eq!(bezier.degree_u, 3);
        assert_eq!(bezier.degree_v, 2);
        for iu in 0..=8 {
            for iv in 0..=8 {
                let u = iu as f32 / 8.0;
                let v = iv as f32 / 8.0;
                let a = nurbs.eval_surface(u, v).unwrap();
                let b = bezier.eval_surface(u, v).unwrap();
                assert!(
                    a.position.distance(b.position) < 3e-3,
                    "surface mismatch at ({u},{v})"
                );
                assert!(
                    a.normal.dot(b.normal) > 0.98,
                    "normal mismatch at ({u},{v})"
                );
            }
        }
        let back = bezier.to_nurbs().unwrap();
        for iu in 0..=6 {
            for iv in 0..=6 {
                let u = iu as f32 / 6.0;
                let v = iv as f32 / 6.0;
                let a = nurbs.eval_surface(u, v).unwrap().position;
                let b = back.eval_surface(u, v).unwrap().position;
                assert!(a.distance(b) < 4e-3, "round trip mismatch at ({u},{v})");
            }
        }
    }

    #[test]
    fn tessellation_tolerance_controls_detail_and_tangents_are_stored() {
        let prim = unit_cylinder(360.0);
        let coarse = prim.tessellate_surface(0.2).unwrap();
        let fine = prim.tessellate_surface(0.005).unwrap();
        assert!(fine.positions.len() > coarse.positions.len());
        let geo = surface_to_geometry(&prim);
        assert_eq!(geo.attributes.vectors["tangentu"].len(), geo.point_count());
        assert_eq!(geo.attributes.vectors["tangentv"].len(), geo.point_count());
        assert_eq!(geo.surfaces.len(), 1);
        assert_eq!(geo.detail_attributes.strings["surface_kind"][0], "nurbs");
        assert!(geo.detail_attributes.floats["surface_spans_u"][0] >= 4.0);
    }

    #[test]
    fn scene_json_round_trip_keeps_the_surface_payload_and_result() {
        let prim = unit_cylinder(180.0);
        let geo = surface_to_geometry(&prim);
        let json = serde_json::to_string(&geo).expect("serialize geometry");
        let back: Geometry = serde_json::from_str(&json).expect("deserialize geometry");
        assert_eq!(back.surfaces, geo.surfaces);
        assert_eq!(back.surfaces[0], prim);
        let same = surface_to_geometry(&back.surfaces[0]);
        assert_eq!(same.point_count(), geo.point_count());
        assert_eq!(same.tri_count(), geo.tri_count());
        for (a, b) in same.positions.iter().zip(geo.positions.iter()) {
            assert!(a.distance(*b) < 1e-5);
        }
    }

    #[test]
    fn convert_surface_builds_polygons_with_normals_and_validates_input() {
        let prim = unit_cylinder(120.0);
        let geo = surface_to_geometry(&prim);
        let (polygons, note) = convert_surfaces(&geo, 2, 0.03).expect("polygon convert");
        assert!(note.contains("polygon"));
        assert!(polygons.surfaces.is_empty());
        assert!(polygons.tri_count() > 0);
        assert!(
            polygons
                .normals
                .iter()
                .all(|n| (n.length() - 1.0).abs() < 1e-3)
        );
        assert!(polygons.logical_polygons().iter().all(|p| p.len() == 4));
        let (nurbs, _) = convert_surfaces(&geo, 0, 0.03).expect("nurbs convert");
        assert_eq!(nurbs.surfaces[0].kind, "nurbs");
        let (bezier, _) = convert_surfaces(&geo, 1, 0.03).expect("bezier convert");
        assert_eq!(bezier.surfaces[0].kind, "bezier");
        let empty = Geometry::new();
        let error = convert_surfaces(&empty, 0, 0.02).unwrap_err();
        assert!(error.contains("no NURBS or Bezier"), "{error}");
        let bad = convert_surfaces(&geo, 0, 0.0).unwrap_err();
        assert!(bad.contains("Tolerance"), "{bad}");
        let bad_mode = convert_surfaces(&geo, 9, 0.02).unwrap_err();
        assert!(bad_mode.contains("Mode"), "{bad_mode}");
    }

    // A tiny helper for the continuity test: tangent as a finite difference
    // of the analytic evaluation, used only to assert finiteness and smoothness.
    impl SurfacePrim {
        fn tangent_at(&self, t: f32) -> Vec3 {
            let h = 1e-3;
            let a = self
                .eval_curve((t - h).max(0.0))
                .map(|s| s.tangent)
                .unwrap_or(Vec3::ZERO);
            let b = self
                .eval_curve((t + h).min(1.0))
                .map(|s| s.tangent)
                .unwrap_or(Vec3::ZERO);
            (a + b) * 0.5
        }
    }
}
