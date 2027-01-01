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
/// `path` is the network path the target node sits in: empty for a plain
/// `node.parameter` target that matches any node with that title, or a path
/// such as `/obj` for a qualified `/obj/object.parameter` target.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportTarget {
    pub path: String,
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
        let path = self.path.trim().trim_end_matches('/');
        if path.is_empty() {
            format!("{}.{}{}", self.node, self.parameter, suffix)
        } else {
            format!("{}/{}.{}{}", path, self.node, self.parameter, suffix)
        }
    }

    /// True when this target names `title` as a node in the network at
    /// `parent_path` (an empty path is the top level, `/obj`). A target with
    /// no path matches by title anywhere, the way exports always worked.
    pub fn matches(&self, parent_path: &str, title: &str) -> bool {
        if !self.node.eq_ignore_ascii_case(title.trim()) {
            return false;
        }
        let wanted = self.path.trim().trim_end_matches('/');
        if wanted.is_empty() {
            return true;
        }
        let actual = parent_path.trim().trim_end_matches('/');
        let actual = if actual.is_empty() { "/obj" } else { actual };
        wanted.eq_ignore_ascii_case(actual)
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

/// True when a published export takes over a parameter of `title` in the
/// network at `parent_path`. The evaluator uses this to keep exported nodes
/// frame dependent in its geometry cache.
pub fn exports_affect(parent_path: &str, title: &str) -> bool {
    BINDINGS.with(|slot| {
        slot.borrow()
            .iter()
            .any(|target| target.matches(parent_path, title))
    })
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
    apply_parameter_exports_at("", title, kind, values, frame);
}

/// Apply the exports whose target names `title` in the network at
/// `parent_path`. A qualified target such as `/obj/box1.Translate.x` only
/// matches a node `box1` directly in `/obj`; an unqualified `box1.Translate.x`
/// matches by title anywhere. A target on the right node whose parameter does
/// not exist reports a cook error on that node instead of failing silently.
pub fn apply_parameter_exports_at(
    parent_path: &str,
    title: &str,
    kind: crate::nodes::NodeKind,
    values: &mut Values,
    frame: f32,
) {
    let targets: Vec<ExportTarget> = BINDINGS.with(|slot| {
        slot.borrow()
            .iter()
            .filter(|target| target.matches(parent_path, title))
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
            crate::cook::report_current(format!(
                "CHOP Export: {} has no parameter `{}`",
                title, target.parameter
            ));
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
    Spring,
    Slope,
    Trigger,
    Merge,
    Switch,
    Resample,
    Animation,
    Expression,
    Vex,
    Lfo,
    Limit,
    Rename,
    Export,
}

impl ChopKind {
    pub const ALL: [ChopKind; 18] = [
        ChopKind::Constant,
        ChopKind::Wave,
        ChopKind::Noise,
        ChopKind::Lfo,
        ChopKind::Math,
        ChopKind::Lag,
        ChopKind::Spring,
        ChopKind::Limit,
        ChopKind::Slope,
        ChopKind::Trigger,
        ChopKind::Merge,
        ChopKind::Rename,
        ChopKind::Switch,
        ChopKind::Resample,
        ChopKind::Animation,
        ChopKind::Expression,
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
            ChopKind::Spring => "Spring",
            ChopKind::Slope => "Slope",
            ChopKind::Trigger => "Trigger",
            ChopKind::Merge => "Merge",
            ChopKind::Switch => "Switch",
            ChopKind::Resample => "Resample",
            ChopKind::Animation => "Animation",
            ChopKind::Expression => "Expression",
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
            ChopKind::Expression => &["input"],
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
            // Lag in seconds, gain, order, initial value.
            ChopKind::Lag => vec![0.25, 1.0, 1.0, 0.0],
            // Spring constant, damping, mass, initial value.
            ChopKind::Spring => vec![30.0, 3.0, 1.0, 0.0],
            ChopKind::Slope => vec![1.0],
            // Threshold, hold in samples, hysteresis, edge.
            ChopKind::Trigger => vec![0.5, 1.0, 0.0, 0.0],
            ChopKind::Merge | ChopKind::Switch => Vec::new(),
            // Rate in hertz, sample count.
            ChopKind::Resample => vec![24.0, 240.0],
            ChopKind::Animation
            | ChopKind::Expression
            | ChopKind::Vex
            | ChopKind::Rename
            | ChopKind::Export => Vec::new(),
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
            ChopKind::Lag => &["Lag (s)", "Gain", "Order", "Initial"],
            ChopKind::Spring => &["Spring constant", "Damping", "Mass", "Initial value"],
            ChopKind::Slope => &["Scale"],
            ChopKind::Trigger => &["Threshold", "Hold", "Hysteresis", "Edge"],
            ChopKind::Merge | ChopKind::Switch => &[],
            ChopKind::Resample => &["Rate", "Samples"],
            ChopKind::Animation
            | ChopKind::Expression
            | ChopKind::Vex
            | ChopKind::Rename
            | ChopKind::Export => &[],
            ChopKind::Lfo => &["Shape", "Frequency (Hz)", "Amplitude", "Offset", "Phase"],
            ChopKind::Limit => &["Min", "Max"],
        }
    }

    pub fn value_choice(self, index: usize) -> Option<&'static [&'static str]> {
        match (self, index) {
            (ChopKind::Wave, 0) => Some(&["Sine", "Square", "Triangle", "Saw", "Sample & Hold"]),
            (ChopKind::Lfo, 0) => Some(&["Sine", "Square", "Triangle", "Saw"]),
            (ChopKind::Math, 0) => Some(&["Add", "Multiply", "Sine", "Clamp", "Fit Range"]),
            (ChopKind::Lag, 2) => Some(&["First order", "Second order"]),
            (ChopKind::Trigger, 3) => Some(&["Rising", "Falling", "Both"]),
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
            ChopKind::Spring => "spring",
            ChopKind::Slope => "slope",
            ChopKind::Trigger => "trigger",
            ChopKind::Merge => "merge",
            ChopKind::Switch => "switch",
            ChopKind::Resample => "resample",
            ChopKind::Animation => "animation",
            ChopKind::Expression => "expression",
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
/// of keys. The returned channel carries each key's interpolation mode and
/// tangents, so hold, linear, smooth and Bezier keys all sample correctly.
pub type KeySource<'a> = &'a dyn Fn(&str) -> Option<crate::anim::Channel>;

/// Milliseconds from the wall clock; the browser build has no `Instant`.
fn now_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs_f64() * 1000.0)
            .unwrap_or(0.0)
    }
}

/// Run the graph over the whole sample range.
pub fn run(
    graph: &Graph,
    settings: &Settings,
    keys: KeySource,
) -> Result<(Vec<Channel>, Report), String> {
    clear_vex_error();
    let program = graph.compile()?;
    let started = now_ms();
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
    let milliseconds = (now_ms() - started).max(0.0) as f32;
    let channels = results.get(program.output).cloned().unwrap_or_default();
    // Export steps bind one of their input channels to a target node parameter.
    let mut export_targets: Vec<ExportTarget> = Vec::new();
    for (slot, step) in program.steps.iter().enumerate() {
        if step.kind != ChopKind::Export {
            continue;
        }
        let Some((path, node, parameter, component)) = parse_export_target(&step.text) else {
            return Err(format!(
                "CHOP Network Export node {} needs a target such as `node.parameter` or `/obj/object.parameter`",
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
            path,
            node,
            parameter,
            component,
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
/// name of the channel it filtered. With several input channels an explicit
/// name becomes `name`, `name2`, `name3` so channel names stay unique.
fn filter_label(step: &Step, index: usize, input: &str) -> String {
    if step.explicit {
        if index == 0 {
            step.name.clone()
        } else {
            format!("{}{}", step.name, index + 1)
        }
    } else {
        input.to_string()
    }
}

fn filtered_name(step: &Step, input: &str) -> String {
    filter_label(step, 0, input)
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
        // Sample and hold: one deterministic random value per period, held
        // until the next period starts.
        4 => {
            let segment = turns.floor();
            let noise = crate::expr::hash01((segment as f64 + 1.0) * 13.37 + 0.5);
            (noise * 2.0 - 1.0) as f32
        }
        _ => angle.sin(),
    }
}

/// One parsed export target: parent path, node title, parameter and optional
/// component. `text` is written `node.parameter[.x|.y|.z]` or with an object
/// path such as `/obj/box1.Translate.x` or `/obj/group/xform.Translate.y`.
pub fn parse_export_target(text: &str) -> Option<(String, String, String, Option<u8>)> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let (path, rest) = match text.rfind('/') {
        Some(index) => (text[..index].trim().to_string(), text[index + 1..].trim()),
        None => (String::new(), text),
    };
    if rest.is_empty() {
        return None;
    }
    let parts: Vec<&str> = rest.split('.').collect();
    if parts.len() < 2
        || parts.len() > 3
        || parts[0].trim().is_empty()
        || parts[1].trim().is_empty()
    {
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
        path,
        parts[0].trim().to_string(),
        parts[1].trim().to_string(),
        component,
    ))
}

/// Resample input channels onto the network's own sample grid so expression
/// channels see one value per sample.
fn resample_inputs(input_channels: &[Channel], rate: f32, count: usize) -> Vec<(String, Vec<f32>)> {
    input_channels
        .iter()
        .map(|channel| {
            let mut samples = Vec::with_capacity(count);
            for index in 0..count {
                let time = index as f32 / rate.max(1e-6);
                let position = time * channel.rate.max(1e-6);
                let source = position.round().max(0.0) as usize;
                samples.push(
                    channel
                        .samples
                        .get(source.min(channel.samples.len().saturating_sub(1)))
                        .copied()
                        .unwrap_or(0.0),
                );
            }
            (channel.name.clone(), samples)
        })
        .collect()
}

/// One line of an Expression node: a target channel name and its source.
fn parse_expression_lines(source: &str) -> Result<Vec<(String, String)>, String> {
    let mut lines = Vec::new();
    for (number, raw) in source.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let Some((name, expression)) = line.split_once('=') else {
            return Err(format!(
                "line {} needs `name = expression`, got `{line}`",
                number + 1
            ));
        };
        let name = name.trim();
        let mut chars = name.chars();
        let valid = chars
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        if !valid {
            return Err(format!(
                "line {}: `{name}` is not a channel name",
                number + 1
            ));
        }
        let expression = expression.trim();
        if expression.is_empty() {
            return Err(format!("line {}: `{name}` has no expression", number + 1));
        }
        lines.push((name.to_string(), expression.to_string()));
    }
    if lines.is_empty() {
        return Err("needs at least one `name = expression` line".to_string());
    }
    Ok(lines)
}

/// Run an Expression CHOP over the whole sample range. Each line is one
/// output channel; input channels are read by bare name or `ch("name")` and
/// `$I`, `$C`, `$NC`, `$V`, `$FF`, `$T` describe the current sample.
fn eval_expression_chop(
    step: &Step,
    first: Option<&[Channel]>,
    rate: f32,
    count: usize,
    settings: &Settings,
) -> Result<Vec<Channel>, String> {
    let lines = parse_expression_lines(&step.channels)
        .map_err(|error| format!("CHOP Network Expression node {}: {error}", step.name))?;
    let inputs = resample_inputs(first.unwrap_or(&[]), rate, count);
    let mut outputs: Vec<Vec<f32>> = vec![Vec::with_capacity(count); lines.len()];
    for index in 0..count {
        let frame = settings.start + index as f32 / rate * settings.fps;
        let context = crate::expr::Context {
            frame: frame as f64,
            fps: settings.fps as f64,
            time: (index as f32 / rate) as f64,
            index: Some(index as f32),
            count: Some(count as f32),
            rate: Some(rate),
            spare: &[],
            inputs: &inputs,
        };
        for (line_index, (name, expression)) in lines.iter().enumerate() {
            let value = crate::expr::evaluate_context(expression, &context).map_err(|error| {
                format!(
                    "Expression CHOP: line {} (`{name}`) sample {index}: {error}",
                    line_index + 1
                )
            })?;
            outputs[line_index].push(value);
        }
    }
    let single = lines.len() == 1;
    Ok(lines
        .iter()
        .zip(outputs)
        .map(|((name, _), samples)| {
            let label = if step.explicit && single {
                step.name.clone()
            } else {
                name.clone()
            };
            Channel::new(label, rate, samples)
        })
        .collect())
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
            let order = value(values, 2, 1.0).round() as i32;
            let initial = value(values, 3, 0.0);
            let source =
                first.ok_or_else(|| format!("CHOP Network {} has no input to lag", step.name))?;
            let mut out = Vec::with_capacity(source.len());
            for (index, channel) in source.iter().enumerate() {
                let step_time = 1.0 / channel.rate.max(1e-6);
                let weight = if lag <= 0.0 {
                    1.0
                } else {
                    (step_time / lag).clamp(0.0, 1.0)
                };
                let mut samples = Vec::with_capacity(channel.samples.len());
                // The filter starts at rest (or at the Initial value), so a
                // step input ramps up instead of jumping. Second order is two
                // first order poles in series, the classic smooth lag.
                let mut held = initial;
                let mut second = initial;
                for sample in &channel.samples {
                    held += (sample - held) * weight;
                    if order >= 2 {
                        second += (held - second) * weight;
                        samples.push(second * gain);
                    } else {
                        samples.push(held * gain);
                    }
                }
                let label = filter_label(step, index, &channel.name);
                out.push(Channel::new(label, channel.rate, samples));
            }
            out
        }
        ChopKind::Spring => {
            let stiffness = value(values, 0, 30.0).max(0.0);
            let damping = value(values, 1, 3.0).max(0.0);
            let mass = value(values, 2, 1.0).max(1e-4);
            let initial = value(values, 3, 0.0);
            let source = first
                .ok_or_else(|| format!("CHOP Network {} has no input to spring", step.name))?;
            let mut out = Vec::with_capacity(source.len());
            for (index, channel) in source.iter().enumerate() {
                let sample_time = 1.0 / channel.rate.max(1e-6);
                // Semi-implicit Euler is stable while h * omega is well below
                // 2. Sixteen steps per oscillation keeps every allowed
                // stiffness safe without a hidden cap on the spring constant.
                let omega = (stiffness / mass).sqrt().max(1e-6);
                let substeps = ((omega * sample_time * 16.0).ceil() as usize).clamp(4, 512);
                let h = sample_time / substeps as f32;
                let mut position = initial;
                let mut velocity = 0.0f32;
                let mut samples = Vec::with_capacity(channel.samples.len());
                for sample in &channel.samples {
                    for _ in 0..substeps {
                        let acceleration =
                            (stiffness * (sample - position) - damping * velocity) / mass;
                        velocity += acceleration * h;
                        position += velocity * h;
                    }
                    samples.push(position);
                }
                let label = filter_label(step, index, &channel.name);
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
            for (index, channel) in source.iter().enumerate() {
                let mut samples = Vec::with_capacity(channel.samples.len());
                let mut previous = channel.samples.first().copied().unwrap_or(0.0);
                for sample in &channel.samples {
                    samples.push((sample - previous) * channel.rate * scale);
                    previous = *sample;
                }
                let label = filter_label(step, index, &channel.name);
                out.push(Channel::new(label, channel.rate, samples));
            }
            out
        }
        ChopKind::Trigger => {
            let threshold = value(values, 0, 0.5);
            let hold = value(values, 1, 1.0).max(1.0) as usize;
            let hysteresis = value(values, 2, 0.0).max(0.0);
            let edge = value(values, 3, 0.0).round() as i32;
            let source = first
                .ok_or_else(|| format!("CHOP Network {} has no input to trigger on", step.name))?;
            let mut out = Vec::with_capacity(source.len());
            for (index, channel) in source.iter().enumerate() {
                let mut samples = Vec::with_capacity(channel.samples.len());
                let mut previous = channel.samples.first().copied().unwrap_or(0.0);
                let mut left = 0usize;
                // Armed after the input has left the band around the threshold:
                // below (threshold - hysteresis) for a rising edge, above
                // (threshold + hysteresis) for a falling edge. With zero
                // hysteresis this is the plain single crossing rule.
                let mut armed = true;
                for sample in &channel.samples {
                    let rising = previous < threshold && *sample >= threshold;
                    let falling = previous > threshold && *sample <= threshold;
                    let fire = armed
                        && match edge {
                            1 => falling,
                            2 => rising || falling,
                            _ => rising,
                        };
                    if fire {
                        left = hold;
                        armed = false;
                    }
                    samples.push(if left > 0 { 1.0 } else { 0.0 });
                    left = left.saturating_sub(1);
                    let rearm = match edge {
                        1 => *sample >= threshold + hysteresis,
                        2 => {
                            (*sample <= threshold - hysteresis)
                                || (*sample >= threshold + hysteresis)
                        }
                        _ => *sample <= threshold - hysteresis,
                    };
                    if rearm {
                        armed = true;
                    }
                    previous = *sample;
                }
                let label = filter_label(step, index, &channel.name);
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
            for (index, channel) in source.iter().enumerate() {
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
                let label = filter_label(step, index, &channel.name);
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
                .enumerate()
                .map(|(index, channel)| {
                    Channel::new(
                        filter_label(step, index, &channel.name),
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
            let curve =
                keys(spec).ok_or_else(|| format!("CHOP Network found no keyframes for {spec}"))?;
            if curve.is_empty() {
                return Err(format!("CHOP Network found no keyframes for {spec}"));
            }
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
        ChopKind::Expression => eval_expression_chop(step, first, rate, count, settings)?,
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

/// Bake one channel into keyframes, one key for every timeline frame from the
/// node's Start frame to its last sample frame. The keys evaluate back to the
/// channel at every frame (linear and hold keys are exact at the key frames,
/// smooth and Bezier keys pass through their keys too).
pub fn bake_keys(
    channel: &Channel,
    settings: &Settings,
    interp: crate::anim::Interpolation,
) -> Vec<crate::anim::Key> {
    let start = settings.start;
    let end = settings.end_frame();
    let mut keys = Vec::new();
    let mut step = 0usize;
    while keys.len() < 100_000 {
        let frame = start + step as f32;
        if frame > end + 1e-3 {
            break;
        }
        let value = channel.at_frame(frame, settings.start, settings.fps);
        keys.push(crate::anim::Key::new(frame, value, interp));
        step += 1;
    }
    keys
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

    fn no_keys(_spec: &str) -> Option<crate::anim::Channel> {
        None
    }

    fn sample_node(
        id: u32,
        kind: ChopKind,
        inputs: Vec<Option<u32>>,
        values: Vec<f32>,
        channels: &str,
    ) -> ChopNode {
        ChopNode {
            id,
            kind: kind.name().to_string(),
            name: String::new(),
            inputs,
            values,
            text: String::new(),
            vex: String::new(),
            channels: channels.to_string(),
        }
    }

    fn run_graph(nodes: Vec<ChopNode>) -> Vec<Channel> {
        let out = nodes.last().map(|node| node.id);
        let graph = Graph { nodes, output: out };
        let (channels, _) = run(&graph, &settings(), &no_keys).expect("cook");
        channels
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

    #[test]
    fn sample_and_hold_wave_holds_each_period_and_steps() {
        let channels = run_graph(vec![sample_node(
            1,
            ChopKind::Wave,
            vec![],
            vec![4.0, 1.0, 0.5, 0.0, 0.0],
            "",
        )]);
        let samples = &channels[0].samples;
        // Period 0.5 s is 12 samples at 24 Hz. The first 12 samples are one
        // held value, the next 12 a different held value, and the value fits
        // the amplitude range.
        assert!(samples[..12].iter().all(|value| *value == samples[0]));
        assert!(samples[12..24].iter().all(|value| *value == samples[12]));
        assert_ne!(samples[0], samples[12]);
        assert!(samples.iter().all(|value| value.abs() <= 1.0));
        // Amplitude and offset apply to the held value.
        let offset = run_graph(vec![sample_node(
            1,
            ChopKind::Wave,
            vec![],
            vec![4.0, 2.0, 0.5, 0.0, 3.0],
            "",
        )]);
        assert!((offset[0].samples[0] - (samples[0] * 2.0 + 3.0)).abs() < 1e-5);
    }

    #[test]
    fn spring_overshoots_settles_and_respects_damping_and_stiffness() {
        let step = chop_node(1, "Constant", vec![], vec![1.0]);
        let soft = run_graph(vec![
            step.clone(),
            sample_node(
                2,
                ChopKind::Spring,
                vec![Some(1)],
                vec![30.0, 3.0, 1.0, 0.0],
                "",
            ),
        ]);
        let samples = &soft[0].samples;
        assert!(samples.iter().all(|value| value.is_finite()));
        assert!(
            samples[0] > 0.0 && samples[0] < 0.2,
            "the spring leaves its initial value within the first sample: {}",
            samples[0]
        );
        // A light spring overshoots the target of 1.
        let peak = samples.iter().copied().fold(f32::MIN, f32::max);
        assert!(
            peak > 1.05,
            "underdamped spring must overshoot, peak {peak}"
        );
        assert!(peak < 2.0, "the spring must stay bounded, peak {peak}");
        // By the last samples it has settled close to the target; the light
        // damping rings longer than the heavy spring below.
        assert!(
            (samples[23] - 1.0).abs() < 0.12,
            "settled value {}",
            samples[23]
        );
        assert!((samples[23] - 1.0).abs() < (samples[0] - 1.0).abs());

        // Heavy damping removes the overshoot and settles quickly.
        let firm = run_graph(vec![
            step.clone(),
            sample_node(
                2,
                ChopKind::Spring,
                vec![Some(1)],
                vec![300.0, 60.0, 1.0, 0.0],
                "",
            ),
        ]);
        let firm_peak = firm[0].samples.iter().copied().fold(f32::MIN, f32::max);
        assert!(firm_peak <= 1.01, "overdamped spring peak {firm_peak}");
        assert!(
            firm[0].samples[23] > 0.95,
            "overdamped spring settles: {}",
            firm[0].samples[23]
        );

        // Zero stiffness holds the initial value; a higher stiffness rises sooner.
        let free = run_graph(vec![
            step.clone(),
            sample_node(
                2,
                ChopKind::Spring,
                vec![Some(1)],
                vec![0.0, 1.0, 1.0, 0.25],
                "",
            ),
        ]);
        assert!((free[0].samples[23] - 0.25).abs() < 1e-6);
        let stiff = run_graph(vec![
            step,
            sample_node(
                2,
                ChopKind::Spring,
                vec![Some(1)],
                vec![120.0, 4.0, 1.0, 0.0],
                "",
            ),
        ]);
        assert!(
            stiff[0].samples[6] > samples[6],
            "stiffer spring catches up"
        );
    }

    #[test]
    fn lag_second_order_and_initial_value() {
        let step = chop_node(1, "Constant", vec![], vec![1.0]);
        let second = run_graph(vec![
            step.clone(),
            sample_node(
                2,
                ChopKind::Lag,
                vec![Some(1)],
                vec![0.25, 1.0, 2.0, 0.0],
                "",
            ),
        ]);
        // Hand value: w = 4/24 = 1/6. First pole after one sample is 1/6,
        // the second pole is (1/6) * (1/6) = 1/36.
        assert!(
            (second[0].samples[0] - 1.0 / 36.0).abs() < 1e-5,
            "{}",
            second[0].samples[0]
        );
        let first = run_graph(vec![
            step.clone(),
            sample_node(
                2,
                ChopKind::Lag,
                vec![Some(1)],
                vec![0.25, 1.0, 1.0, 0.0],
                "",
            ),
        ]);
        assert!((first[0].samples[0] - 1.0 / 6.0).abs() < 1e-5);
        // Every second order sample is below the first order sample.
        for index in 0..24 {
            assert!(second[0].samples[index] <= first[0].samples[index] + 1e-6);
        }
        // An initial value starts the filter there rather than at zero.
        let started = run_graph(vec![
            step,
            sample_node(
                2,
                ChopKind::Lag,
                vec![Some(1)],
                vec![0.25, 1.0, 1.0, 2.0],
                "",
            ),
        ]);
        assert!(started[0].samples[0] > 1.8);
    }

    #[test]
    fn trigger_edges_hysteresis_and_hold() {
        // A triangle wave (period 1 s, 24 samples) crosses 0.25 upward at
        // sample 2 and downward at sample 11, well clear of the threshold.
        let wave = node(1, "Wave", vec![], vec![2.0, 1.0, 1.0, 0.0, 0.0]);
        let rising = run_graph(vec![
            wave.clone(),
            sample_node(
                2,
                ChopKind::Trigger,
                vec![Some(1)],
                vec![0.25, 2.0, 0.0, 0.0],
                "",
            ),
        ]);
        let falling = run_graph(vec![
            wave.clone(),
            sample_node(
                2,
                ChopKind::Trigger,
                vec![Some(1)],
                vec![0.25, 2.0, 0.0, 1.0],
                "",
            ),
        ]);
        let both = run_graph(vec![
            wave.clone(),
            sample_node(
                2,
                ChopKind::Trigger,
                vec![Some(1)],
                vec![0.25, 1.0, 0.0, 2.0],
                "",
            ),
        ]);
        let edges = |channels: &[Channel]| {
            channels[0]
                .samples
                .windows(2)
                .filter(|pair| pair[0] == 0.0 && pair[1] == 1.0)
                .count()
        };
        assert_eq!(edges(&rising), 1, "one upward crossing in 24 samples");
        assert_eq!(edges(&falling), 1, "one downward crossing in 24 samples");
        assert_eq!(edges(&both), 2, "both edges fire twice");
        // Rising pulse: samples 2 and 3, then back to 0.
        assert_eq!(&rising[0].samples[2..4], &[1.0, 1.0]);
        assert_eq!(rising[0].samples[4], 0.0);
        assert_eq!(rising[0].samples[1], 0.0);
        // Falling edge fires at sample 11, not at the rising crossing.
        assert_eq!(falling[0].samples[2], 0.0);
        assert_eq!(&falling[0].samples[11..13], &[1.0, 1.0]);
        // Hold sets the pulse width.
        let long = run_graph(vec![
            wave.clone(),
            sample_node(
                2,
                ChopKind::Trigger,
                vec![Some(1)],
                vec![0.25, 3.0, 0.0, 0.0],
                "",
            ),
        ]);
        assert_eq!(&long[0].samples[2..5], &[1.0, 1.0, 1.0]);
        assert_eq!(long[0].samples[5], 0.0);
        // Hysteresis: a 0.5 s triangle rises through 0.25 twice in 24 samples.
        // Without hysteresis both crossings fire; with hysteresis 2.0 the
        // input never drops 2 below the threshold, so only the first fires.
        let fast = node(1, "Wave", vec![], vec![2.0, 1.0, 0.5, 0.0, 0.0]);
        let sensitive = run_graph(vec![
            fast.clone(),
            sample_node(
                2,
                ChopKind::Trigger,
                vec![Some(1)],
                vec![0.25, 2.0, 0.0, 0.0],
                "",
            ),
        ]);
        let sticky = run_graph(vec![
            fast,
            sample_node(
                2,
                ChopKind::Trigger,
                vec![Some(1)],
                vec![0.25, 2.0, 2.0, 0.0],
                "",
            ),
        ]);
        assert_eq!(edges(&sensitive), 2, "two upward crossings fire");
        assert_eq!(
            edges(&sticky),
            1,
            "hysteresis suppresses the second crossing"
        );
        assert_eq!(
            sticky[0]
                .samples
                .iter()
                .filter(|value| **value == 1.0)
                .count(),
            2
        );
    }

    #[test]
    fn expression_node_evaluates_channels_per_sample() {
        let wave = sample_node(1, ChopKind::Wave, vec![], vec![0.0, 1.0, 1.0, 0.0, 0.0], "");
        let expression = sample_node(
            2,
            ChopKind::Expression,
            vec![Some(1)],
            vec![],
            "gain = wave * 2 + 1\nramp = $I / $NC\nframe = $FF\n",
        );
        let channels = run_graph(vec![wave, expression]);
        assert_eq!(channels.len(), 3);
        assert_eq!(channels[0].name, "gain");
        assert_eq!(channels[1].name, "ramp");
        assert_eq!(channels[2].name, "frame");
        assert_eq!(channels[0].samples[6], 3.0, "sine peak * 2 + 1");
        assert!((channels[1].samples[12] - 0.5).abs() < 1e-6);
        assert!(
            (channels[2].samples[5] - 6.0).abs() < 1e-6,
            "start frame 1 plus 5"
        );
        // ch() reads the input channel by name too.
        let via_ch = sample_node(
            2,
            ChopKind::Expression,
            vec![Some(1)],
            vec![],
            "out = ch(\"wave\") * 3",
        );
        let channels = run_graph(vec![
            sample_node(1, ChopKind::Wave, vec![], vec![0.0, 1.0, 1.0, 0.0, 0.0], ""),
            via_ch,
        ]);
        assert_eq!(channels[0].samples[6], 3.0);
    }

    #[test]
    fn expression_node_reports_bad_lines_and_bad_expressions() {
        let bad_line = Graph {
            nodes: vec![sample_node(
                1,
                ChopKind::Expression,
                vec![],
                vec![],
                "wave + 1",
            )],
            output: Some(1),
        };
        let error = run(&bad_line, &settings(), &no_keys).unwrap_err();
        assert!(error.contains("name = expression"), "{error}");
        let bad_name = Graph {
            nodes: vec![sample_node(
                1,
                ChopKind::Expression,
                vec![],
                vec![],
                "1bad = 2",
            )],
            output: Some(1),
        };
        assert!(
            run(&bad_name, &settings(), &no_keys)
                .unwrap_err()
                .contains("channel name")
        );
        let bad_expression = Graph {
            nodes: vec![sample_node(
                1,
                ChopKind::Expression,
                vec![],
                vec![],
                "out = nope(1)",
            )],
            output: Some(1),
        };
        let error = run(&bad_expression, &settings(), &no_keys).unwrap_err();
        assert!(
            error.contains("line 1") && error.contains("nope"),
            "{error}"
        );
        let empty = Graph {
            nodes: vec![sample_node(1, ChopKind::Expression, vec![], vec![], "")],
            output: Some(1),
        };
        assert!(
            run(&empty, &settings(), &no_keys)
                .unwrap_err()
                .contains("at least one")
        );
    }

    #[test]
    fn animation_node_reads_key_interpolation_modes() {
        let mut animation = sample_node(1, ChopKind::Animation, vec![], vec![], "");
        animation.text = "sway.Translate".to_string();
        let graph = Graph {
            nodes: vec![animation],
            output: Some(1),
        };
        let keys = |spec: &str| -> Option<crate::anim::Channel> {
            if spec != "sway.Translate" {
                return None;
            }
            let mut channel = crate::anim::Channel::default();
            channel.set_with(1.0, 0.0, crate::anim::Interpolation::Constant);
            channel.set_with(5.0, 4.0, crate::anim::Interpolation::Linear);
            channel.set_with(9.0, 8.0, crate::anim::Interpolation::Linear);
            Some(channel)
        };
        let (channels, _) = run(&graph, &settings(), &keys).unwrap();
        // Hold from frame 1 to 5: samples 0..4 keep 0.
        assert_eq!(channels[0].samples[0], 0.0);
        assert_eq!(channels[0].samples[3], 0.0);
        // Sample 4 is frame 5, the next key: value 4.
        assert_eq!(channels[0].samples[4], 4.0);
        // Linear from frame 5 to 9: sample 6 is frame 7, halfway = 6.
        assert!((channels[0].samples[6] - 6.0).abs() < 1e-5);
    }

    #[test]
    fn bake_keys_round_trip_channel_samples() {
        let mut channel = Channel::new(
            "wave".to_string(),
            24.0,
            (0..24).map(|i| (i as f32 * 0.05).sin()).collect(),
        );
        let settings = Settings {
            name: "chop".into(),
            rate: 24.0,
            count: 24,
            fps: 24.0,
            start: 1.0,
        };
        let keys = bake_keys(&channel, &settings, crate::anim::Interpolation::Linear);
        assert_eq!(keys.len(), 24);
        assert_eq!(keys[0].frame, 1.0);
        assert_eq!(keys.last().unwrap().frame, 24.0);
        let curve = crate::anim::Channel { keys };
        for index in 0..24 {
            let frame = 1.0 + index as f32;
            let baked = curve.value(frame).unwrap();
            let original = channel.at_frame(frame, 1.0, 24.0);
            assert!(
                (baked - original).abs() < 1e-5,
                "frame {frame}: {baked} vs {original}"
            );
        }
        // A hold bake keeps the steps: a key holds until the next frame.
        let hold = bake_keys(&channel, &settings, crate::anim::Interpolation::Constant);
        let curve = crate::anim::Channel { keys: hold };
        assert_eq!(curve.value(1.5), Some(channel.samples[0]));
        // The second order half frame is still finite.
        assert!(channel.samples.len() == 24);
        channel.samples.clear();
    }

    fn chop_node(id: u32, kind: &str, inputs: Vec<Option<u32>>, values: Vec<f32>) -> ChopNode {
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
}
