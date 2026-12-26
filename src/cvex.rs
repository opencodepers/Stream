//! The CVEX runner node: compile one VEX snippet, then run it over the points
//! of an input geometry or over the points of a second surface input.
//!
//! The parser and interpreter are the same ones used by SOP, POP, DOP, CHOP
//! and COP nodes. A compile error runs nothing and returns the input unchanged.
//! A runtime error leaves just that run's point unchanged and continues.

use std::cell::RefCell;

use glam::Vec3;

use crate::geometry::Geometry;

/// The default CVEX snippet. It reads `@P`, `@N`, `@up` and writes every
/// attribute the runner exposes.
pub const DEFAULT_SNIPPET: &str = "@P.y += 0.35 * sin(@P.x * 2.5);\n@Cd = { 0.3 + 0.5 * @N.y, 0.62, 0.85 - 0.35 * @N.y };\n@v = @up * 0.05;\n@A = 1.0;";

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The last compile or runtime error from the CVEX node, for the parameter
/// pane. A runtime error is written as `run N: <message>` with a zero-based N.
pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|slot| slot.borrow().clone())
}

pub fn clear_error() {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = None);
}

fn record(error: String) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(error));
}

/// Run a CVEX snippet over `target`. With `surface` set, `target` is the
/// surface input and `@uv` is supplied from its existing column or a planar
/// projection of its bounds. Returns the result and records any error for the
/// pane; a compile error returns `target` unchanged.
pub fn run(source: &str, target: &Geometry, surface: bool) -> Geometry {
    clear_error();
    let program = match crate::vex::CvexProgram::compile(source) {
        Ok(program) => program,
        Err(error) => {
            record(error.to_string());
            return target.clone();
        }
    };
    let result = program.run(target, surface);
    if let Some(error) = result.error {
        record(error);
    }
    result.geometry
}

/// The default fur CVEX snippet. It is a `cvex_begin` entry function that
/// bends every curve with a sine of `@curveu`, tapers it with `@furscale` and
/// writes a custom `fur_tip` attribute.
pub const DEFAULT_FUR_SNIPPET: &str = "void cvex_begin() {\n    float wave = sin(@curveu * 3.14159) * 0.24;\n    @P.x += wave;\n    @P.z += wave * 0.5 * sin(@curveid * 1.3 + @freq);\n    @v = { 0.0, 0.2 * @curveu, 0.0 };\n    @furscale = 1.0 - 0.25 * @curveu;\n    @fur_tip = @curveu;\n}";

/// Which elements a fur CVEX run visits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FurMode {
    /// Run once for each point of the selected curves.
    Point,
    /// Run once for each selected curve, at its root point.
    Curve,
}

impl FurMode {
    pub fn from_index(index: usize) -> Self {
        if index == 1 {
            FurMode::Curve
        } else {
            FurMode::Point
        }
    }
}

/// One curve in a fur or curve geometry stream. `points` is every point of the
/// curve in order along it. `stations` groups the points that share one
/// position along the curve: a ribbon has two points per station and a plain
/// curve has one.
struct FurCurve {
    points: Vec<usize>,
    stations: Vec<Vec<usize>>,
    length: f32,
    root: usize,
}

struct FurCurves {
    curves: Vec<FurCurve>,
    point_u: Vec<f32>,
    point_id: Vec<f32>,
}

fn group_key(value: f32) -> i64 {
    (value * 1000.0).round() as i64
}

fn build_fur_curves(geometry: &Geometry) -> FurCurves {
    let count = geometry.positions.len();
    let hair_id = geometry.attributes.floats.get("hair_id");
    let hair_u = geometry.attributes.floats.get("hair_u");
    let explicit_id = geometry.attributes.floats.get("curveid");
    let explicit_u = geometry.attributes.floats.get("curveu");
    let id_attr = if hair_id.is_some() && hair_u.is_some() {
        hair_id
    } else {
        explicit_id
    };
    let u_attr = if hair_id.is_some() && hair_u.is_some() {
        hair_u
    } else {
        explicit_u
    };

    let mut groups: std::collections::BTreeMap<i64, Vec<usize>> = std::collections::BTreeMap::new();
    if count > 0 {
        if let Some(ids) = id_attr {
            for index in 0..count {
                let id = ids.get(index).copied().unwrap_or(0.0);
                groups.entry(group_key(id)).or_default().push(index);
            }
        } else {
            groups.insert(0, (0..count).collect());
        }
    }

    let mut curves = Vec::with_capacity(groups.len());
    let mut point_u = vec![0.0f32; count];
    let mut point_id = vec![0.0f32; count];
    for (key, mut points) in groups.into_iter() {
        if let Some(u_values) = u_attr {
            points.sort_by(|&a, &b| {
                let ua = u_values.get(a).copied().unwrap_or(0.0);
                let ub = u_values.get(b).copied().unwrap_or(0.0);
                ua.partial_cmp(&ub)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.cmp(&b))
            });
        }
        let mut stations: Vec<Vec<usize>> = Vec::new();
        if let Some(u_values) = u_attr {
            for &point in &points {
                let u = u_values.get(point).copied().unwrap_or(0.0);
                point_u[point] = u;
                if let Some(last) = stations.last_mut() {
                    let last_point = last[0];
                    let last_u = u_values.get(last_point).copied().unwrap_or(0.0);
                    if (u - last_u).abs() < 1e-5 {
                        last.push(point);
                        continue;
                    }
                }
                stations.push(vec![point]);
            }
        } else {
            let total = points.len().max(1);
            for (step, &point) in points.iter().enumerate() {
                let u = if total > 1 {
                    step as f32 / (total - 1) as f32
                } else {
                    0.0
                };
                point_u[point] = u;
                stations.push(vec![point]);
            }
        }
        let id = id_attr
            .and_then(|values| values.get(points[0]).copied())
            .unwrap_or(key as f32);
        let mut length = 0.0f32;
        for pair in stations.windows(2) {
            let a = station_center(geometry, &pair[0]);
            let b = station_center(geometry, &pair[1]);
            length += a.distance(b);
        }
        let root = stations
            .first()
            .and_then(|station| station.first())
            .copied()
            .unwrap_or(points[0]);
        for &point in &points {
            point_id[point] = id;
        }
        curves.push(FurCurve {
            points,
            stations,
            length,
            root,
        });
    }
    FurCurves {
        curves,
        point_u,
        point_id,
    }
}

fn station_center(geometry: &Geometry, station: &[usize]) -> Vec3 {
    if station.is_empty() {
        return Vec3::ZERO;
    }
    let mut center = Vec3::ZERO;
    for &point in station {
        center += geometry.positions.get(point).copied().unwrap_or(Vec3::ZERO);
    }
    center / station.len() as f32
}

/// A deterministic value in [0, 1) from the node seed and a curve index.
fn seeded01(seed: u32, index: usize) -> f32 {
    let mut x = seed
        .wrapping_mul(747_796_405)
        .wrapping_add((index as u32).wrapping_mul(2_891_336_453))
        .wrapping_add(1);
    x ^= x >> 16;
    x = x.wrapping_mul(2_246_822_519);
    x ^= x >> 13;
    x = x.wrapping_mul(3_266_489_917);
    x ^= x >> 16;
    (x & 0xFF_FFFF) as f32 / 16_777_215.0
}

fn ensure_float(geometry: &mut Geometry, name: &str, count: usize, default: f32) {
    let column = geometry
        .attributes
        .floats
        .entry(name.to_string())
        .or_default();
    if column.len() < count {
        column.resize(count, default);
    }
}

fn ensure_vector(geometry: &mut Geometry, name: &str, count: usize, default: Vec3) {
    let column = geometry
        .attributes
        .vectors
        .entry(name.to_string())
        .or_default();
    if column.len() < count {
        column.resize(count, default);
    }
}

fn prepare_fur(geometry: &Geometry, curves: &FurCurves, seed: u32) -> Geometry {
    let count = geometry.positions.len();
    let mut out = geometry.clone();
    if out.normals.len() < count {
        out.normals.resize(count, Vec3::new(0.0, 0.0, 1.0));
    }
    if out.colors.len() < count {
        out.colors.resize(count, Vec3::ONE);
    }
    if out.pscale.len() < count {
        out.pscale.resize(count, 1.0);
    }
    ensure_float(&mut out, "A", count, 1.0);
    ensure_vector(&mut out, "v", count, Vec3::ZERO);
    ensure_vector(&mut out, "up", count, Vec3::Y);
    let existing_freq = geometry.attributes.floats.get("freq").cloned();
    let mut curveu = vec![0.0f32; count];
    let mut curveid = vec![0.0f32; count];
    let mut curvenum = vec![0.0f32; count];
    let mut curve_length = vec![0.0f32; count];
    let mut freq = vec![1.0f32; count];
    let mut furscale = vec![1.0f32; count];
    for (index, curve) in curves.curves.iter().enumerate() {
        let curve_freq = 0.5 + seeded01(seed, index);
        for &point in &curve.points {
            curveu[point] = curves.point_u[point];
            curveid[point] = curves.point_id[point];
            curvenum[point] = index as f32;
            curve_length[point] = curve.length;
            freq[point] = existing_freq
                .as_ref()
                .and_then(|values| values.get(point).copied())
                .unwrap_or(curve_freq);
            furscale[point] = 1.0;
        }
    }
    out.attributes.floats.insert("curveu".to_string(), curveu);
    out.attributes.floats.insert("curveid".to_string(), curveid);
    out.attributes
        .floats
        .insert("curvenum".to_string(), curvenum);
    out.attributes
        .floats
        .insert("curveLength".to_string(), curve_length);
    out.attributes.floats.insert("freq".to_string(), freq);
    out.attributes
        .floats
        .insert("furscale".to_string(), furscale);
    out.attributes.floats.insert(
        "ncurves".to_string(),
        vec![curves.curves.len() as f32; count],
    );
    out.attributes
        .floats
        .insert("npoints".to_string(), vec![count as f32; count]);
    out
}

fn group_selection(geometry: &Geometry, group: &str, count: usize) -> Vec<bool> {
    let trimmed = group.trim();
    if trimmed.is_empty() || trimmed == "*" {
        return vec![true; count];
    }
    let mut selected = vec![false; count];
    if let Some(indices) = geometry.groups.points.get(trimmed) {
        for &index in indices {
            if let Some(slot) = selected.get_mut(index as usize) {
                *slot = true;
            }
        }
    } else {
        for index in crate::attributes::parse_group(trimmed, count) {
            if let Some(slot) = selected.get_mut(index as usize) {
                *slot = true;
            }
        }
    }
    selected
}

fn curve_length_now(geometry: &Geometry, curve: &FurCurve) -> f32 {
    let mut length = 0.0f32;
    for pair in curve.stations.windows(2) {
        let a = station_center(geometry, &pair[0]);
        let b = station_center(geometry, &pair[1]);
        length += a.distance(b);
    }
    length
}

fn scale_curve_about_root(geometry: &mut Geometry, curve: &FurCurve, factor: f32) {
    let root = curve
        .stations
        .first()
        .map(|station| station_center(geometry, station))
        .unwrap_or_else(|| {
            geometry
                .positions
                .get(curve.root)
                .copied()
                .unwrap_or(Vec3::ZERO)
        });
    for &point in &curve.points {
        if let Some(position) = geometry.positions.get_mut(point) {
            *position = root + (*position - root) * factor;
        }
    }
}

/// Apply the curve-level writes that a curve run made at the representative
/// point: a change in P moves the whole curve, a change in v sets the curve's
/// velocity, and a changed custom attribute is copied to every point.
fn propagate_curve_writes(
    out: &mut Geometry,
    before: &Geometry,
    curves: &FurCurves,
    selected: &[bool],
) {
    let count = out.positions.len();
    for (index, curve) in curves.curves.iter().enumerate() {
        if !selected.get(index).copied().unwrap_or(false) || curve.points.is_empty() {
            continue;
        }
        let rep = curve.root;
        let delta = out.positions[rep] - before.positions[rep];
        if delta.length_squared() > 1e-12 {
            for &point in &curve.points {
                out.positions[point] = before.positions[point] + delta;
            }
        }
        let before_v = before
            .attributes
            .vectors
            .get("v")
            .and_then(|column| column.get(rep))
            .copied()
            .unwrap_or(Vec3::ZERO);
        let new_v = out
            .attributes
            .vectors
            .get("v")
            .and_then(|column| column.get(rep))
            .copied()
            .unwrap_or(Vec3::ZERO);
        if (new_v - before_v).length_squared() > 1e-12 {
            ensure_vector(out, "v", count, Vec3::ZERO);
            if let Some(column) = out.attributes.vectors.get_mut("v") {
                for &point in &curve.points {
                    column[point] = new_v;
                }
            }
        }
        let names: Vec<String> = out.attributes.floats.keys().cloned().collect();
        for name in names {
            let old = before
                .attributes
                .floats
                .get(&name)
                .and_then(|column| column.get(rep))
                .copied();
            let new = out
                .attributes
                .floats
                .get(&name)
                .and_then(|column| column.get(rep))
                .copied();
            if new != old {
                let value = new.unwrap_or(0.0);
                if let Some(column) = out.attributes.floats.get_mut(&name) {
                    if column.len() < count {
                        column.resize(count, 0.0);
                    }
                    for &point in &curve.points {
                        column[point] = value;
                    }
                }
            }
        }
        let names: Vec<String> = out.attributes.vectors.keys().cloned().collect();
        for name in names {
            if name == "v" {
                continue;
            }
            let old = before
                .attributes
                .vectors
                .get(&name)
                .and_then(|column| column.get(rep))
                .copied();
            let new = out
                .attributes
                .vectors
                .get(&name)
                .and_then(|column| column.get(rep))
                .copied();
            if new != old {
                let value = new.unwrap_or(Vec3::ZERO);
                if let Some(column) = out.attributes.vectors.get_mut(&name) {
                    if column.len() < count {
                        column.resize(count, Vec3::ZERO);
                    }
                    for &point in &curve.points {
                        column[point] = value;
                    }
                }
            }
        }
    }
}

/// Run a fur CVEX snippet over fur or curve geometry. `mode` selects one run
/// per point or one run per curve. `entry` names the entry function, such as
/// `cvex_begin`, `fur_shader`, `disp_shader` or `surface_shader`; an empty
/// name (or the default `cvex_begin` when no such function exists) runs the
/// top-level statements. `preserve_length` restores each curve's original
/// length after position edits, before `furscale` is applied. A compile error
/// runs nothing, records the line and column, and returns the input unchanged.
pub fn run_fur(
    source: &str,
    target: &Geometry,
    mode: FurMode,
    entry: &str,
    group: &str,
    preserve_length: bool,
    seed: u32,
) -> Geometry {
    clear_error();
    let program = match crate::vex::CvexProgram::compile(source) {
        Ok(program) => program,
        Err(error) => {
            record(error.to_string());
            return target.clone();
        }
    };
    let curves = build_fur_curves(target);
    if curves.curves.is_empty() {
        return target.clone();
    }
    let count = target.positions.len();
    let selected = group_selection(target, group, count);
    let prepared = prepare_fur(target, &curves, seed);
    let before = prepared.clone();
    let selected_curves: Vec<bool> = curves
        .curves
        .iter()
        .map(|curve| curve.points.iter().any(|&point| selected[point]))
        .collect();
    let elements: Vec<usize> = match mode {
        FurMode::Point => (0..count).filter(|&point| selected[point]).collect(),
        FurMode::Curve => curves
            .curves
            .iter()
            .enumerate()
            .filter(|(index, _)| selected_curves[*index])
            .map(|(_, curve)| curve.root)
            .collect(),
    };
    let result = program.run_fur_prepared(target, prepared, &elements, entry);
    if let Some(error) = result.error {
        record(error);
    }
    let mut out = result.geometry;
    if mode == FurMode::Curve {
        propagate_curve_writes(&mut out, &before, &curves, &selected_curves);
    }
    if preserve_length {
        for (index, curve) in curves.curves.iter().enumerate() {
            if !selected_curves[index] || curve.length <= 1e-6 {
                continue;
            }
            let now = curve_length_now(&out, curve);
            if now > 1e-6 {
                scale_curve_about_root(&mut out, curve, curve.length / now);
            }
        }
    }
    let scales = out.attributes.floats.get("furscale").cloned();
    if let Some(scales) = scales {
        for (index, curve) in curves.curves.iter().enumerate() {
            if !selected_curves[index] {
                continue;
            }
            let root = curve
                .stations
                .first()
                .map(|station| station_center(&out, station))
                .unwrap_or_else(|| out.positions.get(curve.root).copied().unwrap_or(Vec3::ZERO));
            for &point in &curve.points {
                let scale = scales.get(point).copied().unwrap_or(1.0).clamp(0.01, 4.0);
                if let Some(position) = out.positions.get_mut(point) {
                    *position = root + (*position - root) * scale;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{Anim, Playback};
    use crate::geometry;
    use crate::graph::Graph;
    use crate::nodes::{self, NodeKind, Value};

    fn cvex_values(snippet: &str, surface: bool) -> nodes::Values {
        let mut values = nodes::defaults(NodeKind::Cvex);
        values.0[0] = Value::Text(snippet.to_string());
        values.0[1] = Value::Enum(if surface { 1 } else { 0 });
        values
    }

    #[test]
    fn points_run_reads_and_writes_all_six_attributes() {
        let grid = geometry::grid_mesh(glam::Vec2::splat(2.0), 2);
        let snippet = "\
@P.y += 0.5 + @P.x;
@N = normalize(@N + { 0.1, 0.0, 0.0 });
@Cd = { @A, @up.y, 0.25 };
@A = @A + 0.25;
@v = @up * 2.0;
@up = @N;";
        let values = cvex_values(snippet, false);
        let out = nodes::evaluate(NodeKind::Cvex, &[Some(&grid)], &values);
        assert!(last_error().is_none(), "{:?}", last_error());
        let first = grid.positions[0];
        assert!((out.positions[0].y - (first.y + 0.5 + first.x)).abs() < 1e-5);
        let expected_normal = glam::Vec3::new(0.1, 1.0, 0.0).normalize();
        assert!((out.normals[0] - expected_normal).length() < 1e-5);
        assert!((out.colors[0] - glam::Vec3::new(1.0, 1.0, 0.25)).length() < 1e-5);
        assert!((out.attributes.floats["A"][0] - 1.25).abs() < 1e-5);
        assert!((out.attributes.vectors["v"][0] - glam::Vec3::new(0.0, 2.0, 0.0)).length() < 1e-5);
        assert!((out.attributes.vectors["up"][0] - expected_normal).length() < 1e-5);
        assert_ne!(grid.positions, out.positions, "input grid stays untouched");
    }

    #[test]
    fn surface_run_uses_second_input_and_writes_cd_from_p_n_uv() {
        let primary = geometry::grid_mesh(glam::Vec2::splat(2.0), 1);
        let surface = geometry::grid_mesh(glam::Vec2::splat(4.0), 2);
        let snippet = "@Cd = { @uv.x, @uv.y, clamp(@P.y + 0.5, 0.0, 1.0) };\n@A = @N.y;";
        let values = cvex_values(snippet, true);
        let out = nodes::evaluate(NodeKind::Cvex, &[Some(&primary), Some(&surface)], &values);
        assert!(last_error().is_none(), "{:?}", last_error());
        assert_eq!(out.positions.len(), surface.positions.len());
        assert_eq!(out.positions, surface.positions);
        let corner = surface.positions.len() - 1;
        let color = out.colors[corner];
        assert!((color.x - 1.0).abs() < 1e-5, "{color:?}");
        assert!((color.y - 1.0).abs() < 1e-5, "{color:?}");
        assert!((color.z - 0.5).abs() < 1e-5, "{color:?}");
        assert!((out.attributes.floats["A"][corner] - 1.0).abs() < 1e-5);
        // A failed surface point stays unchanged; the other points still update.
        let failing = "@Cd = { 0.9, 0.1, 0.2 };\nif (@ptnum == 4) { float bad = 1.0 / 0.0; }";
        let out = nodes::evaluate(
            NodeKind::Cvex,
            &[Some(&primary), Some(&surface)],
            &cvex_values(failing, true),
        );
        let error = last_error().expect("runtime error is reported");
        assert!(error.starts_with("run 4:"), "{error}");
        assert!((out.colors[4] - surface.colors[4]).length() < 1e-6);
        assert!((out.colors[0] - glam::Vec3::new(0.9, 0.1, 0.2)).length() < 1e-5);
    }

    #[test]
    fn compile_error_reports_once_and_runs_nothing() {
        let grid = geometry::grid_mesh(glam::Vec2::splat(2.0), 2);
        let before = crate::vex::parse_count();
        let out = run("@P.y += ;", &grid, false);
        let error = last_error().expect("compile error is reported");
        assert!(error.starts_with("line 1, column"), "{error}");
        assert_eq!(out.positions, grid.positions);
        assert_eq!(out.colors, grid.colors);
        assert_eq!(crate::vex::parse_count(), before + 1, "one parse, no runs");
    }

    #[test]
    fn runtime_error_leaves_only_the_failed_point_unchanged() {
        let grid = geometry::grid_mesh(glam::Vec2::splat(2.0), 2);
        let snippet = "\
@P.y += 1.0;
@Cd = { 0.2, 0.4, 0.6 };
if (@ptnum == 2) { float bad = 1.0 / 0.0; }";
        let values = cvex_values(snippet, false);
        let out = nodes::evaluate(NodeKind::Cvex, &[Some(&grid)], &values);
        let error = last_error().expect("runtime error is reported");
        assert!(error.starts_with("run 2:"), "{error}");
        assert!(error.contains("division by zero"), "{error}");
        assert_eq!(out.positions[2], grid.positions[2]);
        assert_eq!(out.colors[2], grid.colors[2]);
        assert!((out.positions[0].y - (grid.positions[0].y + 1.0)).abs() < 1e-5);
        assert!((out.colors[0] - glam::Vec3::new(0.2, 0.4, 0.6)).length() < 1e-5);
    }

    #[test]
    fn one_compiled_program_runs_many_times_without_parsing_again() {
        let program = crate::vex::CvexProgram::compile(
            "float cvex_once_probe = 0;\n@P += { cvex_once_probe, 0.25, 0.0 };",
        )
        .expect("compile");
        let parses = crate::vex::parse_count();
        let grid = geometry::grid_mesh(glam::Vec2::splat(2.0), 1);
        let sphere = geometry::sphere_mesh(0.5, 2);
        let first = program.run(&grid, false);
        let second = program.run(&sphere, false);
        assert!(first.error.is_none());
        assert!(second.error.is_none());
        assert_eq!(crate::vex::parse_count(), parses);
        assert!((first.geometry.positions[0].y - grid.positions[0].y - 0.25).abs() < 1e-5);
        assert!((second.geometry.positions[0].y - sphere.positions[0].y - 0.25).abs() < 1e-5);
    }

    #[test]
    fn cvex_parameters_and_surface_input_survive_scene_save_and_load() {
        let snippet = "@Cd = { @uv.x, @N.y, @up.z };\n@A = @A + 0.5;";
        let mut graph = Graph::new();
        let primary = graph.add_node(NodeKind::Grid, [0.0, 0.0]);
        let surface = graph.add_node_with(
            "surface".to_string(),
            NodeKind::Torus,
            nodes::defaults(NodeKind::Torus),
            Anim::default(),
            [0.0, 120.0],
        );
        let cvex = graph.add_node_with(
            "cvex".to_string(),
            NodeKind::Cvex,
            cvex_values(snippet, true),
            Anim::default(),
            [250.0, 40.0],
        );
        assert!(graph.connect(primary, cvex, 0));
        assert!(graph.connect(surface, cvex, 1));
        graph.set_display(Some(cvex));
        let expected_torus = geometry::torus_mesh(1.4, 0.45, 64, 24);
        let min_x = expected_torus
            .positions
            .iter()
            .map(|position| position.x)
            .fold(f32::INFINITY, f32::min);
        let max_x = expected_torus
            .positions
            .iter()
            .map(|position| position.x)
            .fold(f32::NEG_INFINITY, f32::max);
        let min_z = expected_torus
            .positions
            .iter()
            .map(|position| position.z)
            .fold(f32::INFINITY, f32::min);
        let max_z = expected_torus
            .positions
            .iter()
            .map(|position| position.z)
            .fold(f32::NEG_INFINITY, f32::max);
        let saved = graph
            .to_scene_json(&Playback::default())
            .expect("serialize scene");
        let (mut loaded, _) = Graph::from_scene_json(&saved).expect("load scene");
        let out = loaded.evaluate_node(cvex).expect("evaluate loaded CVEX");
        assert!(last_error().is_none(), "{:?}", last_error());
        assert_eq!(out.positions.len(), expected_torus.positions.len());
        let color = out.colors[0];
        let expected_uv = glam::Vec2::new(
            (expected_torus.positions[0].x - min_x) / (max_x - min_x),
            (expected_torus.positions[0].z - min_z) / (max_z - min_z),
        );
        assert!((color.x - expected_uv.x).abs() < 1e-4, "{color:?}");
        assert!(
            (color.y - expected_torus.normals[0].y).abs() < 1e-4,
            "{color:?}"
        );
        assert!(color.z.abs() < 1e-4, "@up starts as {{0, 1, 0}}: {color:?}");
        assert!((out.attributes.floats["A"][0] - 1.5).abs() < 1e-5);
        let loaded_node = loaded.node(cvex).expect("loaded node");
        assert_eq!(loaded_node.kind, NodeKind::Cvex);
        assert_eq!(loaded_node.params.string(0), snippet);
        assert_eq!(loaded_node.params.iv(1), 1);
    }

    fn fur_geometry() -> Geometry {
        let sphere = geometry::sphere_mesh(0.5, 5);
        crate::sop_labs::hair(&sphere, 4, 4, 0.5, 0.1, 0.02, 0.01, 1)
    }

    fn fur_values(
        snippet: &str,
        context: usize,
        entry: &str,
        group: &str,
        preserve: bool,
    ) -> nodes::Values {
        let mut values = nodes::defaults(NodeKind::CvexFur);
        values.0[0] = Value::Text(snippet.to_string());
        values.0[1] = Value::Enum(context);
        values.0[2] = Value::Text(entry.to_string());
        values.0[3] = Value::Text(group.to_string());
        values.0[4] = Value::Bool(preserve);
        values
    }

    fn curve_points(curves: &FurCurves, index: usize) -> &[usize] {
        &curves.curves[index].points
    }

    fn station_length(geometry: &Geometry, curve: &FurCurve) -> f32 {
        let mut length = 0.0;
        for pair in curve.stations.windows(2) {
            let a = station_center(geometry, &pair[0]);
            let b = station_center(geometry, &pair[1]);
            length += a.distance(b);
        }
        length
    }

    #[test]
    fn fur_cvex_bends_every_curve_with_a_sine_of_curveu() {
        let hair = fur_geometry();
        let curves = build_fur_curves(&hair);
        assert_eq!(curves.curves.len(), 4, "four guides");
        let snippet = "void cvex_begin() {\n    @P.x += sin(@curveu * 3.14159) * 0.2;\n    @probe_ncurves = @ncurves;\n    @probe_npoints = @npoints;\n}";
        let values = fur_values(snippet, 0, "cvex_begin", "", false);
        let out = nodes::evaluate(NodeKind::CvexFur, &[Some(&hair)], &values);
        assert!(last_error().is_none(), "{:?}", last_error());
        for (index, curve) in curves.curves.iter().enumerate() {
            let mut bent = false;
            for &point in &curve.points {
                let u = out.attributes.floats["curveu"][point];
                let expected = (u * std::f32::consts::PI).sin() * 0.2;
                let delta = out.positions[point].x - hair.positions[point].x;
                assert!(
                    (delta - expected).abs() < 1e-4,
                    "curve {index} point {point} at u {u}: {delta} vs {expected}"
                );
                if u > 0.4 && u < 0.6 {
                    bent = true;
                    assert!((delta - 0.2).abs() < 1e-3, "mid-curve bend {delta}");
                }
            }
            assert!(bent, "curve {index} has a mid point");
        }
        assert_eq!(out.attributes.floats["ncurves"][0], 4.0);
        assert_eq!(
            out.attributes.floats["npoints"][0],
            hair.point_count() as f32
        );
        assert_eq!(out.attributes.floats["probe_ncurves"][0], 4.0);
        assert_eq!(
            out.attributes.floats["probe_npoints"][0],
            hair.point_count() as f32
        );
    }

    #[test]
    fn fur_cvex_scales_one_curve_by_curveid() {
        let hair = fur_geometry();
        let curves = build_fur_curves(&hair);
        let snippet = "void cvex_begin() {\n    if (@curveid == 1.0) { @P *= 1.5; }\n}";
        let out = nodes::evaluate(
            NodeKind::CvexFur,
            &[Some(&hair)],
            &fur_values(snippet, 0, "cvex_begin", "", false),
        );
        assert!(last_error().is_none(), "{:?}", last_error());
        for (index, curve) in curves.curves.iter().enumerate() {
            for &point in &curve.points {
                let before = hair.positions[point];
                let after = out.positions[point];
                if index == 1 {
                    assert!((after - before * 1.5).length() < 1e-4, "curve 1 scales");
                    assert!((after - before).length() > 1e-3 || before.length() < 1e-4);
                } else {
                    assert!((after - before).length() < 1e-5, "curve {index} stays put");
                }
            }
        }
    }

    #[test]
    fn fur_cvex_furscale_shortens_a_curve() {
        let hair = fur_geometry();
        let curves = build_fur_curves(&hair);
        let before: Vec<f32> = curves
            .curves
            .iter()
            .map(|curve| station_length(&hair, curve))
            .collect();
        let out = nodes::evaluate(
            NodeKind::CvexFur,
            &[Some(&hair)],
            &fur_values(
                "void cvex_begin() { @furscale = 0.5; }",
                0,
                "cvex_begin",
                "",
                false,
            ),
        );
        assert!(last_error().is_none(), "{:?}", last_error());
        for (index, curve) in curves.curves.iter().enumerate() {
            let after = station_length(&out, curve);
            assert!(
                after < before[index] * 0.6 && after > before[index] * 0.4,
                "curve {index} should be about half length: {} -> {after}",
                before[index]
            );
            for &point in curve_points(&curves, index) {
                assert!((out.attributes.floats["furscale"][point] - 0.5).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn fur_cvex_reports_compile_error_with_line_number_and_does_not_crash() {
        let hair = fur_geometry();
        let snippet = "void cvex_begin() {\n    @P.y += ;\n}";
        let out = nodes::evaluate(
            NodeKind::CvexFur,
            &[Some(&hair)],
            &fur_values(snippet, 0, "cvex_begin", "", false),
        );
        let error = last_error().expect("compile error is reported");
        assert!(error.starts_with("line 2, column"), "{error}");
        assert_eq!(out.positions, hair.positions);
        assert_eq!(out.attributes.floats.get("furscale"), None);
    }

    #[test]
    fn fur_cvex_curve_run_writes_whole_curves_and_dispatches_named_entry_functions() {
        let hair = fur_geometry();
        let curves = build_fur_curves(&hair);
        let before_length = station_length(&hair, &curves.curves[1]);
        let snippet = "void fur_shader() {\n    if (@curvenum == 1.0) {\n        @P.y += 0.25;\n        @furscale = 0.5;\n    }\n    @probe_len = @curveLength;\n}";
        let out = nodes::evaluate(
            NodeKind::CvexFur,
            &[Some(&hair)],
            &fur_values(snippet, 1, "fur_shader", "", false),
        );
        assert!(last_error().is_none(), "{:?}", last_error());
        for (index, curve) in curves.curves.iter().enumerate() {
            for &point in &curve.points {
                let shift = out.positions[point] - hair.positions[point];
                if index == 1 {
                    assert!(
                        shift.length() > 1e-3,
                        "curve 1 points move and taper: {shift:?}"
                    );
                } else {
                    assert!(shift.length() < 1e-5, "curve {index} stays put");
                }
                let expected_len = curve.length;
                assert!((out.attributes.floats["probe_len"][point] - expected_len).abs() < 1e-4);
            }
        }
        let after_length = station_length(&out, &curves.curves[1]);
        assert!(
            after_length < before_length * 0.6,
            "curve run furscale shortens: {after_length} vs {before_length}"
        );
        let before_root = station_center(&hair, &curves.curves[1].stations[0]);
        let after_root = station_center(&out, &curves.curves[1].stations[0]);
        assert!(
            (after_root - before_root - Vec3::new(0.0, 0.25, 0.0)).length() < 1e-4,
            "curve 1 root moves up: {:?} -> {after_root:?}",
            before_root
        );
        assert_eq!(out.attributes.floats["ncurves"][0], 4.0);
        for entry in ["disp_shader", "surface_shader"] {
            let snippet = format!("void {entry}() {{ @P.y += 0.1; }}");
            let out = nodes::evaluate(
                NodeKind::CvexFur,
                &[Some(&hair)],
                &fur_values(&snippet, 0, entry, "", false),
            );
            assert!(last_error().is_none(), "{entry}: {:?}", last_error());
            assert!((out.positions[0].y - hair.positions[0].y - 0.1).abs() < 1e-4);
        }
    }

    #[test]
    fn fur_cvex_group_and_seed_filter_and_vary_freq() {
        let mut hair = fur_geometry();
        let curves = build_fur_curves(&hair);
        let first_curve = curves.curves[0].points.clone();
        let indices: Vec<u32> = first_curve.iter().map(|point| *point as u32).collect();
        hair.groups.points.insert("selected".to_string(), indices);
        let out = nodes::evaluate(
            NodeKind::CvexFur,
            &[Some(&hair)],
            &fur_values(
                "void cvex_begin() { @P.y += 0.2; }",
                0,
                "cvex_begin",
                "selected",
                false,
            ),
        );
        assert!(last_error().is_none(), "{:?}", last_error());
        for (index, curve) in curves.curves.iter().enumerate() {
            for &point in &curve.points {
                let delta = out.positions[point].y - hair.positions[point].y;
                if index == 0 {
                    assert!((delta - 0.2).abs() < 1e-4);
                } else {
                    assert!(delta.abs() < 1e-5);
                }
            }
        }
        assert!(
            out.attributes.floats["freq"][first_curve[0]]
                != out.attributes.floats["freq"][curves.curves[1].points[0]],
            "curves get different seeded frequencies"
        );
    }

    #[test]
    fn fur_cvex_node_parameters_survive_scene_save_and_load() {
        let mut graph = Graph::new();
        let sphere = graph.add_node(NodeKind::Sphere, [0.0, 0.0]);
        let hair = graph.add_node(NodeKind::Hair, [250.0, 0.0]);
        let fur = graph.add_node_with(
            "fur_cvex".to_string(),
            NodeKind::CvexFur,
            fur_values(
                "void cvex_begin() { @P.z += 0.1; @furscale = 0.8; }",
                1,
                "cvex_begin",
                "",
                false,
            ),
            Anim::default(),
            [500.0, 0.0],
        );
        assert!(graph.connect(sphere, hair, 0));
        assert!(graph.connect(hair, fur, 0));
        graph.set_display(Some(fur));
        let saved = graph
            .to_scene_json(&Playback::default())
            .expect("serialize fur scene");
        let (mut loaded, _) = Graph::from_scene_json(&saved).expect("load fur scene");
        let out = loaded.evaluate_node(fur).expect("evaluate loaded Fur CVEX");
        assert!(last_error().is_none(), "{:?}", last_error());
        let node = loaded.node(fur).expect("loaded fur node");
        assert_eq!(node.kind, NodeKind::CvexFur);
        assert_eq!(node.params.iv(1), 1);
        assert_eq!(node.params.string(2), "cvex_begin");
        assert!(!node.params.bv(4));
        assert!(out.attributes.floats.contains_key("furscale"));
        assert!(out.attributes.floats.contains_key("curveu"));
    }
}
