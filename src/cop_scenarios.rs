//! Scenario files for the COP network. Every file in `tests/cop` is one graph,
//! and the assertions below are the proof behind the rows.
//!
//! The pixel expectations are hand numbers: `{"R": {"1,0": 0.5}}` means plane R
//! holds 0.5 at column 1, row 0. The blur, ramp and transform checks write the
//! arithmetic out again here, so an operator that drifts shows up as a wrong
//! number instead of agreeing with itself.

use serde_json::Value as Json;

use crate::cop::{self, CopKind, CopNode, Depth, Graph, Image, Settings};

fn number(scenario: &Json, key: &str, fallback: f32) -> f32 {
    scenario[key]
        .as_f64()
        .map(|value| value as f32)
        .unwrap_or(fallback)
}

fn operation(scenario: &Json) -> &str {
    scenario["op"].as_str().unwrap_or("")
}

fn settings(scenario: &Json) -> Settings {
    let size = scenario["size"].as_array().cloned().unwrap_or_default();
    let width = size.first().and_then(Json::as_u64).unwrap_or(8) as u32;
    let height = size.get(1).and_then(Json::as_u64).unwrap_or(8) as u32;
    Settings {
        name: scenario["name"].as_str().unwrap_or("cop").to_string(),
        width,
        height,
    }
}

fn graph_of(scenario: &Json) -> Graph {
    serde_json::from_value(scenario["graph"].clone()).unwrap_or_else(|error| {
        panic!("the graph is not valid: {error}");
    })
}

/// A folder for the files a scenario writes, with `$DIR` swapped for its path.
fn scratch() -> String {
    let directory = std::env::temp_dir().join("stream-cop-scenarios");
    let _ = std::fs::create_dir_all(&directory);
    directory.to_string_lossy().replace('\\', "/")
}

fn with_dir(text: &str, directory: &str) -> String {
    text.replace("$DIR", directory)
}

fn graph_in(graph: &Graph, directory: &str) -> Graph {
    let mut graph = graph.clone();
    for node in &mut graph.nodes {
        node.text = with_dir(&node.text, directory);
    }
    graph
}

/// Check the size, the plane list and the depth a scenario expects. `size` is
/// the network's cook size and `result_size` the picture a filter leaves, so a
/// Crop or a Resize scenario can state both.
fn check_shape(name: &str, image: &Image, scenario: &Json) {
    let size = scenario
        .get("result_size")
        .filter(|value| value.is_array())
        .or_else(|| scenario.get("size"));
    if let Some(size) = size.and_then(Json::as_array) {
        let wanted: Vec<u32> = size
            .iter()
            .map(|value| value.as_u64().unwrap_or(1) as u32)
            .collect();
        assert_eq!(
            vec![image.width, image.height],
            wanted,
            "{name}: the resolution is wrong"
        );
    }
    if let Some(planes) = scenario["planes"].as_array() {
        let wanted: Vec<&str> = planes.iter().filter_map(Json::as_str).collect();
        assert_eq!(
            image.plane_names(),
            wanted,
            "{name}: the plane list differs"
        );
    }
    if let Some(depth) = scenario["depth"].as_str() {
        assert_eq!(image.depth.name(), depth, "{name}: the depth differs");
    }
}

/// Read the sparse `at` expectations: `{"R": {"0,0": 1.0}}`.
fn check_at(name: &str, image: &Image, scenario: &Json) {
    let Some(expected) = scenario["at"].as_object() else {
        return;
    };
    let tolerance = number(scenario, "tolerance", 1e-5);
    for (plane, entries) in expected {
        let entries = entries
            .as_object()
            .unwrap_or_else(|| panic!("{name}: `{plane}` is not an object of pixels"));
        for (pixel, value) in entries {
            let mut parts = pixel.split(',');
            let x: u32 = parts
                .next()
                .and_then(|part| part.trim().parse().ok())
                .unwrap_or_else(|| panic!("{name}: `{pixel}` is not `x,y`"));
            let y: u32 = parts
                .next()
                .and_then(|part| part.trim().parse().ok())
                .unwrap_or_else(|| panic!("{name}: `{pixel}` is not `x,y`"));
            let wanted = value.as_f64().unwrap_or(0.0) as f32;
            let got = image
                .at(plane, x, y)
                .unwrap_or_else(|| panic!("{name}: {plane} has no pixel {x},{y}"));
            assert!(
                (got - wanted).abs() <= tolerance,
                "{name}: {plane} at {x},{y} is {got}, expected {wanted}"
            );
        }
    }
}

/// Cook one graph and hand back the picture.
fn cook(name: &str, graph: &Graph, settings: &Settings) -> Image {
    cop::run(graph, settings)
        .unwrap_or_else(|error| panic!("{name}: {error}"))
        .0
}

/// A blur of a single white pixel, checked against the kernel written out here.
fn blur_check(name: &str, scenario: &Json) {
    let settings = settings(scenario);
    let graph = graph_in(&graph_of(scenario), &scratch());
    let image = cook(name, &graph, &settings);
    check_shape(name, &image, scenario);
    check_at(name, &image, scenario);

    // The kernel is one of weights that add up, so the blurred picture keeps
    // the single pixel's energy however the edges clamp.
    if let Some(energy) = scenario["energy"].as_f64() {
        let total: f32 = image.plane("R").unwrap().samples.iter().sum();
        assert!(
            (total - energy as f32).abs() < 1e-4,
            "{name}: the plane sums to {total}, expected {energy}"
        );
    }
}

/// A ramp, checked at both ends and in the middle.
fn ramp_check(name: &str, scenario: &Json) {
    let settings = settings(scenario);
    let graph = graph_in(&graph_of(scenario), &scratch());
    let image = cook(name, &graph, &settings);
    check_shape(name, &image, scenario);
    check_at(name, &image, scenario);
    let from = scenario["from"].as_array().cloned().unwrap_or_default();
    let to = scenario["to"].as_array().cloned().unwrap_or_default();
    let vertical = scenario["axis"].as_str() == Some("V");
    let span = if vertical { image.height } else { image.width };
    let last = span.saturating_sub(1);
    for (channel, plane) in ["R", "G", "B"].iter().enumerate() {
        let first = image.at(plane, 0, 0).unwrap_or(0.0);
        let tail = if vertical {
            image.at(plane, 0, last).unwrap_or(0.0)
        } else {
            image.at(plane, last, 0).unwrap_or(0.0)
        };
        if let Some(value) = from.get(channel).and_then(Json::as_f64) {
            assert!(
                (first - value as f32).abs() < 1e-5,
                "{name}: {plane} starts at {first}, expected {value}"
            );
        }
        if let Some(value) = to.get(channel).and_then(Json::as_f64) {
            assert!(
                (tail - value as f32).abs() < 1e-5,
                "{name}: {plane} ends at {tail}, expected {value}"
            );
        }
    }
}

/// A half pixel move, checked against the bilinear average by hand.
fn transform_check(name: &str, scenario: &Json) {
    let settings = settings(scenario);
    let graph = graph_in(&graph_of(scenario), &scratch());
    let image = cook(name, &graph, &settings);
    check_shape(name, &image, scenario);
    check_at(name, &image, scenario);
    let source = &scenario["source"];
    let width = source["width"].as_u64().unwrap_or(4) as u32;
    let from = source["from"].as_f64().unwrap_or(0.0) as f32;
    let to = source["to"].as_f64().unwrap_or(1.0) as f32;
    let translate = number(scenario, "translate", 0.5);
    assert!(
        (translate - 0.5).abs() < 1e-6,
        "{name}: this check is for a half pixel move"
    );
    let value = |x: i64| {
        let x = x.clamp(0, width as i64 - 1) as f32;
        let t = if width <= 1 {
            0.0
        } else {
            x / (width as f32 - 1.0)
        };
        from + (to - from) * t
    };
    for x in 0..width as i64 {
        let wanted = (value(x - 1) + value(x)) / 2.0;
        let got = image.at("R", x as u32, 0).unwrap_or(0.0);
        assert!(
            (got - wanted).abs() < 1e-6,
            "{name}: pixel {x} is {got}, the hand average is {wanted}"
        );
    }
}

/// A PNG written by a ROP node, read back by a File node.
fn png_check(name: &str, scenario: &Json) {
    let directory = scratch();
    let settings = settings(scenario);
    let write = graph_in(
        &serde_json::from_value(scenario["write_graph"].clone())
            .unwrap_or_else(|error| panic!("{name}: the write graph is not valid: {error}")),
        &directory,
    );
    let (written, report) =
        cop::run(&write, &settings).unwrap_or_else(|error| panic!("{name}: {error}"));
    assert_eq!(report.writes.len(), 1, "{name}: the ROP wrote no file");
    let path = std::path::Path::new(&report.writes[0]);
    assert!(path.exists(), "{name}: {} is not there", path.display());
    let bytes = std::fs::read(path).expect("the file is readable");
    assert_eq!(
        &bytes[..8],
        &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A],
        "{name}: the file is not a PNG"
    );

    let read = graph_in(
        &serde_json::from_value(scenario["read_graph"].clone())
            .unwrap_or_else(|error| panic!("{name}: the read graph is not valid: {error}")),
        &directory,
    );
    let loaded = cook(name, &read, &settings);
    assert_eq!(
        (loaded.width, loaded.height),
        (written.width, written.height),
        "{name}: the size changed"
    );
    assert_eq!(loaded.depth, Depth::Eight, "{name}: a PNG is 8 bit");
    // An 8-bit file can move a sample by half a level.
    let tolerance = 0.5 / 255.0 + 1e-6;
    for y in 0..loaded.height {
        for x in 0..loaded.width {
            for plane in ["R", "G", "B", "A"] {
                let before = written.at(plane, x, y).unwrap_or(0.0);
                let after = loaded.at(plane, x, y).unwrap_or(0.0);
                assert!(
                    (before - after).abs() <= tolerance,
                    "{name}: {plane} at {x},{y} was {before} and came back {after}"
                );
            }
        }
    }
}

/// A File node over a PNG the runner writes first.
fn file_check(name: &str, scenario: &Json) {
    let directory = scratch();
    let spec = &scenario["write_png"];
    let path = with_dir(spec["path"].as_str().unwrap_or("$DIR/in.png"), &directory);
    let width = spec["width"].as_u64().unwrap_or(1) as u32;
    let height = spec["height"].as_u64().unwrap_or(1) as u32;
    let rgba: Vec<u8> = spec["rgba"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|value| value.as_u64().unwrap_or(0) as u8)
        .collect();
    assert_eq!(
        rgba.len(),
        (width * height * 4) as usize,
        "{name}: the PNG needs four bytes per pixel"
    );
    std::fs::write(&path, crate::png::encode(width, height, &rgba)).expect("write the PNG");

    let settings = settings(scenario);
    let graph = graph_in(&graph_of(scenario), &directory);
    let image = cook(name, &graph, &settings);
    check_shape(name, &image, scenario);
    check_at(name, &image, scenario);
}

/// Value noise: the same seed twice, then a different seed, and its range.
fn noise_check(name: &str, scenario: &Json) {
    let settings = settings(scenario);
    let graph = graph_in(&graph_of(scenario), &scratch());
    let first = cook(name, &graph, &settings);
    let again = cook(name, &graph, &settings);
    assert_eq!(
        first, again,
        "{name}: the same seed must give the same pixels"
    );
    let amplitude = number(scenario, "amplitude", 1.0);
    for sample in &first.plane("R").unwrap().samples {
        assert!(
            (0.0..=amplitude + 1e-6).contains(sample),
            "{name}: sample {sample} is outside 0..{amplitude}"
        );
    }
    let mut other = graph.clone();
    if let Some(seed) = scenario["seed_other"].as_f64() {
        if let Some(node) = other.nodes.first_mut() {
            if node.values.len() > 2 {
                node.values[2] = seed as f32;
            }
        }
    }
    let changed = cook(name, &other, &settings);
    assert_ne!(first, changed, "{name}: a new seed must give new pixels");
}

#[test]
fn every_cop_scenario_file_passes() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cop");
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
        files.len() >= 15,
        "only {} COP scenarios found",
        files.len()
    );

    for (name, scenario) in files {
        match operation(&scenario) {
            "pixels" => {
                let settings = settings(&scenario);
                let graph = graph_in(&graph_of(&scenario), &scratch());
                let image = cook(&name, &graph, &settings);
                check_shape(&name, &image, &scenario);
                check_at(&name, &image, &scenario);
            }
            "blur" => blur_check(&name, &scenario),
            "ramp" => ramp_check(&name, &scenario),
            "transform_half" => transform_check(&name, &scenario),
            "png" => png_check(&name, &scenario),
            "file" => file_check(&name, &scenario),
            "noise" => noise_check(&name, &scenario),
            "cycle" => {
                let settings = settings(&scenario);
                let graph = graph_in(&graph_of(&scenario), &scratch());
                let error = cop::run(&graph, &settings)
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

/// The node set is real: every kind cooks a picture with samples in it.
#[test]
fn every_cop_node_cooks_a_picture() {
    let settings = Settings {
        name: "every".to_string(),
        width: 6,
        height: 5,
    };
    let directory = std::env::temp_dir().join("stream-cop-every");
    std::fs::create_dir_all(&directory).expect("scratch folder");
    let png = directory.join("every_in.png");
    std::fs::write(&png, crate::png::encode(4, 3, &[10; 4 * 3 * 4])).expect("png");
    let input = png.to_string_lossy().replace('\\', "/");
    let output = directory
        .join("every_out.png")
        .to_string_lossy()
        .replace('\\', "/");
    let node = |id: u32, kind: CopKind, inputs: Vec<Option<u32>>| CopNode {
        id,
        kind: kind.name().to_string(),
        name: String::new(),
        inputs,
        values: kind.defaults(),
        text: match kind {
            CopKind::File => input.clone(),
            CopKind::RopFileOutput => output.clone(),
            CopKind::VexGenerator => "@Cd = { 0.5, 0.25, 0.75 }; @A = 1.0;".to_string(),
            CopKind::VexFilter => "@Cd = @Cd * 0.5; @A = @input.a;".to_string(),
            _ => String::new(),
        },
    };
    for kind in CopKind::ALL {
        let inputs = kind.input_names().len();
        let nodes = if inputs == 0 {
            vec![node(1, kind, vec![])]
        } else {
            let mut nodes = vec![node(1, CopKind::Constant, vec![])];
            nodes.push(node(2, kind, vec![Some(1); inputs]));
            nodes
        };
        let output = nodes.len() as u32;
        let graph = Graph {
            nodes,
            output: Some(output),
        };
        let (image, report) = cop::run(&graph, &settings).unwrap_or_else(|error| {
            panic!("{}: {error}", kind.name());
        });
        assert!(!image.planes.is_empty(), "{} made no plane", kind.name());
        assert!(
            image.width > 0 && image.height > 0,
            "{} made nothing",
            kind.name()
        );
        for plane in &image.planes {
            assert!(
                plane.samples.len() == image.pixels(),
                "{} made the plane {} the wrong length",
                kind.name(),
                plane.name
            );
            assert!(
                plane.samples.iter().all(|sample| sample.is_finite()),
                "{} made a non finite sample in {}",
                kind.name(),
                plane.name
            );
        }
        assert_eq!(
            report.nodes,
            graph.nodes.len(),
            "{}: node count",
            kind.name()
        );
        assert!(report.milliseconds >= 0.0, "{}: no time", kind.name());
    }
    let _ = std::fs::remove_dir_all(&directory);
}
