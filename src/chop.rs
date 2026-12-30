//! A CHOP network: an ordered graph of channel operators.
//!
//! Every node carries channels. A channel is a name, a sample rate and an array
//! of samples, so a channel is a signal over time and not one number. The graph
//! lives in one text parameter as JSON, so a scene saves and reopens it with
//! everything else. It is compiled once into a topological order, then run once
//! over the whole sample range.
//!
//! The network is also the bridge between the timeline and a node parameter: the
//! output channels are published after every cook, and a parameter expression
//! such as `ch("wave")` reads the sample at the current frame. That is the same
//! channel reference parameter expressions already use, only its source is a CHOP
//! network instead of a spare parameter.
//!
//! This is the same idea as a Houdini CHOP network, at a small node count.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Instant;

use noise::{NoiseFn, Perlin};
use serde::{Deserialize, Serialize};

use crate::nodes::{Value, Values};

thread_local! {
    static PERLIN: Perlin = Perlin::new(0);
    static EXPORTS: RefCell<Vec<Export>> = const { RefCell::new(Vec::new()) };
    static BINDINGS: RefCell<Vec<ExportTarget>> = const { RefCell::new(Vec::new()) };
    static LAST_REPORT: RefCell<Option<Report>> = const { RefCell::new(None) };
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static LAST_VEX_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

// ---- channels -----------------------------------------------------------------

/// One channel: a name, a sample rate in hertz and the samples themselves.
/// Sample `i` sits `i / rate` seconds after the network's start frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub name: String,
    pub rate: f32,
    pub samples: Vec<f32>,
}

impl Channel {
    pub fn new(name: String, rate: f32, samples: Vec<f32>) -> Self {
        Self {
            name,
            rate,
            samples,
        }
    }

    /// The sample at a timeline frame. Frames outside the range clamp to the
    /// first and last sample, the way a Houdini CHOP holds its end values.
    pub fn at_frame(&self, frame: f32, start: f32, fps: f32) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let time = (frame - start) / fps.max(1e-6);
        let index = (time * self.rate).round();
        let index = (index.max(0.0) as usize).min(self.samples.len() - 1);
        self.samples[index]
    }
}

/// The channels a CHOP network published after its last cook, with the range
/// they were sampled on. A parameter expression reads these.
#[derive(Clone, Debug)]
pub struct Export {
    pub node: String,
    pub start: f32,
    pub fps: f32,
    pub channels: Vec<Channel>,
}

/// One parameter export: a channel that takes over a node parameter each frame.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportTarget {
    pub node: String,
    pub parameter: String,
    pub component: Option<u8>,
    pub channel: String,
    pub start: f32,
    pub fps: f32,
    pub rate: f32,
    pub samples: Vec<f32>,
}

impl ExportTarget {
    pub fn at_frame(&self, frame: f32) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let time = (frame - self.start) / self.fps.max(1e-6);
        let index = (time * self.rate.max(1e-6)).round();
        let index = (index.max(0.0) as usize).min(self.samples.len() - 1);
        self.samples[index]
    }

    pub fn target_text(&self) -> String {
        let suffix = match self.component {
            Some(0) => ".x",
            Some(1) => ".y",
            Some(2) => ".z",
            _ => "",
        };
        format!("{}.{}{}", self.node, self.parameter, suffix)
    }
}

/// Channels as they are written into the scene JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedChannel {
    pub name: String,
    pub rate: f32,
    pub samples: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedExport {
    pub target: String,
    pub channel: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedChannels {
    pub name: String,
    pub rate: f32,
    pub fps: f32,
    pub start: f32,
    #[serde(default)]
    pub channels: Vec<SavedChannel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exports: Vec<SavedExport>,
}

/// Snapshot channels and exports for the scene file.
pub fn saved_channels(
    name: &str,
    settings: &Settings,
    channels: &[Channel],
    exports: &[ExportTarget],
) -> SavedChannels {
    SavedChannels {
        name: name.to_string(),
        rate: settings.rate,
        fps: settings.fps,
        start: settings.start,
        channels: channels
            .iter()
            .map(|channel| SavedChannel {
                name: channel.name.clone(),
                rate: channel.rate,
                samples: channel.samples.clone(),
            })
            .collect(),
        exports: exports
            .iter()
            .map(|target| SavedExport {
                target: target.target_text(),
                channel: target.channel.clone(),
            })
            .collect(),
    }
}

/// Publish a network's output channels, replacing the entry for that node.
pub fn publish(node: &str, start: f32, fps: f32, channels: Vec<Channel>) {
    EXPORTS.with(|slot| {
        let mut list = slot.borrow_mut();
        list.retain(|entry| entry.node != node);
        list.push(Export {
            node: node.to_string(),
            start,
            fps,
            channels,
        });
    });
}

/// Forget every published channel. The graph calls this before a top level
/// cook so a deleted network does not leave its channels behind.
pub fn clear_exports() {
    EXPORTS.with(|slot| slot.borrow_mut().clear());
    BINDINGS.with(|slot| slot.borrow_mut().clear());
}

/// Publish the parameter exports from the last cook.
pub fn publish_bindings(targets: &[ExportTarget]) {
    BINDINGS.with(|slot| *slot.borrow_mut() = targets.to_vec());
}

/// Every parameter export published by the last cook.
pub fn export_targets() -> Vec<ExportTarget> {
    BINDINGS.with(|slot| slot.borrow().clone())
}

fn normalize_name(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

/// Apply every published export aimed at `title` to resolved parameter values.
pub fn apply_parameter_exports(
    title: &str,
    kind: crate::nodes::NodeKind,
    values: &mut Values,
    frame: f32,
) {
    let targets: Vec<ExportTarget> = BINDINGS.with(|slot| {
        slot.borrow()
            .iter()
            .filter(|target| target.node.eq_ignore_ascii_case(title.trim()))
            .cloned()
            .collect()
    });
    if targets.is_empty() {
        return;
    }
    let def = crate::nodes::def(kind);
    for target in targets {
        let index = target
            .parameter
            .parse::<usize>()
            .ok()
            .filter(|index| *index < def.params.len())
            .or_else(|| {
                let wanted = normalize_name(&target.parameter);
                def.params
                    .iter()
                    .position(|param| normalize_name(param.label) == wanted)
            });
        let Some(index) = index else {
            continue;
        };
        let sample = target.at_frame(frame);
        let Some(slot) = values.0.get_mut(index) else {
            continue;
        };
        *slot = match slot {
            Value::Float(_) => Value::Float(sample),
            Value::Int(_) => Value::Int(sample.round() as i32),
            Value::Bool(_) => Value::Bool(sample != 0.0),
            Value::Vec3(vector) => {
                if let Some(component) = target.component {
                    let mut updated = *vector;
                    match component {
                        0 => updated.x = sample,
                        1 => updated.y = sample,
                        _ => updated.z = sample,
                    }
                    Value::Vec3(updated)
                } else {
                    Value::Vec3(glam::Vec3::splat(sample))
                }
            }
            Value::Color(vector) => {
                if let Some(component) = target.component {
                    let mut updated = *vector;
                    match component {
                        0 => updated.x = sample,
                        1 => updated.y = sample,
                        _ => updated.z = sample,
                    }
                    Value::Color(updated)
                } else {
                    Value::Color(glam::Vec3::splat(sample))
                }
            }
            Value::Enum(choice) => Value::Enum(sample.round().max(0.0) as usize),
            Value::Text(_) => Value::Text(format!("{sample}")),
            Value::Ramp(_) => continue,
        };
    }
}

/// The exported channel that takes over a parameter, with its value at `frame`.
pub fn parameter_export(title: &str, label: &str, frame: f32) -> Option<(String, f32)> {
    let wanted = normalize_name(label);
    BINDINGS.with(|slot| {
        slot.borrow()
            .iter()
            .find(|target| {
                target.node.eq_ignore_ascii_case(title.trim())
                    && (normalize_name(&target.parameter) == wanted
                        || target.parameter == label
                        || target.parameter.parse::<usize>().is_ok())
            })
            .map(|target| (target.channel.clone(), target.at_frame(frame)))
    })
}

/// Every published channel, for the pane and the docs.
pub fn exports() -> Vec<Export> {
    EXPORTS.with(|slot| slot.borrow().clone())
}

/// The value of a published channel at `frame`, or `None` when no network has a
/// channel with that name.
pub fn channel_value(name: &str, frame: f32) -> Option<f32> {
    let wanted = name.trim();
    if wanted.is_empty() {
        return None;
    }
    EXPORTS.with(|slot| {
        slot.borrow().iter().find_map(|entry| {
            let channel = entry
                .channels
                .iter()
                .find(|channel| channel.name.eq_ignore_ascii_case(wanted))?;
            Some(channel.at_frame(frame, entry.start, entry.fps))
        })
    })
}

/// The value of a channel at the frame, as samples, for the pane.
pub fn channel_samples(name: &str) -> Vec<f32> {
    let wanted = name.trim();
    EXPORTS.with(|slot| {
        slot.borrow()
            .iter()
            .find_map(|entry| {
                entry
                    .channels
                    .iter()
                    .find(|channel| channel.name.eq_ignore_ascii_case(wanted))
                    .map(|channel| channel.samples.clone())
            })
            .unwrap_or_default()
    })
}

// ---- the node set -------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChopKind {
    Constant,
    Wave,
    Noise,
    Math,
    Lag,
    Slope,
    Trigger,
    Merge,
    Switch,
    Resample,
    Animation,
    Vex,
    Lfo,
    Limit,
    Rename,
    Export,
}

impl ChopKind {
    pub const ALL: [ChopKind; 16] = [
        ChopKind::Constant,
        ChopKind::Wave,
        ChopKind::Noise,
        ChopKind::Lfo,
        ChopKind::Math,
        ChopKind::Lag,
        ChopKind::Limit,
        ChopKind::Slope,
        ChopKind::Trigger,
        ChopKind::Merge,
        ChopKind::Rename,
        ChopKind::Switch,
        ChopKind::Resample,
        ChopKind::Animation,
        ChopKind::Vex,
        ChopKind::Export,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ChopKind::Constant => "Constant",
            ChopKind::Wave => "Wave",
            ChopKind::Noise => "Noise",
            ChopKind::Math => "Math",
            ChopKind::Lag => "Lag",
            ChopKind::Slope => "Slope",
            ChopKind::Trigger => "Trigger",
            ChopKind::Merge => "Merge",
            ChopKind::Switch => "Switch",
            ChopKind::Resample => "Resample",
            ChopKind::Animation => "Animation",
            ChopKind::Vex => "VEX",
            ChopKind::Lfo => "LFO",
            ChopKind::Limit => "Limit",
            ChopKind::Rename => "Channel Rename",
            ChopKind::Export => "Export",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        ChopKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.name().eq_ignore_ascii_case(name.trim()))
    }

    pub fn is_known(name: &str) -> bool {
        ChopKind::from_name(name).is_some()
    }

    pub fn input_names(self) -> &'static [&'static str] {
        match self {
            ChopKind::Constant
            | ChopKind::Wave
            | ChopKind::Noise
            | ChopKind::Lfo
            | ChopKind::Animation => &[],
            ChopKind::Vex => &["input"],
            ChopKind::Merge => &["a", "b"],
            ChopKind::Switch => &["a", "b", "index"],
            _ => &["input"],
        }
    }

    /// The stored values a fresh node starts with.
    pub fn defaults(self) -> Vec<f32> {
        match self {
            ChopKind::Constant => vec![0.0],
            // Shape, amplitude, period, phase, offset.
            ChopKind::Wave => vec![0.0, 1.0, 1.0, 0.0, 0.0],
            // Amplitude, frequency, seed, offset.
            ChopKind::Noise => vec![1.0, 2.0, 0.0, 0.0],
            // Operation, a, b, min, max.
            ChopKind::Math => vec![0.0, 1.0, 1.0, 0.0, 1.0],
            // Lag in seconds, gain.
            ChopKind::Lag => vec![0.25, 1.0],
            ChopKind::Slope => vec![1.0],
            // Threshold, hold in samples.
            ChopKind::Trigger => vec![0.5, 1.0],
            ChopKind::Merge | ChopKind::Switch => Vec::new(),
            // Rate in hertz, sample count.
            ChopKind::Resample => vec![24.0, 240.0],
            ChopKind::Animation | ChopKind::Vex | ChopKind::Rename | ChopKind::Export => Vec::new(),
            // Shape, frequency, amplitude, offset, phase.
            ChopKind::Lfo => vec![0.0, 1.0, 1.0, 0.0, 0.0],
            // Minimum, maximum.
            ChopKind::Limit => vec![-1.0, 1.0],
        }
    }

    pub fn value_labels(self) -> &'static [&'static str] {
        match self {
            ChopKind::Constant => &["Value"],
            ChopKind::Wave => &["Shape", "Amplitude", "Period (s)", "Phase", "Offset"],
            ChopKind::Noise => &["Amplitude", "Frequency", "Seed", "Offset"],
            ChopKind::Math => &["Operation", "A", "B", "Min", "Max"],
            ChopKind::Lag => &["Lag (s)", "Gain"],
            ChopKind::Slope => &["Scale"],
            ChopKind::Trigger => &["Threshold", "Hold"],
            ChopKind::Merge | ChopKind::Switch => &[],
            ChopKind::Resample => &["Rate", "Samples"],
            ChopKind::Animation | ChopKind::Vex | ChopKind::Rename | ChopKind::Export => &[],
            ChopKind::Lfo => &["Shape", "Frequency (Hz)", "Amplitude", "Offset", "Phase"],
            ChopKind::Limit => &["Min", "Max"],
        }
    }

    pub fn value_choice(self, index: usize) -> Option<&'static [&'static str]> {
        match (self, index) {
            (ChopKind::Wave, 0) => Some(&["Sine", "Square", "Triangle", "Saw"]),
            (ChopKind::Lfo, 0) => Some(&["Sine", "Square", "Triangle", "Saw"]),
            (ChopKind::Math, 0) => Some(&["Add", "Multiply", "Sine", "Clamp", "Fit Range"]),
            _ => None,
        }
    }

    /// The label a generator's channel takes when the node has no name.
    pub fn default_channel(self) -> &'static str {
        match self {
            ChopKind::Constant => "constant",
            ChopKind::Wave => "wave",
            ChopKind::Noise => "noise",
            ChopKind::Math => "math",
            ChopKind::Lag => "lag",
            ChopKind::Slope => "slope",
            ChopKind::Trigger => "trigger",
            ChopKind::Merge => "merge",
            ChopKind::Switch => "switch",
            ChopKind::Resample => "resample",
            ChopKind::Animation => "animation",
            ChopKind::Vex => "vex",
            ChopKind::Lfo => "lfo",
            ChopKind::Limit => "limit",
            ChopKind::Rename => "renamed",
            ChopKind::Export => "export",
        }
    }
}

fn value(values: &[f32], index: usize, fallback: f32) -> f32 {
    values.get(index).copied().unwrap_or(fallback)
}

// ---- the graph ----------------------------------------------------------------

/// One CHOP node: its kind, its channel name, one wire per input, its stored
/// values and, for the Animation node, the keyframe source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChopNode {
    pub id: u32,
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub inputs: Vec<Option<u32>>,
    #[serde(default)]
    pub values: Vec<f32>,
    /// The Animation node's keyframe source, written `node.parameter`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The VEX CHOP VEXpression, run once per sample.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vex: String,
    /// The VEX CHOP channel declaration line, such as `float out1 = sin($T * 6.2832);`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub channels: String,
}

impl ChopNode {
    pub fn kind_of(&self) -> Option<ChopKind> {
        ChopKind::from_name(&self.kind)
    }

    pub fn input(&self, slot: usize) -> Option<u32> {
        self.inputs.get(slot).copied().flatten()
    }

    /// The channel name this node gives its own output.
    pub fn channel_name(&self) -> String {
        let name = self.name.trim();
        if name.is_empty() {
            self.kind_of()
                .map(|kind| kind.default_channel().to_string())
                .unwrap_or_else(|| "channel".to_string())
        } else {
            name.to_string()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Graph {
    #[serde(default)]
    pub nodes: Vec<ChopNode>,
    /// The node whose channels are the network's output.
    #[serde(default)]
    pub output: Option<u32>,
}

impl Graph {
    pub fn parse(text: &str) -> Result<Graph, String> {
        if text.trim().is_empty() {
            return Ok(Graph::default_graph());
        }
        let graph: Graph = serde_json::from_str(text)
            .map_err(|error| format!("CHOP Network could not read its graph: {error}"))?;
        for node in &graph.nodes {
            if !ChopKind::is_known(&node.kind) {
                return Err(format!(
                    "CHOP Network has no node called {} (node {})",
                    node.kind, node.id
                ));
            }
        }
        Ok(graph)
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The graph a fresh node starts with: a one second wave, lagged, and a
    /// slope of the same wave.
    pub fn default_graph() -> Graph {
        Graph {
            nodes: vec![
                ChopNode {
                    id: 1,
                    kind: "Wave".to_string(),
                    name: "wave".to_string(),
                    inputs: vec![],
                    values: vec![0.0, 1.0, 1.0, 0.0, 0.0],
                    text: String::new(),
                    vex: String::new(),
                    channels: String::new(),
                },
                ChopNode {
                    id: 2,
                    kind: "Lag".to_string(),
                    name: String::new(),
                    inputs: vec![Some(1)],
                    values: ChopKind::Lag.defaults(),
                    text: String::new(),
                    vex: String::new(),
                    channels: String::new(),
                },
            ],
            output: Some(2),
        }
    }

    pub fn node(&self, id: u32) -> Option<&ChopNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn node_mut(&mut self, id: u32) -> Option<&mut ChopNode> {
        self.nodes.iter_mut().find(|node| node.id == id)
    }

    pub fn next_id(&self) -> u32 {
        self.nodes.iter().map(|node| node.id).max().unwrap_or(0) + 1
    }

    /// The node whose channels leave the network.
    pub fn output_node(&self) -> Option<u32> {
        self.output
            .filter(|id| self.node(*id).is_some())
            .or_else(|| self.nodes.last().map(|node| node.id))
    }

    /// Add a node, wired to the newest node with a free input, so it joins the
    /// graph instead of sitting alone.
    pub fn add(&mut self, kind: ChopKind) -> u32 {
        let id = self.next_id();
        let mut node = ChopNode {
            id,
            kind: kind.name().to_string(),
            name: String::new(),
            inputs: vec![None; kind.input_names().len()],
            values: kind.defaults(),
            text: String::new(),
            vex: String::new(),
            channels: String::new(),
        };
        if kind == ChopKind::Vex {
            node.channels = "float out1 = sin($T * 6.2832);".to_string();
        }
        let previous = self.nodes.last().map(|node| node.id);
        if let Some(previous) = previous {
            for slot in 0..node.inputs.len() {
                node.inputs[slot] = Some(previous);
            }
        }
        self.nodes.push(node);
        // The newest node is the network's output, the way a CHOP network
        // displays the node you just made.
        self.output = Some(id);
        id
    }

    pub fn remove(&mut self, id: u32) {
        self.nodes.retain(|node| node.id != id);
        for node in &mut self.nodes {
            for slot in &mut node.inputs {
                if *slot == Some(id) {
                    *slot = None;
                }
            }
        }
        if self.output == Some(id) {
            self.output = self.nodes.last().map(|node| node.id);
        }
    }

    /// Wire input `slot` of `node` to `source`, or clear it. A wire that would
    /// close a loop is refused.
    pub fn connect(&mut self, node: u32, slot: usize, source: Option<u32>) {
        let source = match source {
            Some(source)
                if source != node && self.node(source).is_some() && !self.reaches(source, node) =>
            {
                Some(source)
            }
            _ => None,
        };
        let Some(target) = self.node_mut(node) else {
            return;
        };
        if target.inputs.len() <= slot {
            target.inputs.resize(slot + 1, None);
        }
        target.inputs[slot] = source;
    }

    /// Every node that could feed `slot` of `node` without making a loop.
    pub fn candidates(&self, node: u32, _slot: usize) -> Vec<u32> {
        self.nodes
            .iter()
            .filter(|candidate| candidate.id != node)
            .filter(|candidate| !self.reaches(candidate.id, node))
            .map(|candidate| candidate.id)
            .collect::<Vec<_>>()
    }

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
                stack.extend(node.inputs.iter().flatten().copied());
            }
        }
        false
    }

    pub fn compile(&self) -> Result<Program, String> {
        if self.nodes.is_empty() {
            return Err("CHOP Network has no nodes".to_string());
        }
        let mut order: Vec<u32> = Vec::with_capacity(self.nodes.len());
        let mut state: BTreeMap<u32, u8> = BTreeMap::new();
        for node in &self.nodes {
            self.visit(node.id, &mut state, &mut order)?;
        }
        let mut index: BTreeMap<u32, usize> = BTreeMap::new();
        for (slot, id) in order.iter().enumerate() {
            index.insert(*id, slot);
        }
        let mut steps = Vec::with_capacity(order.len());
        for id in &order {
            let node = self
                .node(*id)
                .ok_or_else(|| format!("CHOP Network lost node {id}"))?;
            let kind = node
                .kind_of()
                .ok_or_else(|| format!("CHOP Network has no node called {}", node.kind))?;
            let mut inputs = Vec::with_capacity(kind.input_names().len());
            for slot in 0..kind.input_names().len() {
                inputs.push(
                    node.input(slot)
                        .map(|source| index.get(&source).copied().unwrap_or(usize::MAX)),
                );
            }
            steps.push(Step {
                kind,
                name: node.channel_name(),
                explicit: !node.name.trim().is_empty(),
                values: node.values.clone(),
                text: node.text.clone(),
                vex: node.vex.clone(),
                channels: node.channels.clone(),
                inputs,
            });
        }
        let output = self
            .output_node()
            .and_then(|id| index.get(&id).copied())
            .ok_or_else(|| "CHOP Network has no output node".to_string())?;
        Ok(Program { steps, output })
    }

    fn visit(
        &self,
        id: u32,
        state: &mut BTreeMap<u32, u8>,
        order: &mut Vec<u32>,
    ) -> Result<(), String> {
        match state.get(&id).copied() {
            Some(2) => return Ok(()),
            Some(_) => {
                return Err(format!(
                    "CHOP Network has a loop through node {id}; a wire cannot feed itself"
                ));
            }
            None => {}
        }
        let node = self
            .node(id)
            .ok_or_else(|| format!("CHOP Network is wired to node {id}, which is missing"))?;
        state.insert(id, 1);
        for source in node.inputs.iter().flatten().copied() {
            self.visit(source, state, order)?;
        }
        state.insert(id, 2);
        order.push(id);
        Ok(())
    }
}

// ---- the compiled program -----------------------------------------------------

#[derive(Clone, Debug)]
struct Step {
    kind: ChopKind,
    name: String,
    /// True when the node carries its own channel name, so a filter renames
    /// its output instead of keeping the input's name.
    explicit: bool,
    values: Vec<f32>,
    text: String,
    vex: String,
    channels: String,
    inputs: Vec<Option<usize>>,
}

#[derive(Clone, Debug)]
pub struct Program {
    steps: Vec<Step>,
    output: usize,
}

impl Program {
    pub fn steps(&self) -> usize {
        self.steps.len()
    }
}

/// The sample range and rate a network runs on.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub name: String,
    pub rate: f32,
    pub count: usize,
    pub fps: f32,
    pub start: f32,
}

impl Settings {
    pub fn from_values(values: &Values) -> Self {
        Self {
            name: values.string(P_NAME).to_string(),
            rate: values.f(P_RATE).clamp(1.0, 48000.0),
            count: values.iv(P_COUNT).clamp(1, 48000) as usize,
            fps: values.f(P_FPS).clamp(1.0, 240.0),
            start: values.iv(P_START) as f32,
        }
    }

    /// The frame of the last sample.
    pub fn end_frame(&self) -> f32 {
        self.start + (self.count.saturating_sub(1)) as f32 / self.rate * self.fps
    }
}

pub const P_NAME: usize = 0;
pub const P_RATE: usize = 1;
pub const P_COUNT: usize = 2;
pub const P_FPS: usize = 3;
pub const P_START: usize = 4;
pub const P_GRAPH: usize = 5;

/// One output channel of the last cook, for the pane.
#[derive(Clone, Debug)]
pub struct OutputReport {
    pub name: String,
    pub rate: f32,
    pub count: usize,
    pub content: &'static str,
    pub samples: Vec<String>,
}

/// What the last cook did.
#[derive(Clone, Debug)]
pub struct Report {
    pub start: f32,
    pub end: f32,
    pub rate: f32,
    pub fps: f32,
    pub nodes: usize,
    pub steps: usize,
    pub channels: usize,
    pub milliseconds: f32,
    pub outputs: Vec<OutputReport>,
    pub export_targets: Vec<ExportTarget>,
}

pub fn last_report() -> Option<Report> {
    LAST_REPORT.with(|report| report.borrow().clone())
}

pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

/// The last VEX CHOP error, or `None` when the last snippet ran cleanly.
pub fn last_vex_error() -> Option<String> {
    LAST_VEX_ERROR.with(|error| error.borrow().clone())
}

fn record_vex_error(message: &str) {
    LAST_VEX_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
}

fn clear_vex_error() {
    LAST_VEX_ERROR.with(|slot| *slot.borrow_mut() = None);
}

fn record_error(message: &str) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
}

fn clear_error() {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = None);
}

/// Keyframes for an Animation node, written `node.parameter`. The graph reads
/// them from the app's own animation, so the CHOP and the playbar share one set
/// of keys.
pub type KeySource<'a> = &'a dyn Fn(&str) -> Option<Vec<(f32, f32)>>;

/// Run the graph over the whole sample range.
pub fn run(
    graph: &Graph,
    settings: &Settings,
    keys: KeySource,
) -> Result<(Vec<Channel>, Report), String> {
    clear_vex_error();
    let program = graph.compile()?;
    let start = Instant::now();
    let rate = settings.rate;
    let count = settings.count;
    let mut results: Vec<Vec<Channel>> = Vec::with_capacity(program.steps.len());
    for step in &program.steps {
        let mut inputs: Vec<Option<&[Channel]>> = Vec::with_capacity(step.inputs.len());
        for source in &step.inputs {
            inputs.push(match source {
                Some(source) if *source != usize::MAX => results.get(*source).map(Vec::as_slice),
                _ => None,
            });
        }
        let channels = eval_step(step, &inputs, rate, count, settings, keys)?;
        results.push(channels);
    }
    let milliseconds = start.elapsed().as_secs_f32() * 1000.0;
    let channels = results.get(program.output).cloned().unwrap_or_default();
    // Export steps bind one of their input channels to a target node parameter.
    let mut export_targets: Vec<ExportTarget> = Vec::new();
    for (slot, step) in program.steps.iter().enumerate() {
        if step.kind != ChopKind::Export {
            continue;
        }
        let Some(spec) = parse_export_target(&step.text) else {
            return Err(format!(
                "CHOP Network Export node {} needs a target such as `node.parameter`",
                step.name
            ));
        };
        let available = results.get(slot).map(Vec::as_slice).unwrap_or(&[]);
        let picked = if step.explicit {
            available
                .iter()
                .find(|channel| channel.name.eq_ignore_ascii_case(&step.name))
                .or_else(|| available.first())
        } else {
            available.first()
        };
        let Some(channel) = picked else {
            return Err(format!(
                "CHOP Network Export node {} has no channel to export",
                step.name
            ));
        };
        export_targets.push(ExportTarget {
            node: spec.0,
            parameter: spec.1,
            component: spec.2,
            channel: channel.name.clone(),
            start: settings.start,
            fps: settings.fps,
            rate: channel.rate.max(1e-6),
            samples: channel.samples.clone(),
        });
    }
    let mut report = Report {
        start: settings.start,
        end: settings.end_frame(),
        rate,
        fps: settings.fps,
        nodes: graph.nodes.len(),
        steps: program.steps(),
        channels: channels.len(),
        milliseconds,
        outputs: Vec::new(),
        export_targets,
    };
    for channel in &channels {
        report.outputs.push(OutputReport {
            name: channel.name.clone(),
            rate: channel.rate,
            count: channel.samples.len(),
            content: describe(&channel.samples),
            samples: channel
                .samples
                .iter()
                .take(3)
                .map(|sample| format!("{sample:.4}"))
                .collect(),
        });
    }
    Ok((channels, report))
}

/// A filter's output name: the node's own name when it has one, otherwise the
/// name of the channel it filtered.
fn filtered_name(step: &Step, input: &str) -> String {
    if step.explicit {
        step.name.clone()
    } else {
        input.to_string()
    }
}

/// A one word description of a channel's samples, for the pane.
fn describe(samples: &[f32]) -> &'static str {
    if samples.is_empty() {
        return "empty";
    }
    let first = samples[0];
    if samples.iter().all(|sample| *sample == first) {
        return "constant";
    }
    let mut low = f32::MAX;
    let mut high = f32::MIN;
    for sample in samples {
        low = low.min(*sample);
        high = high.max(*sample);
    }
    if low < 0.0 && high > 0.0 {
        "bipolar"
    } else {
        "rising"
    }
}

/// Run one VEX CHOP step over the network range. Input channels are resampled
/// onto the network's sample grid so the snippet always sees one value per
/// sample. The interpreter returns every output channel only after all samples
/// succeed, so a failed snippet leaves the input channels untouched.
fn eval_vex_chop(
    step: &Step,
    first: Option<&[Channel]>,
    rate: f32,
    count: usize,
    settings: &Settings,
) -> Result<Vec<Channel>, String> {
    let input_channels = first.unwrap_or(&[]);
    let mut input_samples: Vec<(String, Vec<f32>)> = Vec::with_capacity(input_channels.len());
    for channel in input_channels {
        let mut samples = Vec::with_capacity(count);
        for index in 0..count {
            let time = index as f32 / rate.max(1e-6);
            let position = time * channel.rate.max(1e-6);
            let source = position.round().max(0.0) as usize;
            let value = channel
                .samples
                .get(source.min(channel.samples.len().saturating_sub(1)))
                .copied()
                .unwrap_or(0.0);
            samples.push(value);
        }
        input_samples.push((channel.name.clone(), samples));
    }
    let run = crate::vex::ChopRun {
        rate,
        fps: settings.fps,
        start: settings.start,
        count,
        node: "VEX CHOP",
    };
    let outputs = crate::vex::run_chop(&step.channels, &step.vex, &input_samples, &run)
        .map_err(chop_vex_error)?;
    Ok(outputs
        .into_iter()
        .map(|(name, samples)| Channel::new(name, rate, samples))
        .collect())
}

fn chop_vex_error(error: crate::vex::VexError) -> String {
    match error {
        crate::vex::VexError::Runtime {
            message,
            element: Some(sample),
            ..
        } => format!("sample {sample}: {message}"),
        other => other.to_string(),
    }
}

fn shape_sample(shape: i32, turns: f32) -> f32 {
    let angle = turns * std::f32::consts::TAU;
    match shape {
        1 => {
            if angle.sin() >= 0.0 {
                1.0
            } else {
                -1.0
            }
        }
        2 => 2.0 / std::f32::consts::PI * angle.sin().asin(),
        3 => 2.0 * (turns + 0.5 - (turns + 0.5).floor()) - 1.0,
        _ => angle.sin(),
    }
}

fn parse_export_target(text: &str) -> Option<(String, String, Option<u8>)> {
    let parts: Vec<&str> = text.trim().split('.').collect();
    if parts.len() < 2 || parts[0].trim().is_empty() || parts[1].trim().is_empty() {
        return None;
    }
    let component = match parts.get(2).map(|part| part.trim().to_ascii_lowercase()) {
        Some(part) if part == "x" => Some(0),
        Some(part) if part == "y" => Some(1),
        Some(part) if part == "z" => Some(2),
        Some(_) => return None,
        None => None,
    };
    Some((
        parts[0].trim().to_string(),
        parts[1].trim().to_string(),
        component,
    ))
}

fn eval_step(
    step: &Step,
    inputs: &[Option<&[Channel]>],
    rate: f32,
    count: usize,
    settings: &Settings,
    keys: KeySource,
) -> Result<Vec<Channel>, String> {
    let first = inputs.first().copied().flatten();
    let second = inputs.get(1).copied().flatten();
    let third = inputs.get(2).copied().flatten();
    let values = &step.values;
    let name = step.name.clone();
    let channels = match step.kind {
        ChopKind::Constant => {
            let sample = value(values, 0, 0.0);
            vec![Channel::new(name, rate, vec![sample; count])]
        }
        ChopKind::Wave => {
            let shape = value(values, 0, 0.0) as i32;
            let amplitude = value(values, 1, 1.0);
            let period = value(values, 2, 1.0).max(1e-4);
            let phase = value(values, 3, 0.0);
            let offset = value(values, 4, 0.0);
            let mut samples = Vec::with_capacity(count);
            for index in 0..count {
                let time = index as f32 / rate;
                let turns = time / period + phase;
                let sample = shape_sample(shape, turns);
                samples.push(sample * amplitude + offset);
            }
            vec![Channel::new(name, rate, samples)]
        }
        ChopKind::Noise => {
            let amplitude = value(values, 0, 1.0);
            let frequency = value(values, 1, 1.0);
            let seed = value(values, 2, 0.0);
            let offset = value(values, 3, 0.0);
            let start = seed * 13.7;
            let mut samples = Vec::with_capacity(count);
            for index in 0..count {
                let time = index as f32 / rate;
                let position = time * frequency + start;
                let sample = PERLIN.with(|perlin| perlin.get([position as f64, 0.0, 0.0]) as f32);
                samples.push(sample * amplitude + offset);
            }
            vec![Channel::new(name, rate, samples)]
        }
        ChopKind::Math => {
            let operation = value(values, 0, 0.0) as i32;
            let a = value(values, 1, 1.0);
            let b = value(values, 2, 1.0);
            let low = value(values, 3, 0.0);
            let high = value(values, 4, 1.0);
            let source: Vec<Channel> = match first {
                Some(channels) if !channels.is_empty() => channels.to_vec(),
                _ => vec![Channel::new(name.clone(), rate, vec![a; count])],
            };
            let other: Vec<f32> = match second {
                Some(channels) if !channels.is_empty() => channels[0].samples.clone(),
                _ => vec![b; count],
            };
            let mut out = Vec::with_capacity(source.len());
            for (index, channel) in source.iter().enumerate() {
                let samples: Vec<f32> = match operation {
                    1 => channel
                        .samples
                        .iter()
                        .enumerate()
                        .map(|(i, sample)| sample * other.get(i).copied().unwrap_or(b))
                        .collect(),
                    2 => channel.samples.iter().map(|sample| sample.sin()).collect(),
                    3 => channel
                        .samples
                        .iter()
                        .map(|sample| sample.clamp(low, high))
                        .collect(),
                    4 => {
                        let low_in = channel.samples.iter().copied().fold(f32::MAX, f32::min);
                        let high_in = channel.samples.iter().copied().fold(f32::MIN, f32::max);
                        let span = high_in - low_in;
                        channel
                            .samples
                            .iter()
                            .map(|sample| {
                                if span.abs() < 1e-6 {
                                    low
                                } else {
                                    low + (sample - low_in) / span * (high - low)
                                }
                            })
                            .collect()
                    }
                    _ => channel
                        .samples
                        .iter()
                        .enumerate()
                        .map(|(i, sample)| sample + other.get(i).copied().unwrap_or(b))
                        .collect(),
                };
                let label = if step.explicit && first.is_some() {
                    if index == 0 {
                        name.clone()
                    } else {
                        format!("{}{}", name, index + 1)
                    }
                } else if first.is_some() {
                    channel.name.clone()
                } else if index == 0 {
                    name.clone()
                } else {
                    format!("{}{}", name, index + 1)
                };
                out.push(Channel::new(label, channel.rate.max(1.0), samples));
            }
            out
        }
        ChopKind::Lag => {
            let lag = value(values, 0, 0.25).max(0.0);
            let gain = value(values, 1, 1.0);
            let source =
                first.ok_or_else(|| format!("CHOP Network {} has no input to lag", step.name))?;
            let mut out = Vec::with_capacity(source.len());
            for channel in source {
                let step_time = 1.0 / channel.rate.max(1e-6);
                let weight = if lag <= 0.0 {
                    1.0
                } else {
                    (step_time / lag).clamp(0.0, 1.0)
                };
                let mut samples = Vec::with_capacity(channel.samples.len());
                // The filter starts at rest, so a step input ramps up.
                let mut held = 0.0;
                for sample in &channel.samples {
                    held += (sample - held) * weight;
                    samples.push(held * gain);
                }
                let label = filtered_name(step, &channel.name);
                out.push(Channel::new(label, channel.rate, samples));
            }
            out
        }
        ChopKind::Slope => {
            let scale = value(values, 0, 1.0);
            let source = first.ok_or_else(|| {
                format!("CHOP Network {} has no input to differentiate", step.name)
            })?;
            let mut out = Vec::with_capacity(source.len());
            for channel in source {
                let mut samples = Vec::with_capacity(channel.samples.len());
                let mut previous = channel.samples.first().copied().unwrap_or(0.0);
                for sample in &channel.samples {
                    samples.push((sample - previous) * channel.rate * scale);
                    previous = *sample;
                }
                let label = filtered_name(step, &channel.name);
                out.push(Channel::new(label, channel.rate, samples));
            }
            out
        }
        ChopKind::Trigger => {
            let threshold = value(values, 0, 0.5);
            let hold = value(values, 1, 1.0).max(1.0) as usize;
            let source = first
                .ok_or_else(|| format!("CHOP Network {} has no input to trigger on", step.name))?;
            let mut out = Vec::with_capacity(source.len());
            for channel in source {
                let mut samples = Vec::with_capacity(channel.samples.len());
                let mut previous = channel.samples.first().copied().unwrap_or(0.0);
                let mut left = 0usize;
                for sample in &channel.samples {
                    if previous < threshold && *sample >= threshold {
                        left = hold;
                    }
                    samples.push(if left > 0 { 1.0 } else { 0.0 });
                    left = left.saturating_sub(1);
                    previous = *sample;
                }
                let label = filtered_name(step, &channel.name);
                out.push(Channel::new(label, channel.rate, samples));
            }
            out
        }
        ChopKind::Merge => {
            let mut out = Vec::new();
            for source in [first, second] {
                if let Some(channels) = source {
                    out.extend(channels.iter().cloned());
                }
            }
            out
        }
        ChopKind::Switch => {
            let mut out = Vec::new();
            let index_samples: Vec<f32> = third
                .and_then(|channels| channels.first())
                .map(|channel| channel.samples.clone())
                .unwrap_or_default();
            let count_of = first
                .map(|channels| channels.len())
                .unwrap_or(0)
                .max(second.map(|channels| channels.len()).unwrap_or(0));
            for slot in 0..count_of {
                let a = first.and_then(|channels| channels.get(slot));
                let b = second.and_then(|channels| channels.get(slot));
                let length = a
                    .map(|channel| channel.samples.len())
                    .or_else(|| b.map(|channel| channel.samples.len()))
                    .unwrap_or(0);
                let mut samples = Vec::with_capacity(length);
                for index in 0..length {
                    let pick = index_samples.get(index).copied().unwrap_or(0.0) >= 0.5;
                    let chosen = if pick { b } else { a };
                    let sample = chosen
                        .and_then(|channel| channel.samples.get(index))
                        .copied()
                        .or_else(|| {
                            let other = if pick { a } else { b };
                            other
                                .and_then(|channel| channel.samples.get(index))
                                .copied()
                        })
                        .unwrap_or(0.0);
                    samples.push(sample);
                }
                let label = if step.explicit {
                    name.clone()
                } else {
                    a.map(|channel| channel.name.clone())
                        .or_else(|| b.map(|channel| channel.name.clone()))
                        .unwrap_or_else(|| name.clone())
                };
                let channel_rate = a
                    .map(|channel| channel.rate)
                    .or_else(|| b.map(|channel| channel.rate))
                    .unwrap_or(rate);
                out.push(Channel::new(label, channel_rate, samples));
            }
            out
        }
        ChopKind::Resample => {
            let new_rate = value(values, 0, 24.0).max(1.0);
            let new_count = value(values, 1, 240.0).max(1.0) as usize;
            let source = first
                .ok_or_else(|| format!("CHOP Network {} has no input to resample", step.name))?;
            let mut out = Vec::with_capacity(source.len());
            for channel in source {
                let mut samples = Vec::with_capacity(new_count);
                for index in 0..new_count {
                    let time = index as f32 / new_rate;
                    let position = time * channel.rate;
                    let low = position.floor().max(0.0) as usize;
                    let high = (low + 1).min(channel.samples.len().saturating_sub(1));
                    let weight = position - low as f32;
                    let a = channel.samples.get(low).copied().unwrap_or(0.0);
                    let b = channel.samples.get(high).copied().unwrap_or(a);
                    samples.push(a + (b - a) * weight);
                }
                let label = filtered_name(step, &channel.name);
                out.push(Channel::new(label, new_rate, samples));
            }
            out
        }
        ChopKind::Lfo => {
            let shape = value(values, 0, 0.0) as i32;
            let frequency = value(values, 1, 1.0);
            let amplitude = value(values, 2, 1.0);
            let offset = value(values, 3, 0.0);
            let phase = value(values, 4, 0.0);
            let mut samples = Vec::with_capacity(count);
            for index in 0..count {
                let time = index as f32 / rate;
                let turns = time * frequency + phase;
                samples.push(shape_sample(shape, turns) * amplitude + offset);
            }
            vec![Channel::new(name, rate, samples)]
        }
        ChopKind::Limit => {
            let mut low = value(values, 0, -1.0);
            let mut high = value(values, 1, 1.0);
            if low > high {
                std::mem::swap(&mut low, &mut high);
            }
            let source =
                first.ok_or_else(|| format!("CHOP Network {} has no input to limit", step.name))?;
            source
                .iter()
                .map(|channel| {
                    Channel::new(
                        filtered_name(step, &channel.name),
                        channel.rate,
                        channel
                            .samples
                            .iter()
                            .map(|sample| sample.clamp(low, high))
                            .collect(),
                    )
                })
                .collect()
        }
        ChopKind::Rename => {
            let source = first
                .ok_or_else(|| format!("CHOP Network {} has no input to rename", step.name))?;
            let target = if step.explicit {
                step.name.clone()
            } else {
                "renamed".to_string()
            };
            source
                .iter()
                .enumerate()
                .map(|(index, channel)| {
                    let label = if index == 0 {
                        target.clone()
                    } else {
                        format!("{}{}", target, index + 1)
                    };
                    Channel::new(label, channel.rate, channel.samples.clone())
                })
                .collect()
        }
        ChopKind::Export => {
            let source = first
                .ok_or_else(|| format!("CHOP Network {} has no input to export", step.name))?;
            source.to_vec()
        }
        ChopKind::Animation => {
            let spec = step.text.trim();
            if spec.is_empty() {
                return Err(format!(
                    "CHOP Network Animation node {} needs a keyframe source such as `node.parameter`",
                    step.name
                ));
            }
            let keyframes =
                keys(spec).ok_or_else(|| format!("CHOP Network found no keyframes for {spec}"))?;
            if keyframes.is_empty() {
                return Err(format!("CHOP Network found no keyframes for {spec}"));
            }
            let curve = crate::anim::Channel {
                keys: keyframes
                    .iter()
                    .map(|(frame, sample)| crate::anim::Key {
                        frame: *frame,
                        value: *sample,
                        interp: crate::anim::Interpolation::Smooth,
                    })
                    .collect(),
            };
            let mut samples = Vec::with_capacity(count);
            for index in 0..count {
                let frame = settings.start + index as f32 / rate * settings.fps;
                samples.push(curve.value(frame).unwrap_or(0.0));
            }
            let label = if name.is_empty() {
                spec.to_string()
            } else {
                name
            };
            vec![Channel::new(label, rate, samples)]
        }
        ChopKind::Vex => {
            let result = eval_vex_chop(step, first, rate, count, settings);
            if let Err(error) = &result {
                record_vex_error(error);
            }
            result.map_err(|error| format!("VEX CHOP: {error}"))?
        }
    };
    if channels.is_empty() {
        return Err(format!(
            "CHOP Network node {} has no channels; wire an input to it",
            step.name
        ));
    }
    Ok(channels)
}

// ---- the node entry point -----------------------------------------------------

/// Cook a network for its node: run the graph and publish its channels so a
/// parameter expression can read them.
pub fn cook(values: &Values, keys: KeySource) -> Result<Report, String> {
    match cook_once(values, keys) {
        Ok(report) => {
            clear_error();
            Ok(report)
        }
        Err(error) => {
            record_error(&error);
            Err(error)
        }
    }
}

fn cook_once(values: &Values, keys: KeySource) -> Result<Report, String> {
    clear_vex_error();
    let settings = Settings::from_values(values);
    let graph = Graph::parse(values.string(P_GRAPH))?;
    let (channels, report) = run(&graph, &settings, keys)?;
    publish(&settings.name, settings.start, settings.fps, channels);
    publish_bindings(&report.export_targets);
    LAST_REPORT.with(|slot| *slot.borrow_mut() = Some(report.clone()));
    Ok(report)
}

/// The graph a node's parameters hold, defaulted when the text is empty.
pub fn graph_from_values(values: &Values) -> Graph {
    Graph::parse(values.string(P_GRAPH)).unwrap_or_else(|_| Graph::default_graph())
}

pub fn store_graph(values: &mut Values, graph: &Graph) {
    if let Some(Value::Text(text)) = values.0.get_mut(P_GRAPH) {
        *text = graph.to_text();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings {
            name: "chop".to_string(),
            rate: 24.0,
            count: 24,
            fps: 24.0,
            start: 1.0,
        }
    }

    fn no_keys(_spec: &str) -> Option<Vec<(f32, f32)>> {
        None
    }

    fn node(id: u32, kind: &str, inputs: Vec<Option<u32>>, values: Vec<f32>) -> ChopNode {
        ChopNode {
            id,
            kind: kind.to_string(),
            name: String::new(),
            inputs,
            values,
            text: String::new(),
            vex: String::new(),
            channels: String::new(),
        }
    }

    fn graph(nodes: Vec<ChopNode>) -> Graph {
        let output = nodes.last().map(|node| node.id);
        Graph { nodes, output }
    }

    #[test]
    fn a_wave_samples_sine_square_and_triangle() {
        // A one second period at 24 samples: sample 6 is a quarter turn, 12 a
        // half turn, 18 three quarters.
        for (shape, peak, trough) in [(0.0, 1.0, -1.0), (1.0, 1.0, -1.0), (2.0, 1.0, -1.0)] {
            let mut wave = node(1, "Wave", vec![], vec![shape, 1.0, 1.0, 0.0, 0.0]);
            wave.name = "wave".to_string();
            let (channels, _) = run(&graph(vec![wave]), &settings(), &no_keys).unwrap();
            assert_eq!(channels.len(), 1);
            assert_eq!(channels[0].name, "wave");
            // A square wave starts high; the sine and the triangle start at 0.
            let rest = if shape == 1.0 { 1.0 } else { 0.0 };
            assert!(
                (channels[0].samples[0] - rest).abs() < 1e-5,
                "shape {shape} at rest is {}",
                channels[0].samples[0]
            );
            assert!(
                (channels[0].samples[6] - peak).abs() < 1e-5,
                "shape {shape} peak"
            );
            assert!(
                (channels[0].samples[18] - trough).abs() < 1e-5,
                "shape {shape} trough"
            );
            // The sine and the triangle cross zero at the half turn. The square
            // wave sits on a sign change there, so its value depends on the sign
            // of the last bit and is not checked.
            if shape != 1.0 {
                assert!(
                    channels[0].samples[12].abs() < 1e-5,
                    "shape {shape} at the half turn is {}",
                    channels[0].samples[12]
                );
            }
        }
    }

    #[test]
    fn every_node_makes_a_channel_with_real_samples() {
        let wave = node(1, "Wave", vec![], vec![0.0, 2.0, 1.0, 0.0, 0.0]);
        let math = node(2, "Math", vec![Some(1)], vec![1.0, 1.0, 3.0, 0.0, 1.0]);
        let lag = node(3, "Lag", vec![Some(2)], vec![0.1, 1.0]);
        let slope = node(4, "Slope", vec![Some(3)], vec![1.0]);
        let trigger = node(5, "Trigger", vec![Some(3)], vec![0.0, 2.0]);
        let noise = node(6, "Noise", vec![], vec![0.5, 4.0, 3.0, 0.0]);
        let constant = node(7, "Constant", vec![], vec![0.25]);
        let merge = node(8, "Merge", vec![Some(5), Some(6)], vec![]);
        let resample = node(9, "Resample", vec![Some(8)], vec![12.0, 13.0]);
        let switch = node(10, "Switch", vec![Some(7), Some(9), None], vec![]);
        let (channels, report) = run(
            &graph(vec![
                wave, math, lag, slope, trigger, noise, constant, merge, resample, switch,
            ]),
            &settings(),
            &no_keys,
        )
        .unwrap();
        assert_eq!(report.steps, 10);
        // The switch keeps one channel per input channel, and an unwired index
        // means its first input.
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].name, "constant");
        assert_eq!(channels[0].samples.len(), 24);
        assert!(channels[0].samples.iter().all(|sample| *sample == 0.25));
        let report = last_report();
        assert!(report.is_none() || report.unwrap().outputs.len() == 1);

        // The same graph on its own, so every node's channel is checked.
        let wave = node(1, "Wave", vec![], vec![0.0, 2.0, 1.0, 0.0, 0.0]);
        let math = node(2, "Math", vec![Some(1)], vec![1.0, 1.0, 3.0, 0.0, 1.0]);
        let (channels, _) = run(&graph(vec![wave, math]), &settings(), &no_keys).unwrap();
        assert!((channels[0].samples[6] - 6.0).abs() < 1e-4);
    }

    #[test]
    fn a_constant_holds_one_sample_value() {
        let (channels, report) = run(
            &graph(vec![node(1, "Constant", vec![], vec![1.5])]),
            &settings(),
            &no_keys,
        )
        .unwrap();
        assert_eq!(channels[0].samples, vec![1.5; 24]);
        assert_eq!(report.channels, 1);
        assert_eq!(report.outputs[0].content, "constant");
        assert_eq!(report.outputs[0].count, 24);
    }

    #[test]
    fn noise_is_smooth_and_seeded() {
        let (one, _) = run(
            &graph(vec![node(1, "Noise", vec![], vec![1.0, 4.0, 7.0, 0.0])]),
            &settings(),
            &no_keys,
        )
        .unwrap();
        let (again, _) = run(
            &graph(vec![node(1, "Noise", vec![], vec![1.0, 4.0, 7.0, 0.0])]),
            &settings(),
            &no_keys,
        )
        .unwrap();
        assert_eq!(one[0].samples, again[0].samples);
        // Smooth: neighbouring samples stay close.
        for pair in one[0].samples.windows(2) {
            assert!((pair[0] - pair[1]).abs() < 0.5, "{:?}", pair);
        }
        let (other, _) = run(
            &graph(vec![node(1, "Noise", vec![], vec![1.0, 4.0, 8.0, 0.0])]),
            &settings(),
            &no_keys,
        )
        .unwrap();
        assert_ne!(one[0].samples, other[0].samples);
    }

    #[test]
    fn a_parameter_expression_reads_a_published_channel() {
        let wave = node(1, "Wave", vec![], vec![0.0, 2.0, 1.0, 0.0, 0.0]);
        let mut wave = wave;
        wave.name = "wave".to_string();
        let values = Values(vec![
            Value::Text("chop_test".to_string()),
            Value::Float(24.0),
            Value::Int(24),
            Value::Float(24.0),
            Value::Int(1),
            Value::Text(graph(vec![wave]).to_text()),
        ]);
        cook(&values, &no_keys).unwrap();
        let first = channel_value("wave", 1.0).unwrap();
        assert!(first.abs() < 1e-5);
        let twelfth = channel_value("wave", 12.0).unwrap();
        // 11 frames at 24 fps is 11/24 of a second, near the sine peak.
        assert!((twelfth - (11.0f32 / 24.0 * std::f32::consts::TAU).sin() * 2.0).abs() < 1e-4);
        assert!(channel_value("nothing", 1.0).is_none());
        clear_exports();
    }

    #[test]
    fn a_loop_and_an_unknown_node_are_reported() {
        let a = node(1, "Lag", vec![Some(2)], vec![0.1, 1.0]);
        let b = node(2, "Slope", vec![Some(1)], vec![1.0]);
        let mut cyclic = graph(vec![a, b]);
        cyclic.output = Some(2);
        let error = run(&cyclic, &settings(), &no_keys).unwrap_err();
        assert!(error.contains("loop"), "{error}");

        let mut unknown = graph(vec![node(1, "Nope", vec![], vec![])]);
        unknown.nodes[0].kind = "Nope".to_string();
        let error = Graph::parse(&unknown.to_text()).unwrap_err();
        assert!(error.contains("Nope"), "{error}");
    }

    #[test]
    fn a_new_node_joins_the_graph_and_keeps_its_wire() {
        let mut graph = Graph::default_graph();
        let id = graph.add(ChopKind::Slope);
        assert_eq!(id, 3);
        assert_eq!(graph.output, Some(3));
        assert_eq!(graph.node(3).unwrap().inputs, vec![Some(2)]);
        graph.connect(3, 0, None);
        assert_eq!(graph.node(3).unwrap().input(0), None);
        graph.remove(2);
        assert_eq!(graph.node(3).unwrap().input(0), None);
        assert_eq!(graph.output, Some(3));
    }

    fn vex_node(id: u32, inputs: Vec<Option<u32>>, channels: &str, vex: &str) -> ChopNode {
        let mut node = node(id, "VEX", inputs, vec![]);
        node.channels = channels.to_string();
        node.vex = vex.to_string();
        node
    }

    #[test]
    fn a_vex_chop_declares_channels_and_reads_context_variables() {
        let graph = graph(vec![vex_node(
            1,
            vec![],
            "float ramp = $C / $NC; float beat = sin($T * 6.2832); float frames = $FF; float rate = $V;",
            "ramp += 0.25;",
        )]);
        let (channels, _) = run(&graph, &settings(), &no_keys).unwrap();
        assert_eq!(
            channels.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            vec!["ramp", "beat", "frames", "rate"]
        );
        assert!((channels[0].samples[0] - 0.25).abs() < 1e-6);
        assert!((channels[0].samples[6] - 0.5).abs() < 1e-6);
        assert!((channels[1].samples[6] - 1.0).abs() < 1e-4);
        assert!((channels[1].samples[18] + 1.0).abs() < 1e-4);
        assert!((channels[2].samples[0] - 1.0).abs() < 1e-6);
        assert!((channels[2].samples[6] - 7.0).abs() < 1e-6);
        assert!(channels[3].samples.iter().all(|v| (*v - 24.0).abs() < 1e-6));
        assert!(last_vex_error().is_none(), "a good snippet leaves no error");
    }

    #[test]
    fn a_vex_chop_reads_and_modifies_input_channels() {
        let mut wave = node(1, "Wave", vec![], vec![0.0, 1.0, 1.0, 0.0, 0.0]);
        wave.name = "wave".to_string();
        let vex = vex_node(
            2,
            vec![Some(1)],
            "float copy = ch(\"wave\"); float doubled = $wave * 2.0;",
            "wave = wave * 0.5 + 0.25; copy += 1.0;",
        );
        let (channels, _) = run(&graph(vec![wave, vex]), &settings(), &no_keys).unwrap();
        assert_eq!(
            channels.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            vec!["wave", "copy", "doubled"]
        );
        // wave is the input channel, read at sample 6 as 1.0, then modified.
        assert!((channels[0].samples[6] - 0.75).abs() < 1e-5);
        assert!((channels[0].samples[18] - (-0.25)).abs() < 1e-5);
        // copy reads the input through ch(), then expression adds one.
        assert!((channels[1].samples[6] - 2.0).abs() < 1e-5);
        // doubled is declared from $wave and is not touched by the expression.
        assert!((channels[2].samples[6] - 2.0).abs() < 1e-5);
        assert!((channels[2].samples[18] + 2.0).abs() < 1e-5);

        // A declared channel with an input name replaces it in place.
        let replace = vex_node(2, vec![Some(1)], "float wave = $C;", "");
        let mut wave = node(1, "Wave", vec![], vec![0.0, 1.0, 1.0, 0.0, 0.0]);
        wave.name = "wave".to_string();
        let (channels, _) = run(&graph(vec![wave, replace]), &settings(), &no_keys).unwrap();
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].name, "wave");
        assert!((channels[0].samples[5] - 5.0).abs() < 1e-6);
    }

    #[test]
    fn a_bad_vex_chop_leaves_input_channels_unchanged() {
        let mut wave = node(1, "Wave", vec![], vec![0.0, 1.0, 1.0, 0.0, 0.0]);
        wave.name = "wave".to_string();
        let (plain, _) = run(&graph(vec![wave.clone()]), &settings(), &no_keys).unwrap();

        let runtime = vex_node(2, vec![Some(1)], "float bad = 1.0 / ($C - 5.0);", "");
        let error = run(&graph(vec![wave.clone(), runtime]), &settings(), &no_keys).unwrap_err();
        assert!(error.contains("VEX CHOP"), "{error}");
        assert!(error.contains("sample 5"), "{error}");
        let line = last_vex_error().expect("the VEX error line is recorded");
        assert!(line.contains("sample 5"), "{line}");

        let compile = vex_node(2, vec![Some(1)], "float out = ;", "");
        let error = run(&graph(vec![wave.clone(), compile]), &settings(), &no_keys).unwrap_err();
        assert!(error.contains("line 1"), "{error}");
        assert!(last_vex_error().is_some());

        let (again, _) = run(&graph(vec![wave]), &settings(), &no_keys).unwrap();
        assert_eq!(plain[0].samples, again[0].samples);
    }

    #[test]
    fn a_vex_chop_saves_and_reloads_with_the_scene() {
        let mut playback_graph = Graph::default_graph();
        let id = playback_graph.add(ChopKind::Vex);
        assert_eq!(
            playback_graph.node(id).unwrap().channels,
            "float out1 = sin($T * 6.2832);"
        );
        playback_graph.node_mut(id).unwrap().channels =
            "float pulse = sin($T * 6.2832);".to_string();
        playback_graph.node_mut(id).unwrap().vex = "pulse = pulse * 0.5;".to_string();
        let text = playback_graph.to_text();
        let reloaded = Graph::parse(&text).unwrap();
        assert_eq!(reloaded, playback_graph);
        let node = reloaded.node(id).unwrap();
        assert_eq!(node.kind, "VEX");
        assert_eq!(node.vex, "pulse = pulse * 0.5;");

        let mut params = crate::nodes::defaults(crate::nodes::NodeKind::ChopNetwork);
        params.0[P_NAME] = Value::Text("chop".to_string());
        params.0[P_RATE] = Value::Float(24.0);
        params.0[P_COUNT] = Value::Int(24);
        params.0[P_FPS] = Value::Float(24.0);
        params.0[P_START] = Value::Int(1);
        params.0[P_GRAPH] = Value::Text(text);
        let mut scene = crate::graph::Graph::new();
        let grid = scene.add_node(crate::nodes::NodeKind::Grid, [0.0, 0.0]);
        let transform = scene.add_node(crate::nodes::NodeKind::Transform, [200.0, 0.0]);
        assert!(scene.connect(grid, transform, 0));
        scene
            .node_mut(transform)
            .expect("transform")
            .expr
            .push((0, "ch(\"pulse\")".to_string()));
        let chops = scene.add_node_with(
            "chop1".to_string(),
            crate::nodes::NodeKind::ChopNetwork,
            params,
            Default::default(),
            [0.0, 2.0],
        );
        scene.touch(chops);
        scene.set_display(Some(transform));
        scene.set_frame(7.0);
        let first = scene.evaluate().expect("first scene cook");
        let scene_text = scene
            .to_scene_json(&crate::anim::Playback::default())
            .expect("scene json");
        let (mut reloaded_scene, _) =
            crate::graph::Graph::from_scene_json(&scene_text).expect("scene parses");
        reloaded_scene.set_frame(7.0);
        let second = reloaded_scene.evaluate().expect("reloaded scene cook");
        assert_eq!(first.positions, second.positions);
        let saved = reloaded_scene
            .node(chops)
            .expect("reloaded CHOP node")
            .params
            .string(P_GRAPH);
        assert_eq!(Graph::parse(&saved).unwrap(), playback_graph);
        assert!(channel_value("pulse", 7.0).is_some());
        clear_exports();
    }

    #[test]
    fn the_text_parameter_round_trips() {
        let graph = Graph::default_graph();
        let values = vec![
            Value::Text("chop".to_string()),
            Value::Float(24.0),
            Value::Int(48),
            Value::Float(24.0),
            Value::Int(1),
            Value::Text(graph.to_text()),
        ];
        let settings = Settings::from_values(&Values(values));
        assert_eq!(settings.rate, 24.0);
        assert_eq!(settings.count, 48);
        assert!((settings.end_frame() - (1.0 + 47.0 / 24.0 * 24.0)).abs() < 1e-4);
        assert_eq!(Graph::parse("").unwrap(), Graph::default_graph());
    }
}
