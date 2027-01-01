//! Scenario files for the CHOP network. Every file in `tests/chop` is one graph,
//! and the assertions below are the proof behind the rows.
//!
//! The expectations are written out again here (a sine, a smoothstep, an
//! exponential filter) so a wrong sample shows up as a wrong number instead of
//! agreeing with the code under test.

use serde_json::Value as Json;

use crate::chop::{self, ChopKind, ChopNode, Graph, Settings};
use crate::nodes::Value;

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
    Settings {
        name: scenario["name"].as_str().unwrap_or("chop").to_string(),
        rate: number(scenario, "rate", 24.0),
        count: scenario["count"].as_u64().unwrap_or(24) as usize,
        fps: number(scenario, "fps", 24.0),
        start: number(scenario, "start", 1.0),
    }
}

fn graph_of(scenario: &Json) -> Graph {
    serde_json::from_value(scenario["graph"].clone()).unwrap_or_else(|error| {
        panic!("the graph is not valid: {error}");
    })
}

fn no_keys(_spec: &str) -> Option<crate::anim::Channel> {
    None
}

/// Read a sparse expectation: `{"sine": {"6": 1.0, "12": 0.0}}` means channel
/// `sine` has 1.0 at sample 6 and 0.0 at sample 12.
fn check_samples(name: &str, channels: &[chop::Channel], scenario: &Json) {
    let Some(expected) = scenario["at"].as_object() else {
        return;
    };
    let tolerance = number(scenario, "tolerance", 1e-4);
    for (channel_name, entries) in expected {
        let channel = channels
            .iter()
            .find(|channel| channel.name.eq_ignore_ascii_case(channel_name))
            .unwrap_or_else(|| {
                let names: Vec<&str> = channels.iter().map(|c| c.name.as_str()).collect();
                panic!("{name}: no channel called {channel_name}, the graph gave {names:?}")
            });
        for (index, value) in entries.as_object().cloned().unwrap_or_default() {
            let index: usize = index.parse().unwrap_or_else(|_| {
                panic!("{name}: `{index}` is not a sample index");
            });
            let wanted = value.as_f64().unwrap_or(0.0) as f32;
            let got = channel.samples.get(index).copied().unwrap_or_else(|| {
                panic!("{name}: {channel_name} has no sample {index}");
            });
            assert!(
                (got - wanted).abs() < tolerance,
                "{name}: {channel_name}[{index}] is {got}, expected {wanted}"
            );
        }
    }
    if let Some(lengths) = scenario["length"].as_object() {
        for (channel_name, value) in lengths {
            let wanted = value.as_u64().unwrap_or(0) as usize;
            let channel = channels
                .iter()
                .find(|channel| channel.name.eq_ignore_ascii_case(channel_name))
                .unwrap_or_else(|| panic!("{name}: no channel called {channel_name}"));
            assert_eq!(
                channel.samples.len(),
                wanted,
                "{name}: {channel_name} has {} samples, expected {wanted}",
                channel.samples.len()
            );
        }
    }
    if let Some(names) = scenario["channels"].as_array() {
        let wanted: Vec<&str> = names.iter().filter_map(Json::as_str).collect();
        let got: Vec<&str> = channels
            .iter()
            .map(|channel| channel.name.as_str())
            .collect();
        assert_eq!(got, wanted, "{name}: the channel names differ");
    }
}

/// The smoothstep ease the app uses between two keyframes, written out again.
fn hand_ease(from_frame: f32, from: f32, to_frame: f32, to: f32, frame: f32) -> f32 {
    let span = (to_frame - from_frame).max(1e-5);
    let t = ((frame - from_frame) / span).clamp(0.0, 1.0);
    let eased = t * t * (3.0 - 2.0 * t);
    from + (to - from) * eased
}

fn keyframes_of(scenario: &Json, spec: &str) -> Option<crate::anim::Channel> {
    let keys = scenario["keys"].get(spec)?.as_array()?;
    let parsed: Vec<crate::anim::Key> = keys
        .iter()
        .map(|key| crate::anim::Key {
            frame: key["frame"].as_f64().unwrap_or(0.0) as f32,
            value: key["value"].as_f64().unwrap_or(0.0) as f32,
            interp: key["interp"]
                .as_str()
                .and_then(crate::anim::Interpolation::from_label)
                .unwrap_or(crate::anim::Interpolation::Smooth),
            in_tangent: key["in_tangent"].as_f64().map(|value| value as f32),
            out_tangent: key["out_tangent"].as_f64().map(|value| value as f32),
        })
        .collect();
    Some(crate::anim::Channel { keys: parsed })
}

/// The two frame proof: a wave into a Transform's Translate, cooked at two
/// frames of the real scene graph.
fn two_frames(name: &str, scenario: &Json) {
    use crate::graph::Graph as SceneGraph;
    use crate::nodes::{self, NodeKind};
    use glam::Vec3;

    let chop_graph = graph_of(scenario);
    let wave = chop_graph
        .nodes
        .first()
        .expect("the scenario needs a wave node");
    let amplitude = wave.values.get(1).copied().unwrap_or(1.0);
    let period = wave.values.get(2).copied().unwrap_or(1.0).max(1e-4);
    let chop_settings = settings(scenario);
    let frames: Vec<f32> = scenario["frames"]
        .as_array()
        .map(|values| {
            values
                .iter()
                .map(|value| value.as_f64().unwrap_or(1.0) as f32)
                .collect()
        })
        .unwrap_or_else(|| vec![1.0, 12.0]);

    let mut scene = SceneGraph::new();
    let grid = scene.add_node(NodeKind::Grid, [0.0, 0.0]);
    let transform = scene.add_node(NodeKind::Transform, [2.0, 0.0]);
    scene.connect(grid, transform, 0);
    // The display flag is what cooks, so put it on the transform.
    scene.set_display(Some(transform));
    {
        let node = scene.node_mut(transform).expect("the transform exists");
        node.expr.push((0, "ch(\"wave\")".to_string()));
    }

    let mut params = nodes::defaults(NodeKind::ChopNetwork);
    params.0[chop::P_NAME] = Value::Text(chop_settings.name.clone());
    params.0[chop::P_RATE] = Value::Float(chop_settings.rate);
    params.0[chop::P_COUNT] = Value::Int(chop_settings.count as i32);
    params.0[chop::P_FPS] = Value::Float(chop_settings.fps);
    params.0[chop::P_START] = Value::Int(chop_settings.start as i32);
    params.0[chop::P_GRAPH] = Value::Text(chop_graph.to_text());
    let chops = scene.add_node_with(
        "chop1".to_string(),
        NodeKind::ChopNetwork,
        params,
        Default::default(),
        [0.0, 2.0],
    );
    scene.touch(chops);

    let mut offsets = Vec::new();
    for frame in &frames {
        scene.set_frame(*frame);
        let cooked = scene
            .evaluate()
            .unwrap_or_else(|| panic!("{name}: the scene did not cook at frame {frame}"));
        let first = cooked.positions.first().copied().unwrap_or(Vec3::ZERO);
        offsets.push(first);
    }
    let sine = |frame: f32| {
        let time = (frame - chop_settings.start) / chop_settings.fps;
        (time / period * std::f32::consts::TAU).sin() * amplitude
    };
    let base = offsets[0];
    let base_wave = sine(frames[0]);
    for (index, frame) in frames.iter().enumerate() {
        let wanted = sine(*frame) - base_wave;
        let moved = offsets[index] - base;
        assert!(
            (moved.x - wanted).abs() < 1e-4,
            "{name}: frame {frame} moved x by {}, the hand sine moved it by {wanted}",
            moved.x
        );
        assert!(
            (moved.y - wanted).abs() < 1e-4,
            "{name}: frame {frame} moved y by {}, the hand sine moved it by {wanted}",
            moved.y
        );
        assert!(
            (moved.z - wanted).abs() < 1e-4,
            "{name}: frame {frame} moved z by {}, the hand sine moved it by {wanted}",
            moved.z
        );
    }
    assert!(
        (offsets[0].x - offsets[1].x).abs() > 1e-3,
        "{name}: the two frames gave the same geometry"
    );
}

#[test]
fn every_chop_scenario_file_passes() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/chop");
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
        files.len() >= 9,
        "only {} CHOP scenarios found",
        files.len()
    );

    for (name, scenario) in files {
        let graph = graph_of(&scenario);
        let config = settings(&scenario);
        match operation(&scenario) {
            "samples" => {
                let (channels, report) = chop::run(&graph, &config, &no_keys)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                assert_eq!(report.nodes, graph.nodes.len(), "{name}: every node cooked");
                assert_eq!(
                    report.channels,
                    channels.len(),
                    "{name}: the report matches"
                );
                check_samples(&name, &channels, &scenario);
            }
            "shapes" => {
                let (channels, _) = chop::run(&graph, &config, &no_keys)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                check_samples(&name, &channels, &scenario);
                // A wave is periodic: the sample one period later repeats it.
                for channel in &channels {
                    let period = config.rate as usize;
                    assert!(
                        channel.samples.len() > period + 2,
                        "{name}: {} is too short to check a period",
                        channel.name
                    );
                    assert!(
                        (channel.samples[1] - channel.samples[1 + period]).abs() < 1e-4,
                        "{name}: {} does not repeat after one period",
                        channel.name
                    );
                }
            }
            "math" => {
                let (channels, _) = chop::run(&graph, &config, &no_keys)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                check_samples(&name, &channels, &scenario);
                // The fit maps the input's own range onto the output range.
                let fitted = channels
                    .iter()
                    .find(|channel| channel.name == "fit")
                    .unwrap_or_else(|| panic!("{name}: no fit channel"));
                let low = fitted.samples.iter().copied().fold(f32::MAX, f32::min);
                let high = fitted.samples.iter().copied().fold(f32::MIN, f32::max);
                assert!((low - 0.0).abs() < 1e-4, "{name}: fit low is {low}");
                assert!((high - 10.0).abs() < 1e-4, "{name}: fit high is {high}");
            }
            "filter" => {
                let (channels, _) = chop::run(&graph, &config, &no_keys)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                check_samples(&name, &channels, &scenario);
                // A lag of one second at 24 Hz moves 1/24 of the way per sample.
                let lagged = channels
                    .iter()
                    .find(|channel| channel.name == "lagged")
                    .unwrap_or_else(|| panic!("{name}: no lagged channel"));
                for index in 0..4 {
                    let wanted = 1.0 - (1.0 - 1.0 / 24.0f32).powi(index as i32 + 1);
                    assert!(
                        (lagged.samples[index] - wanted).abs() < 1e-5,
                        "{name}: lagged[{index}] is {}, the hand filter is {wanted}",
                        lagged.samples[index]
                    );
                }
            }
            "merge_switch" => {
                let (channels, _) = chop::run(&graph, &config, &no_keys)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                check_samples(&name, &channels, &scenario);
            }
            "resample" => {
                let (channels, _) = chop::run(&graph, &config, &no_keys)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                check_samples(&name, &channels, &scenario);
                for channel in &channels {
                    assert!(
                        (channel.rate - 12.0).abs() < 1e-6,
                        "{name}: resampled rate is {}",
                        channel.rate
                    );
                }
            }
            "noise" => {
                let (channels, _) = chop::run(&graph, &config, &no_keys)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                check_samples(&name, &channels, &scenario);
                let (again, _) = chop::run(&graph, &config, &no_keys).expect("second cook");
                assert_eq!(
                    channels[0].samples, again[0].samples,
                    "{name}: the same seed must give the same samples"
                );
                for pair in channels[0].samples.windows(2) {
                    assert!(
                        (pair[0] - pair[1]).abs() < 0.5,
                        "{name}: noise jumped from {} to {}",
                        pair[0],
                        pair[1]
                    );
                }
            }
            "animation" => {
                let mut resolved = Vec::new();
                let source = |spec: &str| keyframes_of(&scenario, spec);
                let (channels, _) = chop::run(&graph, &config, &source)
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                for channel in &channels {
                    resolved.push(channel.name.clone());
                }
                check_samples(&name, &channels, &scenario);
                let keys = scenario["keys"]
                    .as_object()
                    .and_then(|keys| keys.values().next())
                    .and_then(Json::as_array)
                    .unwrap_or_else(|| panic!("{name}: no keys"));
                let from_frame = keys[0]["frame"].as_f64().unwrap_or(1.0) as f32;
                let from = keys[0]["value"].as_f64().unwrap_or(0.0) as f32;
                let to_frame = keys[1]["frame"].as_f64().unwrap_or(11.0) as f32;
                let to = keys[1]["value"].as_f64().unwrap_or(1.0) as f32;
                let channel = channels.first().expect("a channel");
                for index in 0..channel.samples.len().min(30) {
                    let frame = config.start + index as f32 / channel.rate * config.fps;
                    let wanted = hand_ease(from_frame, from, to_frame, to, frame);
                    assert!(
                        (channel.samples[index] - wanted).abs() < 1e-4,
                        "{name}: sample {index} at frame {frame} is {}, the hand ease is {wanted}",
                        channel.samples[index]
                    );
                }
            }
            "export" => {
                chop::clear_exports();
                let mut params = crate::nodes::defaults(crate::nodes::NodeKind::ChopNetwork);
                params.0[chop::P_NAME] = Value::Text(config.name.clone());
                params.0[chop::P_RATE] = Value::Float(config.rate);
                params.0[chop::P_COUNT] = Value::Int(config.count as i32);
                params.0[chop::P_FPS] = Value::Float(config.fps);
                params.0[chop::P_START] = Value::Int(config.start as i32);
                params.0[chop::P_GRAPH] = Value::Text(graph.to_text());
                chop::cook(&params, &no_keys).unwrap_or_else(|error| panic!("{name}: {error}"));
                let samples = scenario["at"]
                    .as_object()
                    .and_then(|at| at.values().next())
                    .and_then(Json::as_object)
                    .unwrap_or_else(|| panic!("{name}: no expectations"));
                for (frame, value) in samples {
                    let frame: f32 = frame.parse().unwrap_or_else(|_| {
                        panic!("{name}: `{frame}` is not a frame");
                    });
                    let wanted = value.as_f64().unwrap_or(0.0) as f32;
                    let got = chop::channel_value("wave", frame)
                        .unwrap_or_else(|| panic!("{name}: no published channel at frame {frame}"));
                    assert!(
                        (got - wanted).abs() < 1e-4,
                        "{name}: frame {frame} exports {got}, expected {wanted}"
                    );
                    // The channel reference reads the same value.
                    let expression = crate::expr::evaluate("ch(\"wave\")", frame, &[])
                        .unwrap_or_else(|error| panic!("{name}: {error}"));
                    assert!(
                        (expression - wanted).abs() < 1e-4,
                        "{name}: ch(\"wave\") at frame {frame} is {expression}, expected {wanted}"
                    );
                }
                assert!(
                    crate::expr::evaluate("ch(\"nothing\")", 1.0, &[]).is_err(),
                    "{name}: a missing channel must report an error"
                );
                chop::clear_exports();
            }
            "two_frames" => two_frames(&name, &scenario),
            "cycle" => {
                let error = chop::run(&graph, &config, &no_keys)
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

/// The node set is real: every kind gives at least one channel with finite
/// samples from a graph that feeds it.
#[test]
fn every_chop_node_makes_finite_samples() {
    let settings = Settings {
        name: "every".to_string(),
        rate: 24.0,
        count: 24,
        fps: 24.0,
        start: 1.0,
    };
    let node = |id: u32, kind: ChopKind, inputs: Vec<Option<u32>>| ChopNode {
        id,
        kind: kind.name().to_string(),
        name: String::new(),
        inputs,
        values: kind.defaults(),
        text: if kind == ChopKind::Export {
            "obj.parm".to_string()
        } else {
            String::new()
        },
        vex: String::new(),
        channels: match kind {
            ChopKind::Vex => "float hold = 0.5;".to_string(),
            ChopKind::Expression => "out = $I / $NC".to_string(),
            _ => String::new(),
        },
    };
    for kind in ChopKind::ALL {
        let needs_input = !kind.input_names().is_empty();
        let nodes = if needs_input {
            vec![
                node(1, ChopKind::Wave, vec![]),
                node(2, kind, vec![Some(1); kind.input_names().len()]),
            ]
        } else {
            vec![node(1, kind, vec![])]
        };
        let output = nodes.len() as u32;
        let graph = Graph {
            nodes,
            output: Some(output),
        };
        if kind == ChopKind::Animation {
            // An Animation node without keyframes must say so, not make a zero.
            let error = chop::run(&graph, &settings, &no_keys).expect_err("no keys");
            assert!(error.contains("keyframe"), "Animation error: {error}");
            continue;
        }
        let (channels, report) = chop::run(&graph, &settings, &no_keys)
            .unwrap_or_else(|error| panic!("{}: {error}", kind.name()));
        assert!(!channels.is_empty(), "{} made no channel", kind.name());
        for channel in &channels {
            assert!(
                !channel.samples.is_empty(),
                "{} made an empty channel",
                kind.name()
            );
            assert!(
                channel.samples.iter().all(|sample| sample.is_finite()),
                "{} made a non finite sample",
                kind.name()
            );
        }
        assert!(report.milliseconds >= 0.0, "{}: no time", kind.name());
    }
}
