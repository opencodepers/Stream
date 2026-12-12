//! File-driven cases for the simulation rows. Each JSON file in `tests/sim`
//! is one case with its parameters and the value to check.

use glam::Vec3;
use serde_json::Value as Json;

use crate::geometry::Geometry;
use crate::nodes::{Value, Values};

fn float(scenario: &Json, key: &str) -> f32 {
    scenario[key].as_f64().unwrap_or(0.0) as f32
}

fn integer(scenario: &Json, key: &str) -> i32 {
    scenario[key].as_i64().unwrap_or(0) as i32
}

fn ripple_params(scenario: &Json, damping: f32) -> Values {
    Values(vec![
        Value::Float(float(scenario, "time")),
        Value::Int(integer(scenario, "resolution")),
        Value::Float(float(scenario, "size")),
        Value::Float(float(scenario, "speed")),
        Value::Float(damping),
        Value::Float(float(scenario, "source_radius")),
        Value::Float(float(scenario, "amplitude")),
        Value::Bool(false),
    ])
}

fn line() -> Geometry {
    let mut geometry = Geometry::new();
    geometry.add_point(Vec3::new(-1.0, 2.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
    geometry.add_point(Vec3::new(1.0, 2.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
    geometry
}

fn scratch(prefix: &str) -> std::path::PathBuf {
    let path =
        std::env::temp_dir().join(format!("stream-scenario-{prefix}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    path
}

#[test]
fn simulation_scenarios_in_files() {
    let directory = std::path::Path::new("tests/sim");
    let mut files: Vec<_> = std::fs::read_dir(directory)
        .expect("tests/sim exists")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    assert!(files.len() >= 7, "keep one file per simulation case");

    for path in files {
        let text = std::fs::read_to_string(&path).expect("read scenario");
        let scenario: Json = serde_json::from_str(&text).expect("scenario JSON");
        let op = scenario["op"].as_str().expect("op");
        match op {
            "ripple_wave" => {
                let out = crate::sim::ripple(
                    None,
                    &ripple_params(&scenario, float(&scenario, "damping")),
                );
                let resolution = integer(&scenario, "resolution") as usize;
                assert_eq!(out.point_count(), resolution * resolution, "{path:?}");
                assert_eq!(
                    out.tri_count(),
                    (resolution - 1) * (resolution - 1) * 2,
                    "{path:?}"
                );
                let heights = &out.attributes.floats["ripple"];
                let centre = resolution / 2 * resolution + resolution / 2;
                assert!(
                    heights[centre] > float(&scenario, "min_centre_height"),
                    "{path:?} centre {}",
                    heights[centre]
                );
                assert!(
                    heights.iter().filter(|height| height.abs() > 1e-4).count() > 8,
                    "{path:?} the wave did not spread"
                );
                assert_eq!(out.positions[0].y, 0.0, "{path:?} fixed edge");
            }
            "ripple_damping" => {
                let energy = |geometry: &Geometry| {
                    geometry.attributes.floats["wave_velocity"]
                        .iter()
                        .map(|value| value * value)
                        .sum::<f32>()
                };
                let live = crate::sim::ripple(
                    None,
                    &ripple_params(&scenario, float(&scenario, "live_damping")),
                );
                let damped = crate::sim::ripple(
                    None,
                    &ripple_params(&scenario, float(&scenario, "damped_damping")),
                );
                assert!(energy(&damped) < energy(&live), "{path:?}");
                assert!(energy(&damped) > 0.0, "{path:?}");
            }
            "wire_collider" => {
                let center = Vec3::new(
                    scenario["center"][0].as_f64().unwrap_or(0.0) as f32,
                    scenario["center"][1].as_f64().unwrap_or(0.0) as f32,
                    scenario["center"][2].as_f64().unwrap_or(0.0) as f32,
                );
                let out = crate::sop_labs::wire(
                    &line(),
                    float(&scenario, "time"),
                    integer(&scenario, "segments") as u32,
                    float(&scenario, "gravity"),
                    float(&scenario, "stiffness"),
                    integer(&scenario, "iterations") as u32,
                    false,
                    false,
                    float(&scenario, "elasticity"),
                    0.0,
                    float(&scenario, "radius"),
                    center,
                    &[],
                );
                for point in &out.positions {
                    assert!(
                        (*point - center).length() >= float(&scenario, "radius") - 1e-3,
                        "{path:?} point {point:?} inside the collider"
                    );
                }
            }
            "wire_plasticity" => {
                let out = crate::sop_labs::wire(
                    &line(),
                    float(&scenario, "time"),
                    integer(&scenario, "segments") as u32,
                    float(&scenario, "gravity"),
                    float(&scenario, "stiffness"),
                    integer(&scenario, "iterations") as u32,
                    true,
                    true,
                    float(&scenario, "elasticity"),
                    float(&scenario, "plasticity"),
                    0.0,
                    Vec3::ZERO,
                    &[],
                );
                assert!(
                    out.attributes.floats["wire_rest"]
                        .iter()
                        .any(|rest| *rest > float(&scenario, "min_rest")),
                    "{path:?} rest lengths did not grow: {:?}",
                    out.attributes.floats["wire_rest"]
                );
            }
            "cache_roundtrip" => {
                let directory = scratch("cache");
                let mut geometry = Geometry::new();
                geometry.add_point(Vec3::new(1.0, 2.0, 3.0), Vec3::Y, Vec3::ONE, 1.0);
                crate::cache::file_cache(
                    &geometry,
                    directory.to_str().unwrap(),
                    integer(&scenario, "frame"),
                    integer(&scenario, "retime"),
                    true,
                )
                .expect("write cache");
                geometry.positions[0] = Vec3::ZERO;
                let cached = crate::cache::file_cache(
                    &geometry,
                    directory.to_str().unwrap(),
                    integer(&scenario, "frame"),
                    integer(&scenario, "retime"),
                    false,
                )
                .expect("read cache");
                assert_eq!(cached.positions[0], Vec3::new(1.0, 2.0, 3.0), "{path:?}");
                let _ = std::fs::remove_dir_all(&directory);
            }
            "cache_retime" => {
                let directory = scratch("retime");
                let mut geometry = Geometry::new();
                geometry.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
                crate::cache::file_cache(
                    &geometry,
                    directory.to_str().unwrap(),
                    integer(&scenario, "frame"),
                    0,
                    true,
                )
                .expect("frame A");
                geometry.positions[0] = Vec3::X;
                crate::cache::file_cache(
                    &geometry,
                    directory.to_str().unwrap(),
                    integer(&scenario, "frame") + integer(&scenario, "offset"),
                    0,
                    true,
                )
                .expect("frame B");
                let cached = crate::cache::file_cache(
                    &geometry,
                    directory.to_str().unwrap(),
                    integer(&scenario, "frame"),
                    integer(&scenario, "offset"),
                    false,
                )
                .expect("retimed frame");
                assert_eq!(cached.positions[0], Vec3::X, "{path:?}");
                let _ = std::fs::remove_dir_all(&directory);
            }
            "cache_missing" => {
                let directory = scratch("missing");
                let error = crate::cache::file_cache(
                    &Geometry::new(),
                    directory.to_str().unwrap(),
                    integer(&scenario, "frame"),
                    0,
                    false,
                )
                .expect_err("missing cache");
                assert!(
                    error.contains(&format!("sim.{:04}.sim", integer(&scenario, "frame"))),
                    "{path:?}: {error}"
                );
                assert!(error.contains("Write"), "{path:?}: {error}");
            }
            other => panic!("{path:?} has unknown op {other}"),
        }
    }
}
