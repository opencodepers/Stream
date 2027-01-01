//! The APEX rig graph: a small evaluation graph that drives rig logic.
//!
//! The graph lives in the `Graph` text parameter of an APEX Rig SOP node, so
//! it saves and loads with the scene. Every wire carries a vector (`Vec3`).
//! `Wave` and `Constant` make values, `Joint` reads a joint's rest rotation,
//! `Add`, `Multiply`, `Scale` and `Rotate` combine them, `IK` aims a joint at
//! a target, and every `Output` writes a value as a joint's local rotation.
//! The APEX Rig node applies the outputs to its input skeleton as a pose.
//!
//! The pane draws the graph on a canvas (nodes, wires, drag to move, drag a
//! wire from an output port to a node to connect), edits values, and can save
//! the graph to a file and load it back on the desktop build.

use std::cell::RefCell;

use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::geometry::Geometry;
use crate::nodes::Values;
use crate::rigging::{self, A_FRAME, A_GRAPH, Pose, Skeleton, skeleton_geometry};

const MAX_EVAL_STEPS: usize = 4096;

/// The APEX node kinds, in the order the menus list them.
pub const KINDS: [&str; 9] = [
    "Joint", "Wave", "Constant", "Add", "Multiply", "Scale", "Rotate", "IK", "Output",
];

thread_local! {
    static LAST_REPORT: RefCell<Option<Report>> = const { RefCell::new(None) };
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// What the last graph evaluation did, for the pane toolbar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub nodes: usize,
    pub steps: usize,
    pub outputs: usize,
    pub error: Option<String>,
}

pub fn last_report() -> Option<Report> {
    LAST_REPORT.with(|report| report.borrow().clone())
}

pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

fn set_report(report: Report) {
    LAST_REPORT.with(|slot| *slot.borrow_mut() = Some(report));
}

fn record_error(message: impl Into<String>) {
    let message = message.into();
    crate::cook::report_current(message.clone());
    LAST_ERROR.with(|error| *error.borrow_mut() = Some(message));
}

/// One APEX node: a kind, a canvas position, one wire per input and its own
/// numeric values.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Node {
    #[serde(default)]
    pub id: u32,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub pos: [f32; 2],
    #[serde(default)]
    pub inputs: Vec<Option<u32>>,
    #[serde(default)]
    pub values: Vec<f32>,
}

/// One node kind's value fields: label and default values.
pub fn kind_fields(kind: &str) -> (&'static [&'static str], Vec<f32>) {
    match kind {
        "Joint" => (&["Joint"], vec![0.0]),
        "Wave" => (
            &["Amplitude", "Frequency", "Phase", "Axis"],
            vec![25.0, 0.4, 0.0, 2.0],
        ),
        "Constant" => (&["X", "Y", "Z"], vec![0.0, 0.0, 0.0]),
        "Add" | "Multiply" => (&[], Vec::new()),
        "Scale" => (&["X", "Y", "Z"], vec![1.0, 1.0, 1.0]),
        "Rotate" => (&["X", "Y", "Z"], vec![0.0, 0.0, 0.0]),
        "IK" => (&["Joint", "End joint"], vec![1.0, 2.0]),
        "Output" => (&["Joint"], vec![0.0]),
        _ => (&[], Vec::new()),
    }
}

/// Input port count for a node kind.
pub fn kind_inputs(kind: &str) -> usize {
    match kind {
        "Joint" | "Wave" | "Constant" => 0,
        "Add" | "Multiply" => 2,
        "IK" | "Scale" | "Rotate" | "Output" => 1,
        _ => 0,
    }
}

/// A default node of `kind` at canvas position `pos`.
pub fn default_node(id: u32, kind: &str, pos: [f32; 2]) -> Node {
    let (_, values) = kind_fields(kind);
    Node {
        id,
        kind: kind.to_string(),
        name: String::new(),
        pos,
        inputs: vec![None; kind_inputs(kind)],
        values,
    }
}

/// One APEX graph.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    #[serde(default)]
    pub nodes: Vec<Node>,
}

impl Graph {
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(Self::default());
        }
        let graph: Graph =
            serde_json::from_str(text).map_err(|error| format!("APEX graph JSON: {error}"))?;
        graph.validate_structure()?;
        Ok(graph)
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn node_mut(&mut self, id: u32) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|node| node.id == id)
    }

    pub fn next_id(&self) -> u32 {
        self.nodes.iter().map(|node| node.id).max().unwrap_or(0) + 1
    }

    /// Add a node of `kind`; unknown kinds are refused.
    pub fn add_node(&mut self, kind: &str, pos: [f32; 2]) -> Result<u32, String> {
        let known = KINDS
            .iter()
            .find(|known| known.eq_ignore_ascii_case(kind.trim()));
        let Some(known) = known else {
            return Err(format!(
                "APEX: unknown node kind `{kind}`; use one of {}",
                KINDS.join(", ")
            ));
        };
        let id = self.next_id();
        self.nodes.push(default_node(id, known, pos));
        Ok(id)
    }

    /// Remove a node and every wire into it.
    pub fn remove_node(&mut self, id: u32) -> bool {
        let before = self.nodes.len();
        self.nodes.retain(|node| node.id != id);
        for node in &mut self.nodes {
            for input in &mut node.inputs {
                if *input == Some(id) {
                    *input = None;
                }
            }
        }
        self.nodes.len() != before
    }

    /// Connect `from`'s output to input `slot` of `to`. The source must exist
    /// and the wire must not make a loop.
    pub fn connect(&mut self, from: u32, to: u32, slot: usize) -> Result<(), String> {
        if from == to {
            return Err("APEX: a node cannot feed itself".to_string());
        }
        if self.node(from).is_none() {
            return Err(format!("APEX: source node {from} does not exist"));
        }
        if self.reaches(from, to) {
            return Err(format!("APEX: connecting {from} to {to} makes a loop"));
        }
        let Some(node) = self.node_mut(to) else {
            return Err(format!("APEX: target node {to} does not exist"));
        };
        if node.inputs.is_empty() {
            node.inputs = vec![None; kind_inputs(&node.kind).max(1)];
        } else if slot >= node.inputs.len() {
            node.inputs.resize(slot + 1, None);
        }
        node.inputs[slot] = Some(from);
        Ok(())
    }

    /// Remove the wire into `slot` of `to`.
    pub fn disconnect(&mut self, to: u32, slot: usize) -> bool {
        self.node_mut(to)
            .and_then(|node| node.inputs.get_mut(slot))
            .map(|input| input.take().is_some())
            .unwrap_or(false)
    }

    /// True when `from` can reach `target` through wires.
    fn reaches(&self, from: u32, target: u32) -> bool {
        let mut stack = vec![from];
        let mut seen = Vec::new();
        while let Some(id) = stack.pop() {
            if id == target {
                return true;
            }
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            if let Some(node) = self.node(id) {
                for input in node.inputs.iter().flatten() {
                    stack.push(*input);
                }
            }
        }
        false
    }

    /// Check ids and wire targets before evaluation.
    pub fn validate_structure(&self) -> Result<(), String> {
        let mut ids = Vec::new();
        for node in &self.nodes {
            if ids.contains(&node.id) {
                return Err(format!("APEX: node id {} is used twice", node.id));
            }
            ids.push(node.id);
            if !KINDS
                .iter()
                .any(|kind| kind.eq_ignore_ascii_case(node.kind.trim()))
            {
                return Err(format!(
                    "APEX: node {} has unknown kind `{}`",
                    node.id, node.kind
                ));
            }
        }
        for node in &self.nodes {
            for input in node.inputs.iter().flatten() {
                if !ids.contains(input) {
                    return Err(format!(
                        "APEX: node {} ({}) input refers to missing node {input}",
                        node.id, node.kind
                    ));
                }
            }
        }
        Ok(())
    }
}

/// The result of evaluating a graph: the local rotation delta per joint.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PoseResult {
    pub rotations: Vec<Vec3>,
    pub steps: usize,
    pub outputs: usize,
}

fn euler_from_values(values: &[f32], offset: usize) -> Vec3 {
    Vec3::new(
        values.get(offset).copied().unwrap_or(0.0),
        values.get(offset + 1).copied().unwrap_or(0.0),
        values.get(offset + 2).copied().unwrap_or(0.0),
    )
}

fn rest_quat(skeleton: &Skeleton, index: usize) -> Quat {
    let rotation = skeleton.joints[index].rest_rot;
    Quat::from_euler(
        EulerRot::XYZ,
        rotation.x.to_radians(),
        rotation.y.to_radians(),
        rotation.z.to_radians(),
    )
}

/// Evaluate the graph against a skeleton at `frame` (seconds = frame / fps).
pub fn evaluate(
    graph: &Graph,
    skeleton: &Skeleton,
    frame: f32,
    fps: f32,
) -> Result<PoseResult, String> {
    graph.validate_structure()?;
    let joints = skeleton.joints.len();
    let fps = if fps > 0.0 { fps } else { 24.0 };
    let seconds = frame / fps;
    let mut memo: Vec<Option<Vec3>> = vec![None; graph.nodes.len()];
    let mut visiting: Vec<usize> = Vec::new();
    let mut steps = 0usize;
    let mut rotations = vec![Vec3::ZERO; joints];
    let mut outputs = 0usize;

    #[allow(clippy::too_many_arguments)]
    fn node_value(
        graph: &Graph,
        index: usize,
        skeleton: &Skeleton,
        seconds: f32,
        memo: &mut [Option<Vec3>],
        visiting: &mut Vec<usize>,
        steps: &mut usize,
        rotations: &mut [Vec3],
        outputs: &mut usize,
    ) -> Result<Vec3, String> {
        if let Some(value) = memo[index] {
            return Ok(value);
        }
        if visiting.contains(&index) {
            return Err(format!(
                "APEX: cycle through node {} ({})",
                graph.nodes[index].id, graph.nodes[index].kind
            ));
        }
        if *steps >= MAX_EVAL_STEPS {
            return Err(
                "APEX: graph evaluation ran too long (cycle or too many nodes)".to_string(),
            );
        }
        visiting.push(index);
        let node = &graph.nodes[index];
        let kind = KINDS
            .iter()
            .find(|known| known.eq_ignore_ascii_case(node.kind.trim()))
            .copied()
            .ok_or_else(|| format!("APEX: unknown node kind `{}`", node.kind))?;
        let mut input = |slot: usize| -> Result<Vec3, String> {
            let source = node.inputs.get(slot).copied().flatten().ok_or_else(|| {
                format!(
                    "APEX: node {} ({kind}) input {} is not connected",
                    node.id,
                    slot + 1
                )
            })?;
            let source_index = graph
                .nodes
                .iter()
                .position(|candidate| candidate.id == source)
                .ok_or_else(|| format!("APEX: node {} refers to missing node {source}", node.id))?;
            node_value(
                graph,
                source_index,
                skeleton,
                seconds,
                memo,
                visiting,
                steps,
                rotations,
                outputs,
            )
        };
        let value = match kind {
            "Joint" => {
                let joint = node.values.first().copied().unwrap_or(0.0).round() as isize;
                if joint < 0 || joint as usize >= skeleton.joints.len() {
                    return Err(format!(
                        "APEX: node {} (Joint) names joint {joint}; the skeleton has {} joints",
                        node.id,
                        skeleton.joints.len()
                    ));
                }
                skeleton.joints[joint as usize].rest_rot
            }
            "Wave" => {
                let amplitude = node.values.first().copied().unwrap_or(1.0);
                let frequency = node.values.get(1).copied().unwrap_or(1.0);
                let phase = node.values.get(2).copied().unwrap_or(0.0).to_radians();
                let axis = node.values.get(3).copied().unwrap_or(2.0).round() as i32;
                let wave = amplitude * (std::f32::consts::TAU * frequency * seconds + phase).sin();
                match axis {
                    0 => Vec3::new(wave, 0.0, 0.0),
                    1 => Vec3::new(0.0, wave, 0.0),
                    _ => Vec3::new(0.0, 0.0, wave),
                }
            }
            "Constant" => Vec3::new(
                node.values.first().copied().unwrap_or(0.0),
                node.values.get(1).copied().unwrap_or(0.0),
                node.values.get(2).copied().unwrap_or(0.0),
            ),
            "Add" => input(0)? + input(1)?,
            "Multiply" => input(0)? * input(1)?,
            "Scale" => {
                let value = input(0)?;
                let scale = Vec3::new(
                    node.values.first().copied().unwrap_or(1.0),
                    node.values.get(1).copied().unwrap_or(1.0),
                    node.values.get(2).copied().unwrap_or(1.0),
                );
                value * scale
            }
            "Rotate" => {
                let value = input(0)?;
                let euler = euler_from_values(&node.values, 0);
                let rotation = Quat::from_euler(
                    EulerRot::XYZ,
                    euler.x.to_radians(),
                    euler.y.to_radians(),
                    euler.z.to_radians(),
                );
                rotation * value
            }
            "IK" => {
                let target = input(0)?;
                let joint = node.values.first().copied().unwrap_or(0.0).round() as isize;
                if joint < 0 || joint as usize >= skeleton.joints.len() {
                    return Err(format!(
                        "APEX: node {} (IK) names joint {joint}; the skeleton has {} joints",
                        node.id,
                        skeleton.joints.len()
                    ));
                }
                let joint = joint as usize;
                let end = node
                    .values
                    .get(1)
                    .copied()
                    .map(|value| value.round() as isize)
                    .unwrap_or(-1);
                let end = if end >= 0 && (end as usize) < skeleton.joints.len() {
                    end as usize
                } else {
                    skeleton.children(joint).first().copied().unwrap_or(joint)
                };
                let pivot = skeleton.joints[joint].rest_pos;
                let from = skeleton.joints[end].rest_pos - pivot;
                let to = target - pivot;
                if from.length_squared() < 1e-10 || to.length_squared() < 1e-10 || end == joint {
                    Vec3::ZERO
                } else {
                    // World rotation that aims the joint's rest direction at
                    // the target, converted into a local Euler delta.
                    let world_rotation = Quat::from_rotation_arc(from.normalize(), to.normalize());
                    let rest = skeleton.rest_matrices();
                    let joint_world = {
                        let (_, q, _) = rest[joint].to_scale_rotation_translation();
                        q
                    };
                    let parent_world = skeleton.joints[joint]
                        .parent
                        .filter(|&parent| parent < skeleton.joints.len())
                        .map(|parent| {
                            let (_, q, _) = rest[parent].to_scale_rotation_translation();
                            q
                        })
                        .unwrap_or(Quat::IDENTITY);
                    let local_total = parent_world.inverse() * world_rotation * joint_world;
                    let delta = rest_quat(skeleton, joint).inverse() * local_total;
                    let (x, y, z) = delta.to_euler(EulerRot::XYZ);
                    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
                }
            }
            "Output" => {
                let value = input(0)?;
                let joint = node.values.first().copied().unwrap_or(0.0).round() as isize;
                if joint < 0 || joint as usize >= skeleton.joints.len() {
                    return Err(format!(
                        "APEX: node {} (Output) names joint {joint}; the skeleton has {} joints",
                        node.id,
                        skeleton.joints.len()
                    ));
                }
                rotations[joint as usize] = value;
                *outputs += 1;
                value
            }
            _ => Vec3::ZERO,
        };
        visiting.pop();
        *steps += 1;
        memo[index] = Some(value);
        Ok(value)
    }

    // Evaluate every node so unreachable outputs, bad joints and loops are all
    // reported, not only the branch that feeds the last Output.
    for index in 0..graph.nodes.len() {
        node_value(
            graph,
            index,
            skeleton,
            seconds,
            &mut memo,
            &mut visiting,
            &mut steps,
            &mut rotations,
            &mut outputs,
        )?;
    }
    Ok(PoseResult {
        rotations,
        steps,
        outputs,
    })
}

/// The APEX Rig SOP: evaluate the graph on the input skeleton and output the
/// posed skeleton.
pub fn eval_apex_rig(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    rigging::clear_last_error();
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
    let text = p.string(A_GRAPH);
    let frame = p.f(A_FRAME);
    let report_error = |message: String| -> Geometry {
        record_error(message.clone());
        set_report(Report {
            nodes: 0,
            steps: 0,
            outputs: 0,
            error: Some(message),
        });
        Geometry::new()
    };
    let Some(geometry) = inputs.first().and_then(|input| *input) else {
        return report_error("APEX Rig: connect a skeleton on input 1.".to_string());
    };
    let Some(skeleton) = Skeleton::from_geometry(geometry) else {
        return report_error(
            "APEX Rig: input 1 is not a skeleton (connect a Skeleton node).".to_string(),
        );
    };
    let graph = match Graph::parse(text) {
        Ok(graph) => graph,
        Err(error) => return report_error(format!("APEX Rig: {error}.")),
    };
    let result = match evaluate(&graph, &skeleton, frame, 24.0) {
        Ok(result) => result,
        Err(error) => return report_error(format!("APEX Rig: {error}.")),
    };
    let pose = Pose {
        rotations: result.rotations.clone(),
        translations: vec![Vec3::ZERO; skeleton.joints.len()],
    };
    let mut out = skeleton_geometry(&skeleton, &pose, 0.07, None, None);
    out.detail_attributes
        .floats
        .insert("apex_nodes".to_string(), vec![graph.nodes.len() as f32]);
    out.detail_attributes
        .floats
        .insert("apex_steps".to_string(), vec![result.steps as f32]);
    out.detail_attributes
        .floats
        .insert("apex_outputs".to_string(), vec![result.outputs as f32]);
    out.detail_attributes
        .floats
        .insert("apex_frame".to_string(), vec![frame]);
    out.detail_attributes
        .floats
        .insert("rig_joints".to_string(), vec![skeleton.joints.len() as f32]);
    if let Ok(json) = serde_json::to_string(&pose) {
        out.detail_attributes
            .strings
            .insert("rig_pose".to_string(), vec![json]);
    }
    set_report(Report {
        nodes: graph.nodes.len(),
        steps: result.steps,
        outputs: result.outputs,
        error: None,
    });
    out
}

// ---- save and load -----------------------------------------------------------

/// Save graph text to `path` atomically. The browser build has no file
/// system: the graph still saves with the scene.
pub fn save(path: &str, graph: &Graph) -> Result<(), String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("APEX: give a file path to save to".to_string());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = std::path::Path::new(path);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
            && !parent.exists()
        {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("APEX: cannot create {}: {error}", parent.display()))?;
        }
        let temporary = path.with_extension("apex.tmp");
        std::fs::write(&temporary, graph.to_text())
            .map_err(|error| format!("APEX: cannot write {}: {error}", temporary.display()))?;
        std::fs::rename(&temporary, path)
            .map_err(|error| format!("APEX: cannot write {}: {error}", path.display()))?;
        Ok(())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = graph;
        Err(
            "APEX: saving to a file needs the desktop build; the graph still saves with the scene"
                .to_string(),
        )
    }
}

/// Load graph text from `path`.
pub fn load(path: &str) -> Result<Graph, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("APEX: give a file path to load from".to_string());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("APEX: cannot read {path}: {error}"))?;
        Graph::parse(&text).map_err(|error| format!("APEX: {path}: {error}"))
    }
    #[cfg(target_arch = "wasm32")]
    {
        Err("APEX: loading from a file needs the desktop build; the graph is stored in the scene parameter".to_string())
    }
}

/// A small rig graph for docs scenes and examples: a wave swings the root, a
/// second wave bends the middle joint and an IK node aims the tip joint at a
/// target.
pub fn demo_graph() -> Graph {
    let mut graph = Graph::default();
    let mut add = |kind: &str, pos: [f32; 2], values: Vec<f32>| -> u32 {
        let id = graph.add_node(kind, pos).expect("known kind");
        if let Some(node) = graph.node_mut(id) {
            for (slot, value) in values.into_iter().enumerate() {
                if slot < node.values.len() {
                    node.values[slot] = value;
                }
            }
        }
        id
    };
    let wave_z = add("Wave", [0.0, 0.0], vec![26.0, 0.35, 0.0, 2.0]);
    let bias = add("Constant", [0.0, 78.0], vec![0.0, 0.0, 12.0]);
    let add1 = add("Add", [172.0, 28.0], vec![]);
    let out1 = add("Output", [336.0, 28.0], vec![0.0]);
    let wave_x = add("Wave", [0.0, 160.0], vec![24.0, 0.22, 40.0, 0.0]);
    let out2 = add("Output", [336.0, 160.0], vec![1.0]);
    let target = add("Constant", [0.0, 250.0], vec![0.9, 1.9, 0.0]);
    let ik = add("IK", [172.0, 250.0], vec![2.0, 3.0]);
    let out3 = add("Output", [336.0, 250.0], vec![2.0]);
    let _ = graph.connect(wave_z, add1, 0);
    let _ = graph.connect(bias, add1, 1);
    let _ = graph.connect(add1, out1, 0);
    let _ = graph.connect(wave_x, out2, 0);
    let _ = graph.connect(target, ik, 0);
    let _ = graph.connect(ik, out3, 0);
    graph
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain() -> Skeleton {
        Skeleton::chain(4, 0.8, Vec3::ZERO, "j")
    }

    #[test]
    fn demo_graph_evaluates_waves_and_ik_on_the_skeleton() {
        let skeleton = chain();
        let graph = demo_graph();
        assert_eq!(graph.nodes.len(), 9);
        let at1 = evaluate(&graph, &skeleton, 1.0, 24.0).expect("evaluate frame 1");
        let at13 = evaluate(&graph, &skeleton, 13.0, 24.0).expect("evaluate frame 13");
        assert_eq!(at1.outputs, 3);
        assert_eq!(at1.steps, 9);
        // Root gets the wave plus the 12 degree bias on Z.
        assert!(at1.rotations[0].z > 10.0 && at1.rotations[0].z < 30.0);
        assert!(at13.rotations[0].z != at1.rotations[0].z);
        // Middle joint bends in X from the second wave.
        assert!(at1.rotations[1].x.abs() > 1.0);
        // Tip joint is aimed at the target by IK: its rest direction (0,1,0)
        // turns toward (0.9, 0.3, 0) from joint 2 at (0, 1.6, 0).
        assert!(at1.rotations[2].length() > 5.0);
        let mut pose = Pose::rest(4);
        pose.rotations = at1.rotations.clone();
        let worlds = skeleton.world_matrices(&pose);
        let tip = worlds[3].w_axis.truncate();
        // The chain moves away from the straight rest line.
        assert!(tip.distance(Vec3::new(0.0, 2.4, 0.0)) > 0.2);
        // Another frame gives another pose.
        assert_ne!(at1.rotations, at13.rotations);
    }

    #[test]
    fn graph_parse_round_trip_and_kind_defaults() {
        let graph = demo_graph();
        let text = graph.to_text();
        let parsed = Graph::parse(&text).expect("parse");
        assert_eq!(parsed, graph);
        assert!(Graph::parse("").expect("empty").nodes.is_empty());
        assert!(Graph::parse("{not json").is_err());
        for kind in KINDS {
            assert!(kind_inputs(kind) <= 2);
            let (labels, values) = kind_fields(kind);
            if !labels.is_empty() {
                assert_eq!(labels.len(), values.len(), "{kind} fields");
            }
        }
        let mut fresh = Graph::default();
        let id = fresh.add_node("Wave", [1.0, 2.0]).expect("wave");
        assert_eq!(id, 1);
        assert_eq!(fresh.node(id).unwrap().values.len(), 4);
        assert!(fresh.add_node("NoSuchKind", [0.0, 0.0]).is_err());
    }

    #[test]
    fn graph_connect_refuses_loops_self_wires_and_missing_nodes() {
        let mut graph = Graph::default();
        let a = graph.add_node("Constant", [0.0, 0.0]).unwrap();
        let b = graph.add_node("Add", [100.0, 0.0]).unwrap();
        let c = graph.add_node("Scale", [200.0, 0.0]).unwrap();
        assert!(graph.connect(a, b, 0).is_ok());
        assert!(graph.connect(b, c, 0).is_ok());
        // c -> b would close a loop (b already feeds c through inputs).
        let err = graph.connect(c, b, 1).unwrap_err();
        assert!(err.contains("loop"), "{err}");
        assert!(graph.connect(a, a, 0).is_err());
        assert!(graph.connect(99, b, 0).is_err());
        assert!(graph.disconnect(b, 0));
        assert!(!graph.disconnect(b, 0));
        assert!(graph.remove_node(a));
        assert!(!graph.remove_node(a));
    }

    #[test]
    fn evaluation_reports_missing_inputs_cycles_and_bad_joints() {
        let skeleton = chain();
        let mut graph = Graph::default();
        let add = graph.add_node("Add", [0.0, 0.0]).unwrap();
        let out = graph.add_node("Output", [100.0, 0.0]).unwrap();
        graph.connect(add, out, 0).unwrap();
        let err = evaluate(&graph, &skeleton, 1.0, 24.0).unwrap_err();
        assert!(err.contains("input 1 is not connected"), "{err}");
        // A hand-edited JSON cycle is caught by evaluation.
        let cyclic = Graph {
            nodes: vec![
                Node {
                    id: 1,
                    kind: "Add".into(),
                    inputs: vec![Some(2), None],
                    ..Default::default()
                },
                Node {
                    id: 2,
                    kind: "Scale".into(),
                    inputs: vec![Some(1)],
                    ..Default::default()
                },
            ],
        };
        let err = evaluate(&cyclic, &skeleton, 1.0, 24.0).unwrap_err();
        assert!(err.contains("cycle"), "{err}");
        // Bad joint indices are refused.
        let mut bad = Graph::default();
        let wave = bad.add_node("Wave", [0.0, 0.0]).unwrap();
        let output = bad.add_node("Output", [100.0, 0.0]).unwrap();
        bad.node_mut(output).unwrap().values = vec![9.0];
        bad.connect(wave, output, 0).unwrap();
        let err = evaluate(&bad, &skeleton, 1.0, 24.0).unwrap_err();
        assert!(err.contains("joint 9"), "{err}");
        let mut missing = Graph {
            nodes: vec![Node {
                id: 4,
                kind: "Constant".into(),
                ..Default::default()
            }],
        };
        missing.nodes[0].inputs = vec![Some(7)];
        let err = Graph::parse(&missing.to_text()).unwrap_err();
        assert!(err.contains("missing node 7"), "{err}");
        // Unknown kind in JSON.
        let text = r#"{"nodes":[{"id":1,"kind":"Mystery"}]}"#;
        assert!(Graph::parse(text).unwrap_err().contains("unknown kind"));
    }

    #[test]
    fn all_node_kinds_evaluate_to_expected_values() {
        let skeleton = chain();
        let mut graph = Graph::default();
        let c1 = graph.add_node("Constant", [0.0, 0.0]).unwrap();
        graph.node_mut(c1).unwrap().values = vec![1.0, 2.0, 3.0];
        let c2 = graph.add_node("Constant", [0.0, 80.0]).unwrap();
        graph.node_mut(c2).unwrap().values = vec![4.0, 5.0, 6.0];
        let add = graph.add_node("Add", [100.0, 0.0]).unwrap();
        graph.connect(c1, add, 0).unwrap();
        graph.connect(c2, add, 1).unwrap();
        let mul = graph.add_node("Multiply", [200.0, 0.0]).unwrap();
        graph.connect(add, mul, 0).unwrap();
        graph.connect(c2, mul, 1).unwrap();
        let scale = graph.add_node("Scale", [300.0, 0.0]).unwrap();
        graph.connect(mul, scale, 0).unwrap();
        graph.node_mut(scale).unwrap().values = vec![1.0, 1.0, 0.0];
        let rotate = graph.add_node("Rotate", [400.0, 0.0]).unwrap();
        graph.connect(scale, rotate, 0).unwrap();
        graph.node_mut(rotate).unwrap().values = vec![0.0, 0.0, 90.0];
        let output = graph.add_node("Output", [500.0, 0.0]).unwrap();
        graph.connect(rotate, output, 0).unwrap();
        graph.node_mut(output).unwrap().values = vec![1.0];
        let result = evaluate(&graph, &skeleton, 1.0, 24.0).unwrap();
        // (((1,2,3)+(4,5,6)) * (4,5,6)) = (20,35,54); scale Z to 0 -> (20,35,0);
        // rotate 90 degrees about Z -> (-35, 20, 0).
        let got = result.rotations[1];
        assert!(
            (got - Vec3::new(-35.0, 20.0, 0.0)).length() < 1e-3,
            "{got:?}"
        );
        // Joint reads a rest rotation; with a rotated rest joint it shows up.
        let mut tilted = chain();
        tilted.joints[0].rest_rot = Vec3::new(0.0, 0.0, 30.0);
        let mut reads = Graph::default();
        let joint = reads.add_node("Joint", [0.0, 0.0]).unwrap();
        reads.node_mut(joint).unwrap().values = vec![0.0];
        let out = reads.add_node("Output", [100.0, 0.0]).unwrap();
        reads.connect(joint, out, 0).unwrap();
        let result = evaluate(&reads, &tilted, 1.0, 24.0).unwrap();
        assert!((result.rotations[0].z - 30.0).abs() < 1e-3);
        // Wave axis selects the component and follows time.
        let mut wave = Graph::default();
        let w = wave.add_node("Wave", [0.0, 0.0]).unwrap();
        wave.node_mut(w).unwrap().values = vec![10.0, 0.25, 0.0, 1.0];
        let out = wave.add_node("Output", [100.0, 0.0]).unwrap();
        wave.connect(w, out, 0).unwrap();
        let at0 = evaluate(&wave, &skeleton, 0.0, 24.0).unwrap().rotations[0];
        let at24 = evaluate(&wave, &skeleton, 24.0, 24.0).unwrap().rotations[0];
        let at96 = evaluate(&wave, &skeleton, 96.0, 24.0).unwrap().rotations[0];
        assert!(at0.length() < 1e-5);
        // 0.25 Hz peaks after one second (frame 24) and returns to zero after
        // four seconds (frame 96).
        assert!(
            (at24.y - 10.0).abs() < 1e-3,
            "quarter cycle peaks +10: {at24:?}"
        );
        assert!(at96.length() < 1e-3, "full cycle returns to zero: {at96:?}");
        let at6 = evaluate(&wave, &skeleton, 6.0, 24.0).unwrap().rotations[0];
        assert!((at6.y - 10.0 * (std::f32::consts::FRAC_PI_8).sin()).abs() < 1e-3);
    }

    #[test]
    fn apex_rig_node_applies_the_graph_to_the_skeleton_geometry() {
        let skeleton = chain();
        let skeleton_geo = skeleton_geometry(&skeleton, &Pose::rest(4), 0.07, None, None);
        let values = Values(vec![
            crate::nodes::Value::Float(13.0),
            crate::nodes::Value::Text(demo_graph().to_text()),
            crate::nodes::Value::Bool(true),
        ]);
        let out = eval_apex_rig(&[Some(&skeleton_geo)], &values);
        assert!(last_error().is_none(), "{:?}", last_error());
        assert!(out.positions.iter().all(|point| point.is_finite()));
        assert_eq!(out.detail_attributes.floats["apex_nodes"], vec![9.0]);
        assert_eq!(out.detail_attributes.floats["apex_outputs"], vec![3.0]);
        let pose = rigging::pose_from_geometry(&out, 4);
        assert!(pose.rotations[0].length() > 1.0);
        assert!(out.detail_attributes.strings.contains_key("rig_pose"));
        let report = last_report().expect("report");
        assert!(report.error.is_none());
        assert_eq!(report.nodes, 9);
        // An empty graph is the rest pose.
        let rest_values = Values(vec![
            crate::nodes::Value::Float(1.0),
            crate::nodes::Value::Text(String::new()),
            crate::nodes::Value::Bool(true),
        ]);
        let rest = eval_apex_rig(&[Some(&skeleton_geo)], &rest_values);
        assert!(rigging::pose_from_geometry(&rest, 4).is_rest());
        // Missing input and broken graph report errors.
        let missing = eval_apex_rig(&[None], &values);
        assert!(missing.is_empty());
        assert!(last_error().is_some_and(|error| error.contains("input 1")));
        let broken = Values(vec![
            crate::nodes::Value::Float(1.0),
            crate::nodes::Value::Text("{broken".to_string()),
            crate::nodes::Value::Bool(true),
        ]);
        let out = eval_apex_rig(&[Some(&skeleton_geo)], &broken);
        assert!(out.is_empty());
        assert!(last_error().is_some_and(|error| error.contains("JSON")));
        assert!(last_report().and_then(|report| report.error).is_some());
    }

    #[test]
    fn save_and_load_round_trip_on_desktop_and_report_bad_paths() {
        let graph = demo_graph();
        let dir = std::env::temp_dir().join(format!("stream-apex-test-{}", std::process::id()));
        let path = dir.join("rig.apex.json");
        let path_text = path.to_string_lossy().to_string();
        #[cfg(not(target_arch = "wasm32"))]
        {
            save(&path_text, &graph).expect("save");
            let loaded = load(&path_text).expect("load");
            assert_eq!(loaded, graph);
            // Overwriting works through the temporary file.
            let mut changed = graph.clone();
            changed.nodes[0].values[0] = 99.0;
            save(&path_text, &changed).expect("save again");
            assert_eq!(load(&path_text).expect("load again"), changed);
            let _ = std::fs::remove_dir_all(&dir);
            assert!(load(&path_text).is_err());
        }
        assert!(save("  ", &graph).is_err());
        assert!(load("  ").is_err());
    }
}
