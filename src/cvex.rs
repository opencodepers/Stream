//! The CVEX runner node: compile one VEX snippet, then run it over the points
//! of an input geometry or over the points of a second surface input.
//!
//! The parser and interpreter are the same ones used by SOP, POP, DOP, CHOP
//! and COP nodes. A compile error runs nothing and returns the input unchanged.
//! A runtime error leaves just that run's point unchanged and continues.

use std::cell::RefCell;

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
}
