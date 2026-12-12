//! Scenario files for the material model. Every file in `tests/mat` is one
//! graph, one frame or one stage, and the assertions below are the proof behind
//! the rows.
//!
//! The numbers in the files are hand numbers, written from the shading maths
//! rather than read back from the code: a diffuse surface facing a unit light
//! gives its base colour, a light sixty degrees off gives half of it, and the
//! middle of a mix of black and white is 0.5.

use glam::{Vec2, Vec3};
use serde_json::Value as Json;

use crate::lop::{AttrValue, Stage};
use crate::matrender::{self, Camera, Mesh};
use crate::shader::{self, Graph, Light, Shaded, Surface, SurfaceShader};

fn number(scenario: &Json, key: &str, fallback: f32) -> f32 {
    scenario[key]
        .as_f64()
        .map(|value| value as f32)
        .unwrap_or(fallback)
}

fn operation(scenario: &Json) -> &str {
    scenario["op"].as_str().unwrap_or("")
}

fn vector_of(json: &Json, fallback: Vec3) -> Vec3 {
    let Some(values) = json.as_array() else {
        return fallback;
    };
    Vec3::new(
        values
            .first()
            .and_then(Json::as_f64)
            .unwrap_or(fallback.x as f64) as f32,
        values
            .get(1)
            .and_then(Json::as_f64)
            .unwrap_or(fallback.y as f64) as f32,
        values
            .get(2)
            .and_then(Json::as_f64)
            .unwrap_or(fallback.z as f64) as f32,
    )
}

fn graph_of(scenario: &Json, key: &str) -> Graph {
    serde_json::from_value(scenario[key].clone())
        .unwrap_or_else(|error| panic!("`{key}` is not a valid graph: {error}"))
}

/// The material a scenario names: a graph, or one Principled surface given by
/// `base_color`, `roughness`, `metallic` and `specular`.
fn material_of(scenario: &Json) -> SurfaceShader {
    if scenario["graph"].is_object() {
        return SurfaceShader::compile(&graph_of(scenario, "graph"))
            .unwrap_or_else(|error| panic!("the material does not compile: {error}"));
    }
    let color = vector_of(&scenario["base_color"], Vec3::splat(0.5));
    SurfaceShader::compile(&shader::principled_graph(
        color,
        number(scenario, "roughness", 1.0),
        number(scenario, "metallic", 0.0),
        number(scenario, "specular", 1.0),
    ))
    .expect("a plain surface compiles")
}

/// The surface a scenario shades at.
fn surface_of(scenario: &Json) -> Surface {
    let surface = &scenario["surface"];
    let position = vector_of(&surface["position"], Vec3::ZERO);
    let normal = vector_of(&surface["normal"], Vec3::Y).normalize_or(Vec3::Y);
    let view = vector_of(&surface["view"], normal).normalize_or(Vec3::Y);
    let uv = surface["uv"]
        .as_array()
        .map(|values| {
            Vec2::new(
                values.first().and_then(Json::as_f64).unwrap_or(0.0) as f32,
                values.get(1).and_then(Json::as_f64).unwrap_or(0.0) as f32,
            )
        })
        .unwrap_or(Vec2::ZERO);
    Surface::facing(position, normal, view, uv)
}

fn lights_of(scenario: &Json) -> Vec<Light> {
    let Some(lights) = scenario["lights"].as_array() else {
        return Vec::new();
    };
    lights
        .iter()
        .map(|light| {
            Light::new(
                vector_of(&light["direction"], Vec3::Y),
                vector_of(&light["color"], Vec3::ONE),
                light["intensity"].as_f64().unwrap_or(1.0) as f32,
            )
        })
        .collect()
}

fn camera_of(scenario: &Json) -> Camera {
    let camera = &scenario["camera"];
    Camera {
        eye: vector_of(&camera["eye"], Vec3::new(0.0, 0.0, 2.0)),
        target: vector_of(&camera["target"], Vec3::ZERO),
        up: vector_of(&camera["up"], Vec3::Y),
        fov_y: number(camera, "fov", 90.0).to_radians(),
    }
}

fn size_of(scenario: &Json) -> (u32, u32) {
    let size = scenario["size"].as_array().cloned().unwrap_or_default();
    (
        size.first().and_then(Json::as_u64).unwrap_or(16) as u32,
        size.get(1).and_then(Json::as_u64).unwrap_or(16) as u32,
    )
}

/// Check the pixels a render scenario names.
fn check_pixels(name: &str, frame: &matrender::Frame, scenario: &Json) {
    let Some(pixels) = scenario["pixels"].as_array() else {
        return;
    };
    let tolerance = number(scenario, "tolerance", 1e-4);
    for pixel in pixels {
        let x = pixel["x"].as_u64().unwrap_or(0) as u32;
        let y = pixel["y"].as_u64().unwrap_or(0) as u32;
        if let Some(wanted) = pixel.get("rgb").filter(|value| value.is_array()) {
            let wanted = vector_of(wanted, Vec3::ZERO);
            let got = frame.at(x, y);
            assert!(
                (got - wanted).abs().max_element() <= tolerance,
                "{name}: pixel {x},{y} is {got:?}, expected {wanted:?}"
            );
        }
        if let Some(channel) = pixel["byte"].as_u64() {
            let channel = channel as usize;
            let got = frame.byte(x, y, channel);
            let wanted = pixel["wanted_byte"]
                .as_u64()
                .unwrap_or_else(|| panic!("{name}: a byte check needs `wanted_byte`"))
                as u8;
            assert_eq!(got, wanted, "{name}: pixel {x},{y} byte {channel}");
        }
        if let Some(bytes) = pixel["bytes"].as_array() {
            for (channel, wanted) in bytes.iter().enumerate() {
                let wanted = wanted.as_u64().unwrap_or(0) as u8;
                assert_eq!(
                    frame.byte(x, y, channel),
                    wanted,
                    "{name}: pixel {x},{y} channel {channel}"
                );
            }
        }
    }
    if let Some(mean) = scenario["mean"].as_f64() {
        let total: f32 = frame.values.iter().map(|value| value.x).sum();
        let average = total / frame.values.len().max(1) as f32;
        assert!(
            (average - mean as f32).abs() <= tolerance,
            "{name}: the frame averages {average}, expected {mean}"
        );
    }
}

/// Check the numbers a `shade` scenario expects of the material's answer.
fn check_shaded(name: &str, shaded: &Shaded, scenario: &Json) {
    let Some(wanted) = scenario["shaded"].as_object() else {
        return;
    };
    let tolerance = number(scenario, "tolerance", 1e-5);
    for (field, value) in wanted {
        let got = match field.as_str() {
            "base_color" => shaded.base_color,
            "emission" => shaded.emission,
            "normal" => shaded.normal,
            "roughness" => Vec3::splat(shaded.roughness),
            "metallic" => Vec3::splat(shaded.metallic),
            "specular" => Vec3::splat(shaded.specular),
            "opacity" => Vec3::splat(shaded.opacity),
            other => panic!("{name}: `{other}` is not a shaded field"),
        };
        let expected = if value.is_array() {
            vector_of(value, Vec3::ZERO)
        } else {
            Vec3::splat(value.as_f64().unwrap_or(0.0) as f32)
        };
        assert!(
            (got - expected).abs().max_element() <= tolerance,
            "{name}: {field} is {got:?}, expected {expected:?}"
        );
    }
}

/// One `shade` scenario: the graph's answer at a point, and the colour two
/// lights make of it.
fn shade_check(name: &str, scenario: &Json) {
    let material = material_of(scenario);
    let surface = surface_of(scenario);
    let shaded = material.eval(&surface);
    check_shaded(name, &shaded, scenario);
    if let Some(wanted) = scenario["color"]
        .as_array()
        .filter(|value| value.len() >= 3)
    {
        let wanted = vector_of(&Json::Array(wanted.clone()), Vec3::ZERO);
        let color = shader::shade(
            &shaded,
            &surface,
            &lights_of(scenario),
            vector_of(&scenario["ambient"], Vec3::ZERO),
        );
        assert!(
            (color - wanted).abs().max_element() <= number(scenario, "tolerance", 1e-4),
            "{name}: the colour is {color:?}, expected {wanted:?}"
        );
    }
}

/// One `value` scenario: single node answers, read on their own. A case may
/// give its own surface, which is how a Fresnel or a checker is read at two
/// places.
fn value_check(name: &str, scenario: &Json) {
    let material = material_of(scenario);
    let default_surface = surface_of(scenario);
    let tolerance = number(scenario, "tolerance", 1e-5);
    let mut cases: Vec<Json> = match scenario["cases"].as_array() {
        Some(cases) => cases.clone(),
        None => vec![scenario.clone()],
    };
    for case in cases.drain(..) {
        let surface = if case["surface"].is_object() {
            let mut own = case.clone();
            own["surface"] = case["surface"].clone();
            surface_of(&own)
        } else {
            default_surface
        };
        let id = case["node"].as_u64().unwrap_or(0) as u32;
        let value = material
            .value_at(id, &surface)
            .unwrap_or_else(|| panic!("{name}: node {id} gives no value"));
        if let Some(wanted) = case["float"].as_f64() {
            assert!(
                (value.as_float() - wanted as f32).abs() <= tolerance,
                "{name}: node {id} is {}, expected {wanted}",
                value.as_float()
            );
        }
        if let Some(wanted) = case["vector"].as_array().filter(|value| value.len() >= 3) {
            let wanted = vector_of(&Json::Array(wanted.clone()), Vec3::ZERO);
            assert!(
                (value.as_vector() - wanted).abs().max_element() <= tolerance,
                "{name}: node {id} is {:?}, expected {wanted:?}",
                value.as_vector()
            );
        }
    }
}

/// One `specular` scenario: the GGX lobe at several angles, and the ratios
/// between them, which is how a sharp highlight is told from a broad one.
fn specular_check(name: &str, scenario: &Json) {
    let normal = vector_of(&scenario["normal"], Vec3::Y).normalize_or(Vec3::Y);
    let view = vector_of(&scenario["view"], normal).normalize_or(normal);
    let f0 = Vec3::splat(number(scenario, "f0", 0.9));
    let Some(cases) = scenario["cases"].as_array() else {
        panic!("{name}: a specular scenario needs cases");
    };
    let mut values = Vec::new();
    for case in cases {
        let roughness = number(case, "roughness", 0.5);
        let light = vector_of(&case["light"], normal).normalize_or(normal);
        let value = shader::specular(normal, view, light, f0, roughness).x;
        assert!(value.is_finite(), "{name}: the lobe is not finite");
        assert!(value >= 0.0, "{name}: the lobe is negative");
        if let Some(wanted) = case["wanted"].as_f64() {
            assert!(
                (value - wanted as f32).abs() <= number(case, "tolerance", 1e-4),
                "{name}: roughness {roughness} gives {value}, expected {wanted}"
            );
        }
        values.push(value);
    }
    for ratio in scenario["ratios"].as_array().cloned().unwrap_or_default() {
        let a = ratio["a"].as_u64().unwrap_or(0) as usize;
        let b = ratio["b"].as_u64().unwrap_or(1) as usize;
        let got = values[a] / values[b].max(1e-9);
        if let Some(max) = ratio["max"].as_f64() {
            assert!(
                got <= max as f32,
                "{name}: case {a} over case {b} is {got}, expected at most {max}"
            );
        }
        if let Some(min) = ratio["min"].as_f64() {
            assert!(
                got >= min as f32,
                "{name}: case {a} over case {b} is {got}, expected at least {min}"
            );
        }
    }
}

/// One `render` scenario: a quad or a grid of triangles, one material.
fn render_check(name: &str, scenario: &Json) {
    let material = material_of(scenario);
    let (width, height) = size_of(scenario);
    let mesh = if scenario["grid"].is_object() {
        matrender::grid_mesh(
            scenario["grid"]["columns"].as_u64().unwrap_or(20) as u32,
            scenario["grid"]["rows"].as_u64().unwrap_or(12) as u32,
            scenario["grid"]["half_width"].as_f64().unwrap_or(2.0) as f32,
            scenario["grid"]["half_height"].as_f64().unwrap_or(1.0) as f32,
            material,
        )
    } else {
        matrender::quad(number(scenario, "half", 2.0), material)
    };
    let (frame, stats) = matrender::render(
        &[mesh],
        &camera_of(scenario),
        &lights_of(scenario),
        vector_of(&scenario["ambient"], Vec3::ZERO),
        width,
        height,
    );
    assert_eq!(stats.width, width, "{name}: the width");
    assert_eq!(stats.height, height, "{name}: the height");
    if let Some(triangles) = scenario["triangles"].as_u64() {
        assert_eq!(
            stats.triangles as u64, triangles,
            "{name}: the triangle count"
        );
    }
    check_pixels(name, &frame, scenario);
}

/// One attribute compared with the value a scenario expects.
fn check_attribute(
    name: &str,
    path: &str,
    attribute: &str,
    got: Option<&AttrValue>,
    wanted: &Json,
) {
    let Some(got) = got else {
        panic!("{name}: {path} has no {attribute}");
    };
    match wanted {
        Json::Number(number) => {
            let wanted = number.as_f64().unwrap_or(0.0) as f32;
            let value = match got {
                AttrValue::Float(value) => *value,
                AttrValue::Double(value) => *value as f32,
                AttrValue::Int(value) => *value as f32,
                other => panic!("{name}: {path} {attribute} is {other:?}, not a number"),
            };
            assert!(
                (value - wanted).abs() < 1e-5,
                "{name}: {path} {attribute} is {value}, expected {wanted}"
            );
        }
        Json::String(wanted) => {
            let value = match got {
                AttrValue::Token(value) | AttrValue::Text(value) => value.clone(),
                other => panic!("{name}: {path} {attribute} is {other:?}, not text"),
            };
            assert_eq!(&value, wanted, "{name}: {path} {attribute}");
        }
        Json::Array(wanted) => {
            // Numbers are a colour, strings are the targets of a relationship.
            if wanted.iter().all(Json::is_number) {
                let wanted = vector_of(&Json::Array(wanted.clone()), Vec3::ZERO);
                let value = match got {
                    AttrValue::Color3f(r, g, b) | AttrValue::Float3(r, g, b) => {
                        Vec3::new(*r, *g, *b)
                    }
                    other => panic!("{name}: {path} {attribute} is {other:?}, not a colour"),
                };
                assert!(
                    (value - wanted).abs().max_element() < 1e-5,
                    "{name}: {path} {attribute} is {value:?}, expected {wanted:?}"
                );
                return;
            }
            let wanted: Vec<String> = wanted
                .iter()
                .filter_map(Json::as_str)
                .map(str::to_string)
                .collect();
            let value = match got {
                AttrValue::Rel(targets) => targets.clone(),
                other => panic!("{name}: {path} {attribute} is {other:?}, not a relationship"),
            };
            assert_eq!(value, wanted, "{name}: {path} {attribute}");
        }
        other => panic!("{name}: {other:?} is not an attribute value"),
    }
}

/// Cook a LOP graph from the scenario, then shade the stage it makes.
fn stage_check(name: &str, scenario: &Json) {
    let lop_graph: crate::lop::Graph = serde_json::from_value(scenario["lop_graph"].clone())
        .unwrap_or_else(|error| panic!("{name}: the LOP graph is not valid: {error}"));
    let stage: Stage = crate::lop::eval_graph(&lop_graph, None)
        .unwrap_or_else(|error| panic!("{name}: the LOP graph did not cook: {error}"));
    let composed = stage.compose();

    // The stage says which prim names which material.
    if let Some(bindings) = scenario["bindings"].as_object() {
        for (path, want) in bindings {
            let prim = composed
                .get(path)
                .unwrap_or_else(|| panic!("{name}: no prim at {path}"));
            let got = match prim.attributes.get("material:binding") {
                Some(AttrValue::Rel(targets)) => targets.first().cloned(),
                _ => None,
            };
            let wanted = want.as_str().map(str::to_string);
            assert_eq!(got, wanted, "{name}: the binding on {path}");
        }
    }
    // The material prim has a shader prim, an output and its inputs.
    if let Some(materials) = scenario["attributes"].as_object() {
        for (path, attributes) in materials {
            let prim = composed
                .get(path)
                .unwrap_or_else(|| panic!("{name}: no prim at {path}"));
            for (attribute, want) in attributes.as_object().cloned().unwrap_or_default() {
                check_attribute(
                    name,
                    path,
                    &attribute,
                    prim.attributes.get(&attribute),
                    &want,
                );
            }
        }
    }
    // The same material prim is what the renderer finds.
    let found = matrender::materials_of(&stage);
    if let Some(wanted) = scenario["materials"].as_u64() {
        assert_eq!(found.len() as u64, wanted, "{name}: the material count");
    }
    if let Some(names) = scenario["material_paths"].as_array() {
        let mut got: Vec<&str> = found.iter().map(|(path, _)| path.as_str()).collect();
        got.sort_unstable();
        let mut wanted: Vec<&str> = names.iter().filter_map(Json::as_str).collect();
        wanted.sort_unstable();
        assert_eq!(got, wanted, "{name}: the material paths");
    }

    let default = match scenario["default"]
        .as_array()
        .filter(|value| value.len() >= 3)
    {
        Some(color) => SurfaceShader::fixed(Shaded::diffuse(vector_of(
            &Json::Array(color.clone()),
            Vec3::splat(0.5),
        ))),
        None => SurfaceShader::fixed(Shaded::diffuse(Vec3::new(0.5, 0.5, 0.5))),
    };
    let (meshes, stats) = matrender::scene_from_stage(&stage, &default);
    if let Some(shaded) = scenario["shaded_prims"].as_u64() {
        assert_eq!(stats.shaded as u64, shaded, "{name}: the shaded prim count");
    }
    if let Some(triangles) = scenario["stage_triangles"].as_u64() {
        assert_eq!(
            stats.triangles as u64, triangles,
            "{name}: the triangle count"
        );
    }
    if let Some(skipped) = scenario["skipped"].as_array() {
        let wanted: Vec<String> = skipped
            .iter()
            .filter_map(Json::as_str)
            .map(str::to_string)
            .collect();
        assert_eq!(stats.skipped, wanted, "{name}: the unshaded prims");
    }
    let (width, height) = size_of(scenario);
    let (frame, render_stats) = matrender::render(
        &meshes,
        &camera_of(scenario),
        &lights_of(scenario),
        vector_of(&scenario["ambient"], Vec3::ZERO),
        width,
        height,
    );
    assert_eq!(
        render_stats.triangles as u64, stats.triangles as u64,
        "{name}: the render saw every triangle"
    );
    check_pixels(name, &frame, scenario);
}

/// Every file in `tests/mat`, each one a proof.
#[test]
fn every_mat_scenario_file_passes() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mat");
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
    assert!(
        files.len() >= 12,
        "only {} material scenarios found",
        files.len()
    );

    for (name, scenario) in files {
        match operation(&scenario) {
            "shade" => shade_check(&name, &scenario),
            "value" => value_check(&name, &scenario),
            "specular" => specular_check(&name, &scenario),
            "render" => render_check(&name, &scenario),
            "stage" => stage_check(&name, &scenario),
            "cycle" => {
                let graph = graph_of(&scenario, "graph");
                let error = SurfaceShader::compile(&graph)
                    .err()
                    .unwrap_or_else(|| panic!("{name}: a loop must not compile"));
                assert!(error.contains("loop"), "{name}: error was {error}");
            }
            "bad_output" => {
                let graph = graph_of(&scenario, "graph");
                let error = SurfaceShader::compile(&graph)
                    .err()
                    .unwrap_or_else(|| panic!("{name}: an Output on a Constant must not compile"));
                assert!(
                    error.contains("Principled"),
                    "{name}: the error must name what is missing, got {error}"
                );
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

/// Every shading node does real work: a graph of the node into a Principled
/// surface compiles and answers finite numbers.
#[test]
fn every_shading_node_is_finite() {
    let surface = Surface::facing(
        Vec3::new(0.3, 0.4, 0.5),
        Vec3::Y,
        Vec3::Y,
        Vec2::new(0.3, 0.6),
    );
    for kind in shader::ShaderKind::ALL {
        if kind == shader::ShaderKind::Output {
            continue;
        }
        let mut nodes = vec![shader::ShaderNode {
            id: 1,
            kind: "Constant".to_string(),
            name: String::new(),
            inputs: vec![],
            values: vec![0.5, 0.25, 0.75],
        }];
        let inputs = if kind.input_names().is_empty() {
            vec![]
        } else {
            vec![Some(1); kind.input_names().len()]
        };
        nodes.push(shader::ShaderNode {
            id: 2,
            kind: kind.name().to_string(),
            name: String::new(),
            inputs,
            values: kind.defaults(),
        });
        nodes.push(shader::ShaderNode {
            id: 3,
            kind: "Principled".to_string(),
            name: String::new(),
            inputs: vec![Some(2), None, None, None, None, None, None],
            values: shader::ShaderKind::Principled.defaults(),
        });
        nodes.push(shader::ShaderNode {
            id: 4,
            kind: "Output".to_string(),
            name: String::new(),
            inputs: vec![Some(3)],
            values: vec![],
        });
        let graph = Graph {
            nodes,
            output: Some(4),
        };
        let material = SurfaceShader::compile(&graph).unwrap_or_else(|error| {
            panic!("{}: {error}", kind.name());
        });
        let shaded = material.eval(&surface);
        for value in [
            shaded.base_color,
            shaded.emission,
            shaded.normal,
            Vec3::splat(shaded.roughness),
            Vec3::splat(shaded.metallic),
            Vec3::splat(shaded.specular),
            Vec3::splat(shaded.opacity),
        ] {
            assert!(value.is_finite(), "{} made a non finite value", kind.name());
        }
    }
}

/// A quad filling the frame under one light is the whole-image check: every
/// pixel is the number the shading maths says, and 0.5 is byte 128.
#[test]
fn a_flat_quad_is_the_same_number_in_every_pixel() {
    let material =
        SurfaceShader::compile(&shader::principled_graph(Vec3::splat(0.5), 1.0, 0.0, 0.0))
            .expect("the material compiles");
    let mesh: Mesh = matrender::quad(2.0, material);
    let camera = Camera {
        eye: Vec3::new(0.0, 0.0, 2.0),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_y: 90f32.to_radians(),
    };
    let (frame, _) = matrender::render(
        &[mesh],
        &camera,
        &[Light::white(Vec3::Z, 1.0)],
        Vec3::ZERO,
        64,
        64,
    );
    for y in 0..64 {
        for x in 0..64 {
            let value = frame.at(x, y);
            assert!(
                (value - Vec3::splat(0.5)).abs().max_element() < 1e-5,
                "pixel {x},{y} is {value:?}"
            );
            assert_eq!(frame.byte(x, y, 0), 128);
        }
    }
}
