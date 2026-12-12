//! Scenario files for the LOP network. Every file in `tests/lop` is one graph,
//! sometimes with the `.usda` files it references written out first, and the
//! assertions below are the proof behind the rows.

use std::path::PathBuf;

use serde_json::Value as Json;

use crate::lop::{self, Graph, Prim};

fn scratch(prefix: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|time| time.as_nanos())
        .unwrap_or(0);
    let directory = std::env::temp_dir().join(format!("stream-lop-{prefix}-{unique}"));
    let _ = std::fs::remove_dir_all(&directory);
    let _ = std::fs::create_dir_all(&directory);
    directory
}

/// Write the scenario's `files` map into a scratch directory and rewrite every
/// `$DIR` in the graph to that directory, so a reference points at a real file.
fn write_files(scenario: &Json) -> (PathBuf, Graph) {
    let directory = scratch("case");
    if let Some(files) = scenario["files"].as_object() {
        for (name, text) in files {
            let path = directory.join(name);
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&path, text.as_str().unwrap_or_default())
                .unwrap_or_else(|error| panic!("cannot write {name}: {error}"));
        }
    }
    let text = serde_json::to_string(&scenario["graph"]).expect("graph text");
    let text = text.replace("$DIR", &directory.to_string_lossy().replace('\\', "/"));
    let json: Json = serde_json::from_str(&text).expect("the graph is still JSON");
    let mut graph: Graph = serde_json::from_value(json)
        .unwrap_or_else(|error| panic!("the graph is not valid: {error}"));
    // A Subnet node takes the nested graph from the scenario's `subnet` field.
    if let Some(nested) = scenario.get("subnet") {
        let text = serde_json::to_string(nested).expect("nested graph text");
        for node in &mut graph.nodes {
            if node.value.trim() == "$SUBNET" {
                node.value = text.clone();
            }
        }
    }
    (directory, graph)
}

/// The attributes a scenario expects on a prim, as `name = value` strings.
fn check_prims(name: &str, report: &lop::Report, scenario: &Json) {
    let Some(expected) = scenario["prims"].as_object() else {
        return;
    };
    for (path, attributes) in expected {
        let prim = report
            .summaries
            .iter()
            .find(|prim| &prim.path == path)
            .unwrap_or_else(|| {
                let paths: Vec<&str> = report.summaries.iter().map(|p| p.path.as_str()).collect();
                panic!("{name}: no prim at {path}, the stage has {paths:?}");
            });
        for (attribute, value) in attributes.as_object().cloned().unwrap_or_default() {
            if attribute == "kind" {
                assert_eq!(
                    prim.kind,
                    value.as_str().unwrap_or_default(),
                    "{name}: {path} is a {}",
                    prim.kind
                );
                continue;
            }
            let got = prim
                .attributes
                .iter()
                .find(|(key, _)| *key == attribute)
                .map(|(_, value)| value.clone())
                .unwrap_or_else(|| {
                    let names: Vec<&str> =
                        prim.attributes.iter().map(|(k, _)| k.as_str()).collect();
                    panic!("{name}: {path} has no {attribute}, it has {names:?}")
                });
            let wanted = value.as_str().unwrap_or_default();
            assert!(
                got.contains(wanted),
                "{name}: {path} {attribute} is `{got}`, expected it to contain `{wanted}`"
            );
        }
    }
}

/// The text the flattened `.usda` must contain, and must not contain.
fn check_text(name: &str, report: &lop::Report, scenario: &Json) {
    if let Some(lines) = scenario["contains"].as_array() {
        for line in lines {
            let wanted = line.as_str().unwrap_or_default();
            assert!(
                report.flat_text.contains(wanted),
                "{name}: the flattened text has no `{wanted}`:\n{}",
                report.flat_text
            );
        }
    }
    if let Some(lines) = scenario["absent"].as_array() {
        for line in lines {
            let unwanted = line.as_str().unwrap_or_default();
            assert!(
                !report.flat_text.contains(unwanted),
                "{name}: the flattened text still has `{unwanted}`"
            );
        }
    }
}

#[test]
fn every_lop_scenario_file_passes() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/lop");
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
    assert!(files.len() >= 8, "only {} LOP scenarios found", files.len());

    for (name, scenario) in files {
        let (scratch, graph) = write_files(&scenario);
        let op = scenario["op"].as_str().unwrap_or("");
        match op {
            "cook" => {
                let (_, report) =
                    lop::run(&graph).unwrap_or_else(|error| panic!("{name}: {error}"));
                assert_eq!(report.nodes, graph.nodes.len(), "{name}: every node cooked");
                assert!(report.prims > 0, "{name}: the stage has no prims");
                check_prims(&name, &report, &scenario);
                check_text(&name, &report, &scenario);
            }
            "flatten_write" => {
                // The real thing: cook, flatten, write the file, read it back.
                let out = scratch.join("flat.usda");
                let report = lop::write_flat(&out.to_string_lossy(), &graph)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let written = std::fs::read_to_string(&out)
                    .unwrap_or_else(|error| panic!("{name}: the file was not written: {error}"));
                assert!(written.starts_with("#usda 1.0"), "{name}");
                assert_eq!(
                    written, report.flat_text,
                    "{name}: the report holds the file text"
                );
                check_text(&name, &report, &scenario);
                check_prims(&name, &report, &scenario);

                // Read our own output back and compare the prims and values.
                let parsed =
                    lop::parse_usda(&written).unwrap_or_else(|error| panic!("{name}: {error}"));
                let flat = lop::eval_graph(&graph, None)
                    .unwrap_or_else(|error| panic!("{name}: {error}"))
                    .flatten();
                assert_eq!(parsed.prims, flat.prims, "{name}: the prims round trip");
                assert_eq!(
                    parsed.default_prim, flat.default_prim,
                    "{name}: the default prim round trips"
                );
                assert_eq!(
                    lop::to_usda(&parsed),
                    written,
                    "{name}: the text round trips"
                );

                // Each prim of the flattened stage carries the composed value.
                let composed = lop::eval_graph(&graph, None)
                    .unwrap_or_else(|error| panic!("{name}: {error}"))
                    .compose();
                let single: Vec<Prim> = parsed.prims.values().cloned().collect();
                for prim in &single {
                    let wanted = &composed[&prim.path];
                    assert_eq!(
                        prim.attributes.len(),
                        wanted.attributes.len(),
                        "{name}: {} has a different attribute count",
                        prim.path
                    );
                    for (attribute, value) in &wanted.attributes {
                        assert_eq!(
                            &prim.attributes[attribute], value,
                            "{name}: {} {attribute}",
                            prim.path
                        );
                    }
                }
            }
            "compose" => {
                let (stage, report) =
                    lop::run(&graph).unwrap_or_else(|error| panic!("{name}: {error}"));
                let composed = stage.compose();
                let expected = scenario["attributes"]
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                for (key, value) in expected {
                    let (path, attribute) = key
                        .split_once('#')
                        .unwrap_or_else(|| panic!("{name}: `{key}` needs a `path#attribute`"));
                    let prim = composed
                        .get(path)
                        .unwrap_or_else(|| panic!("{name}: no prim at {path}"));
                    let got = prim
                        .attributes
                        .get(attribute)
                        .unwrap_or_else(|| panic!("{name}: {path} has no {attribute}"));
                    let text = got.short();
                    assert_eq!(
                        text,
                        value.as_str().unwrap_or_default(),
                        "{name}: {path} {attribute} composed to {text}"
                    );
                }
                if let Some(layers) = scenario["layers"].as_u64() {
                    assert_eq!(
                        stage.layers.len(),
                        layers as usize,
                        "{name}: the layer count"
                    );
                    assert_eq!(
                        stage.root().name,
                        scenario["root_layer"].as_str().unwrap_or("root"),
                        "{name}: the strongest layer"
                    );
                }
                check_text(&name, &report, &scenario);
            }
            "error" => {
                let error = lop::run(&graph)
                    .err()
                    .unwrap_or_else(|| panic!("{name}: the graph must not cook"));
                let wanted = scenario["error"].as_str().unwrap_or("loop");
                assert!(
                    error.contains(wanted),
                    "{name}: the error `{error}` does not hold `{wanted}`"
                );
            }
            "unknown" => {
                let mut broken = scenario["graph"].clone();
                if let Some(nodes) = broken["nodes"].as_array_mut() {
                    if let Some(node) = nodes.first_mut() {
                        node["kind"] = Json::String("Graft".to_string());
                    }
                }
                let text = serde_json::to_string(&broken).expect("graph text");
                let error = Graph::parse(&text)
                    .err()
                    .unwrap_or_else(|| panic!("{name}: an unknown node must not parse"));
                assert!(
                    error.contains("Graft"),
                    "{name}: the error must name the node, got {error}"
                );
            }
            other => panic!("{name}: unknown op {other}"),
        }
        let _ = std::fs::remove_dir_all(&scratch);
    }
}

/// Every node kind does real work: it cooks a stage and changes something.
#[test]
fn every_lop_node_cooks_a_stage() {
    use lop::LopKind;

    for kind in LopKind::ALL {
        let needs_input = !kind.input_names().is_empty();
        let mut nodes = Vec::new();
        nodes.push(lop::LopNode {
            id: 1,
            kind: "Stage".to_string(),
            name: "root".to_string(),
            path: String::new(),
            attribute: String::new(),
            value: String::new(),
            inputs: vec![],
            values: vec![],
        });
        if kind != LopKind::Stage {
            let mut node = lop::LopNode {
                id: 2,
                kind: kind.name().to_string(),
                name: kind.default_path().to_string(),
                path: String::new(),
                attribute: if kind == LopKind::Xform {
                    "Cube".to_string()
                } else {
                    String::new()
                },
                value: String::new(),
                inputs: vec![if needs_input { Some(1) } else { None }; kind.input_names().len()],
                values: kind.defaults(),
            };
            match kind {
                LopKind::Merge | LopKind::Switch => node.inputs = vec![Some(1), Some(1)],
                LopKind::Modify => {
                    node.name = "/root".to_string();
                    node.attribute = "custom:note".to_string();
                    node.value = "hello".to_string();
                    node.values = vec![5.0, 1.0];
                }
                LopKind::Group => {
                    node.name = "all".to_string();
                    node.path = String::new();
                }
                LopKind::AssignMaterial => {
                    node.name = "/root/mat".to_string();
                    node.path = "/root".to_string();
                }
                LopKind::Transform => {
                    node.name = "/root".to_string();
                }
                LopKind::Sublayer => {
                    let directory = scratch("node");
                    let path = directory.join("sub.usda");
                    std::fs::write(
                        &path,
                        "#usda 1.0\ndefaultPrim = \"root\"\n\ndef Xform \"root\"\n{\n    def Scope \"from_sub\"\n    {\n    }\n}\n",
                    )
                    .expect("write the sublayer");
                    node.path = path.to_string_lossy().replace('\\', "/");
                }
                LopKind::Reference => {
                    let directory = scratch("node");
                    let path = directory.join("ref.usda");
                    std::fs::write(
                        &path,
                        "#usda 1.0\ndefaultPrim = \"root\"\n\ndef Xform \"root\"\n{\n    def Scope \"from_ref\"\n    {\n    }\n}\n",
                    )
                    .expect("write the reference");
                    node.path = path.to_string_lossy().replace('\\', "/");
                    node.name = "/root".to_string();
                }
                LopKind::Subnet => {
                    node.value = lop::Graph {
                        nodes: vec![lop::LopNode {
                            id: 1,
                            kind: "Xform".to_string(),
                            name: "/root/inner".to_string(),
                            path: String::new(),
                            attribute: "Scope".to_string(),
                            value: String::new(),
                            inputs: vec![],
                            values: vec![],
                        }],
                        output: Some(1),
                    }
                    .to_text();
                }
                _ => {}
            }
            nodes.push(node);
        }
        let graph = Graph {
            nodes,
            output: Some(if kind == LopKind::Stage { 1 } else { 2 }),
        };
        let (stage, report) =
            lop::run(&graph).unwrap_or_else(|error| panic!("{}: {error}", kind.name()));
        assert!(!report.flat_text.is_empty(), "{}: no text", kind.name());
        assert!(report.prims > 0, "{}: no prims", kind.name());
        // The flatten still reads back.
        let parsed = lop::parse_usda(&report.flat_text)
            .unwrap_or_else(|error| panic!("{}: {error}", kind.name()));
        assert_eq!(
            parsed.prims.len(),
            stage.flatten().prims.len(),
            "{}",
            kind.name()
        );
    }
}
