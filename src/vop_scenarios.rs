//! Scenario files for the VOP network. Every file in `tests/vop` is one graph
//! over one geometry, and the assertions below are the proof behind the rows.

use glam::Vec3;
use serde_json::Value as Json;

use crate::geometry::Geometry;
use crate::vop::{self, Class, Graph, Settings};

fn number(scenario: &Json, key: &str) -> f32 {
    scenario[key].as_f64().unwrap_or(0.0) as f32
}

fn integer(scenario: &Json, key: &str) -> i32 {
    scenario[key].as_f64().unwrap_or(0.0) as i32
}

fn operation(scenario: &Json) -> &str {
    scenario["op"].as_str().unwrap_or("")
}

/// The test geometry, always carrying a float `amount` attribute from 0 to 1 so
/// a graph can bind it.
fn geometry_for(scenario: &Json, shape: &str) -> Geometry {
    let size = number(scenario, "size").max(0.1);
    let divisions = integer(scenario, "divisions").clamp(1, 400) as u32;
    let mut geometry = match shape {
        "box" => crate::geometry::box_mesh(Vec3::splat(size), divisions),
        "sphere" => crate::geometry::sphere_mesh(size * 0.5, divisions),
        "point" => {
            let mut geometry = Geometry::new();
            geometry.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
            geometry
        }
        _ => crate::geometry::grid_mesh(glam::Vec2::splat(size), divisions),
    };
    let amount: Vec<f32> = geometry
        .positions
        .iter()
        .map(|position| (position.x / size + 0.5).clamp(0.0, 1.0))
        .collect();
    geometry
        .attributes
        .floats
        .insert("amount".to_string(), amount);
    geometry
}

fn settings(scenario: &Json) -> Settings {
    Settings {
        name: "vop".to_string(),
        bind: scenario["bind"].as_str().unwrap_or("amount").to_string(),
        class: if scenario["class"].as_str() == Some("primitive") {
            Class::Primitive
        } else {
            Class::Point
        },
    }
}

/// The four stop ramp, written out again here so the expected colour does not
/// come from the code under test.
fn hand_ramp(stops: &[f32], colours: &[Vec3], t: f32) -> Vec3 {
    let t = t.clamp(0.0, 1.0);
    if t <= stops[0] {
        return colours[0];
    }
    for index in 1..stops.len() {
        if t <= stops[index] {
            let span = (stops[index] - stops[index - 1]).max(1e-6);
            let weight = ((t - stops[index - 1]) / span).clamp(0.0, 1.0);
            return colours[index - 1].lerp(colours[index], weight);
        }
    }
    colours[colours.len() - 1]
}

fn ramp_stops(scenario: &Json) -> (Vec<f32>, Vec<Vec3>) {
    let stops: Vec<f32> = scenario["ramp"]["stops"]
        .as_array()
        .map(|values| {
            values
                .iter()
                .map(|value| value.as_f64().unwrap_or(0.0) as f32)
                .collect()
        })
        .unwrap_or_else(|| vec![0.0, 0.33, 0.66, 1.0]);
    let colours: Vec<Vec3> = scenario["ramp"]["colours"]
        .as_array()
        .map(|values| {
            values
                .iter()
                .map(|value| {
                    let parts = value.as_array().cloned().unwrap_or_default();
                    let part = |index: usize| {
                        parts.get(index).and_then(Json::as_f64).unwrap_or(0.0) as f32
                    };
                    Vec3::new(part(0), part(1), part(2))
                })
                .collect()
        })
        .unwrap_or_default();
    (stops, colours)
}

fn check_expect(name: &str, geometry: &Geometry, scenario: &Json) {
    let Some(expected) = scenario["expect"].as_object() else {
        return;
    };
    for (attribute, values) in expected {
        let values = values.as_array().cloned().unwrap_or_default();
        if attribute == "Cd" {
            for (index, value) in values.iter().enumerate() {
                let parts = value.as_array().cloned().unwrap_or_default();
                let part =
                    |slot: usize| parts.get(slot).and_then(Json::as_f64).unwrap_or(0.0) as f32;
                let wanted = Vec3::new(part(0), part(1), part(2));
                let got = geometry.colors.get(index).copied().unwrap_or(Vec3::NAN);
                assert!(
                    (got - wanted).length() < 1e-4,
                    "{name}: Cd[{index}] is {got:?}, expected {wanted:?}"
                );
            }
            continue;
        }
        if let Some(column) = geometry.attributes.floats.get(attribute) {
            for (index, value) in values.iter().enumerate() {
                let wanted = value.as_f64().unwrap_or(0.0) as f32;
                let got = column.get(index).copied().unwrap_or(f32::NAN);
                assert!(
                    (got - wanted).abs() < 1e-4,
                    "{name}: {attribute}[{index}] is {got}, expected {wanted}"
                );
            }
            continue;
        }
        if let Some(column) = geometry.attributes.vectors.get(attribute) {
            for (index, value) in values.iter().enumerate() {
                let parts = value.as_array().cloned().unwrap_or_default();
                let part =
                    |slot: usize| parts.get(slot).and_then(Json::as_f64).unwrap_or(0.0) as f32;
                let wanted = Vec3::new(part(0), part(1), part(2));
                let got = column.get(index).copied().unwrap_or(Vec3::NAN);
                assert!(
                    (got - wanted).length() < 1e-4,
                    "{name}: {attribute}[{index}] is {got:?}, expected {wanted:?}"
                );
            }
            continue;
        }
        panic!("{name}: no attribute called {attribute}");
    }
}

fn scenario_files() -> Vec<(String, Json)> {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vop");
    let mut files: Vec<(String, Json)> = std::fs::read_dir(&directory)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| {
                    entry
                        .path()
                        .extension()
                        .is_some_and(|extension| extension == "json")
                })
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().to_string();
                    let text = std::fs::read_to_string(entry.path()).ok()?;
                    let scenario: Json = serde_json::from_str(&text)
                        .unwrap_or_else(|error| panic!("{name} is not valid JSON: {error}"));
                    Some((name, scenario))
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

#[test]
fn every_vop_scenario_file_passes() {
    let files = scenario_files();
    assert!(files.len() >= 8, "only {} VOP scenarios found", files.len());
    for (name, scenario) in files {
        let graph: Graph = serde_json::from_value(scenario["graph"].clone())
            .unwrap_or_else(|error| panic!("{name}: the graph is not valid: {error}"));
        let settings = settings(&scenario);
        let shapes: Vec<String> = scenario["shapes"]
            .as_array()
            .map(|values| {
                values
                    .iter()
                    .filter_map(|value| value.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_else(|| vec![scenario["shape"].as_str().unwrap_or("grid").to_string()]);

        match operation(&scenario) {
            "graph" => {
                for shape in &shapes {
                    let geometry = geometry_for(&scenario, shape);
                    let (out, report) = vop::run(&graph, &geometry, &settings)
                        .unwrap_or_else(|error| panic!("{name}: {error}"));
                    assert!(report.steps >= graph.nodes.len(), "{name}: every node ran");
                    assert!(report.milliseconds >= 0.0, "{name}");
                    check_expect(&name, &out, &scenario);
                }
            }
            "noise_ramp" => {
                let geometry = geometry_for(&scenario, "grid");
                let (out, report) = vop::run(&graph, &geometry, &settings)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                assert_eq!(report.outputs.len(), 2, "{name}: two outputs");
                let noise = out
                    .attributes
                    .floats
                    .get("noise")
                    .unwrap_or_else(|| panic!("{name}: no noise column"));
                assert_eq!(noise.len(), geometry.point_count(), "{name}");
                let (stops, colours) = ramp_stops(&scenario);
                assert_eq!(out.colors.len(), geometry.point_count(), "{name}: Cd");
                for (index, (t, colour)) in noise.iter().zip(&out.colors).enumerate() {
                    let wanted = hand_ramp(&stops, &colours, *t);
                    assert!(
                        (*colour - wanted).length() < 1e-4,
                        "{name}: point {index} has colour {colour:?}, the hand ramp of {t} is {wanted:?}"
                    );
                    assert!(
                        colour.is_finite() && colour.cmpge(Vec3::splat(-1e-4)).all(),
                        "{name}: point {index} has colour {colour:?}"
                    );
                }
                // A graded colour: many different values across the grid.
                let mut distinct = Vec::new();
                for colour in &out.colors {
                    let key = (colour.x, colour.y, colour.z);
                    if !distinct.contains(&key) {
                        distinct.push(key);
                    }
                }
                assert!(
                    distinct.len() > 20,
                    "{name}: the ramp gave {} distinct colours",
                    distinct.len()
                );
            }
            "binding" => {
                let mut seen_high = false;
                for shape in &shapes {
                    let geometry = geometry_for(&scenario, shape);
                    let amount = geometry.attributes.floats["amount"].clone();
                    let (out, _) = vop::run(&graph, &geometry, &settings)
                        .unwrap_or_else(|error| panic!("{name} on {shape}: {error}"));
                    let twice = out
                        .attributes
                        .floats
                        .get("twice")
                        .unwrap_or_else(|| panic!("{name}: no twice column"));
                    assert_eq!(twice.len(), amount.len(), "{name} on {shape}");
                    for (index, (got, source)) in twice.iter().zip(&amount).enumerate() {
                        assert!(
                            (got - source * 2.0).abs() < 1e-5,
                            "{name} on {shape}: twice[{index}] is {got}, 2 x {source} was expected"
                        );
                        if *got > 1.5 {
                            seen_high = true;
                        }
                    }
                }
                assert!(seen_high, "{name}: the bound attribute never reached 1");
            }
            "primitive" => {
                let geometry = geometry_for(&scenario, "box");
                let (out, report) = vop::run(&graph, &geometry, &settings)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                assert_eq!(report.class, Class::Primitive, "{name}");
                assert_eq!(report.prims, geometry.tri_count(), "{name}");
                let column = out
                    .prim_attributes
                    .floats
                    .get("face")
                    .unwrap_or_else(|| panic!("{name}: no face attribute on the primitives"));
                assert_eq!(
                    column.len(),
                    geometry.tri_count(),
                    "{name}: one value per primitive"
                );
                assert!(
                    column.iter().all(|value| (*value - 1.0).abs() < 1e-6),
                    "{name}: every primitive carries 1"
                );
                assert!(
                    !out.attributes.floats.contains_key("face"),
                    "{name}: a primitive output must not land on the points"
                );
            }
            "cycle" => {
                let geometry = geometry_for(&scenario, "grid");
                let error = vop::run(&graph, &geometry, &settings)
                    .err()
                    .unwrap_or_else(|| panic!("{name}: a loop must not cook"));
                assert!(error.contains("loop"), "{name}: error was {error}");
            }
            "unknown" => {
                let mut broken = scenario["graph"].clone();
                if let Some(nodes) = broken["nodes"].as_array_mut() {
                    if let Some(node) = nodes.first_mut() {
                        node["kind"] = Json::String("Wrangle".to_string());
                    }
                }
                let text = serde_json::to_string(&broken).expect("graph text");
                let error = Graph::parse(&text)
                    .err()
                    .unwrap_or_else(|| panic!("{name}: an unknown node must not parse"));
                assert!(
                    error.contains("Wrangle"),
                    "{name}: the error must name the node, got {error}"
                );
            }
            other => panic!("{name}: unknown op {other}"),
        }
    }
}
