//! A VOP network: a graph of typed nodes, wires between them, and one
//! evaluation per point or per primitive that writes real attributes.
//!
//! The network is one SOP node. Input 0 is the geometry; the graph lives in one
//! text parameter as JSON, so a scene saves and reopens it with everything else.
//! Every node has typed input sockets and one typed output; a wire connects an
//! output of one node to an input of another. The graph is compiled once into a
//! topological order, then run for every point (or every primitive), and each
//! output writes a named attribute: `Cd`, `N`, `P`, `f@amount`, `v@dir` and so
//! on.
//!
//! This is the same idea as a Houdini VOP network, at a small node count: no
//! VEX code is generated, the nodes are evaluated directly.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Instant;

use glam::Vec3;
use noise::{NoiseFn, Perlin};
use serde::{Deserialize, Serialize};

thread_local! {
    static PERLIN: Perlin = Perlin::new(0);
}

use crate::attributes::Attributes;
use crate::geometry::Geometry;
use crate::nodes::{Value, Values};

thread_local! {
    static LAST_REPORT: RefCell<Option<Report>> = const { RefCell::new(None) };
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// What the most recent VOP cook did, for the VOP Network pane.
pub fn last_report() -> Option<Report> {
    LAST_REPORT.with(|report| report.borrow().clone())
}

pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

pub fn clear_last_error() {
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
}

fn record_error(message: &str) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
}

// ---- sockets and signals ------------------------------------------------------

/// The type of a socket. Every wire carries one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketKind {
    Float,
    Vector,
    Colour,
}

impl SocketKind {
    pub fn label(self) -> &'static str {
        match self {
            SocketKind::Float => "float",
            SocketKind::Vector => "vector",
            SocketKind::Colour => "colour",
        }
    }

    fn from_index(index: i32) -> Self {
        match index {
            1 => SocketKind::Vector,
            2 => SocketKind::Colour,
            _ => SocketKind::Float,
        }
    }
}

/// One value on a wire. A float, a vector or a colour, so one buffer holds any
/// socket and the conversion rules below are the only coercion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Signal {
    Float(f32),
    Vector(Vec3),
    Colour(Vec3),
}

impl Signal {
    /// A float stays a float; a vector or a colour becomes its length.
    pub fn to_float(self) -> f32 {
        match self {
            Signal::Float(value) => value,
            Signal::Vector(value) | Signal::Colour(value) => value.length(),
        }
    }

    /// A float becomes a vector with all three parts equal.
    pub fn to_vector(self) -> Vec3 {
        match self {
            Signal::Float(value) => Vec3::splat(value),
            Signal::Vector(value) | Signal::Colour(value) => value,
        }
    }

    pub fn to_colour(self) -> Vec3 {
        match self {
            Signal::Float(value) => Vec3::splat(value),
            Signal::Vector(value) | Signal::Colour(value) => value,
        }
    }
}

fn default_signal(kind: SocketKind) -> Signal {
    match kind {
        SocketKind::Float => Signal::Float(0.0),
        SocketKind::Vector => Signal::Vector(Vec3::ZERO),
        SocketKind::Colour => Signal::Colour(Vec3::ZERO),
    }
}

// ---- the node set -------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VopKind {
    Constant,
    Parameter,
    Add,
    Subtract,
    Multiply,
    Divide,
    Dot,
    Cross,
    Normalize,
    Length,
    Noise,
    Ramp,
    Mix,
    Compare,
    Switch,
    Sin,
    Cos,
    Pow,
}

impl VopKind {
    pub const ALL: [VopKind; 18] = [
        VopKind::Constant,
        VopKind::Parameter,
        VopKind::Add,
        VopKind::Subtract,
        VopKind::Multiply,
        VopKind::Divide,
        VopKind::Dot,
        VopKind::Cross,
        VopKind::Normalize,
        VopKind::Length,
        VopKind::Noise,
        VopKind::Ramp,
        VopKind::Mix,
        VopKind::Compare,
        VopKind::Switch,
        VopKind::Sin,
        VopKind::Cos,
        VopKind::Pow,
    ];

    pub fn name(self) -> &'static str {
        match self {
            VopKind::Constant => "Constant",
            VopKind::Parameter => "Parameter",
            VopKind::Add => "Add",
            VopKind::Subtract => "Subtract",
            VopKind::Multiply => "Multiply",
            VopKind::Divide => "Divide",
            VopKind::Dot => "Dot",
            VopKind::Cross => "Cross",
            VopKind::Normalize => "Normalize",
            VopKind::Length => "Length",
            VopKind::Noise => "Noise",
            VopKind::Ramp => "Ramp",
            VopKind::Mix => "Mix",
            VopKind::Compare => "Compare",
            VopKind::Switch => "Switch",
            VopKind::Sin => "Sin",
            VopKind::Cos => "Cos",
            VopKind::Pow => "Pow",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        VopKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.name().eq_ignore_ascii_case(name.trim()))
    }

    pub fn is_known(name: &str) -> bool {
        VopKind::from_name(name).is_some()
    }

    pub fn input_names(self) -> &'static [&'static str] {
        match self {
            VopKind::Constant | VopKind::Parameter => &[],
            VopKind::Add
            | VopKind::Subtract
            | VopKind::Multiply
            | VopKind::Divide
            | VopKind::Dot
            | VopKind::Cross
            | VopKind::Pow
            | VopKind::Compare => &["a", "b"],
            VopKind::Normalize | VopKind::Length | VopKind::Sin | VopKind::Cos | VopKind::Ramp => {
                &["v"]
            }
            VopKind::Noise => &["p"],
            VopKind::Mix => &["a", "b", "t"],
            VopKind::Switch => &["a", "b", "index"],
        }
    }

    pub fn input_kinds(self) -> &'static [SocketKind] {
        match self {
            VopKind::Constant | VopKind::Parameter => &[],
            VopKind::Add
            | VopKind::Subtract
            | VopKind::Multiply
            | VopKind::Divide
            | VopKind::Pow
            | VopKind::Compare
            | VopKind::Sin
            | VopKind::Cos
            | VopKind::Ramp => &[SocketKind::Float],
            VopKind::Switch => &[SocketKind::Float, SocketKind::Float, SocketKind::Float],
            VopKind::Dot | VopKind::Cross => &[SocketKind::Vector, SocketKind::Vector],
            VopKind::Normalize | VopKind::Length => &[SocketKind::Vector],
            VopKind::Noise => &[SocketKind::Vector],
            VopKind::Mix => &[SocketKind::Colour, SocketKind::Colour, SocketKind::Float],
        }
    }

    /// The type of the single output socket. Constant and Parameter depend on
    /// their own mode, which is the first stored value.
    pub fn output_kind(self, values: &[f32]) -> SocketKind {
        match self {
            VopKind::Constant => {
                SocketKind::from_index(values.first().copied().unwrap_or(0.0) as i32)
            }
            VopKind::Parameter => match values.first().copied().unwrap_or(0.0) as i32 {
                1 | 2 | 3 => SocketKind::Vector,
                _ => SocketKind::Float,
            },
            VopKind::Cross | VopKind::Normalize => SocketKind::Vector,
            VopKind::Ramp | VopKind::Mix => SocketKind::Colour,
            _ => SocketKind::Float,
        }
    }

    /// The stored values a fresh node starts with.
    pub fn defaults(self) -> Vec<f32> {
        match self {
            VopKind::Constant => vec![0.0, 0.0, 0.0, 0.0],
            VopKind::Parameter => vec![0.0],
            VopKind::Noise => vec![3.0, 1.0, 0.0, 0.0, 0.0],
            VopKind::Ramp => vec![
                0.0, 0.33, 0.66, 1.0, // stop positions
                0.02, 0.02, 0.05, // stop 0 colour
                0.15, 0.30, 0.75, // stop 1 colour
                0.95, 0.45, 0.12, // stop 2 colour
                1.0, 1.0, 1.0, // stop 3 colour
            ],
            VopKind::Compare => vec![0.0],
            _ => Vec::new(),
        }
    }

    /// The labels of the stored values, for the pane and the docs.
    pub fn value_labels(self) -> &'static [&'static str] {
        match self {
            VopKind::Constant => &["Type", "X", "Y", "Z"],
            VopKind::Parameter => &["Source"],
            VopKind::Noise => &["Frequency", "Amplitude", "Offset X", "Offset Y", "Offset Z"],
            VopKind::Ramp => &[
                "Stop 0",
                "Stop 1",
                "Stop 2",
                "Stop 3",
                "Colour 0 R",
                "Colour 0 G",
                "Colour 0 B",
                "Colour 1 R",
                "Colour 1 G",
                "Colour 1 B",
                "Colour 2 R",
                "Colour 2 G",
                "Colour 2 B",
                "Colour 3 R",
                "Colour 3 G",
                "Colour 3 B",
            ],
            VopKind::Compare => &["Test"],
            _ => &[],
        }
    }

    pub fn value_choice(self, index: usize) -> Option<&'static [&'static str]> {
        match (self, index) {
            (VopKind::Constant, 0) => Some(&["Float", "Vector", "Colour"]),
            (VopKind::Parameter, 0) => Some(&[
                "Attribute",
                "Attribute vector",
                "P",
                "N",
                "Point number",
                "Primitive number",
            ]),
            (VopKind::Compare, 0) => {
                Some(&["a < b", "a <= b", "a > b", "a >= b", "a == b", "a != b"])
            }
            _ => None,
        }
    }
}

// ---- the graph ----------------------------------------------------------------

/// One VOP node: its kind, one wire per input socket (the source node id, or
/// `None` for a disconnected input), and its stored values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VopNode {
    pub id: u32,
    pub kind: String,
    #[serde(default)]
    pub inputs: Vec<Option<u32>>,
    #[serde(default)]
    pub values: Vec<f32>,
}

impl VopNode {
    pub fn kind_of(&self) -> Option<VopKind> {
        VopKind::from_name(&self.kind)
    }

    pub fn input(&self, slot: usize) -> Option<u32> {
        self.inputs.get(slot).copied().flatten()
    }

    pub fn output_kind(&self) -> SocketKind {
        match self.kind_of() {
            Some(kind) => kind.output_kind(&self.values),
            None => SocketKind::Float,
        }
    }
}

/// One output of the network: a wire and the attribute name it writes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VopOutput {
    pub name: String,
    pub from: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Graph {
    #[serde(default)]
    pub nodes: Vec<VopNode>,
    #[serde(default)]
    pub outputs: Vec<VopOutput>,
}

impl Graph {
    /// Read a graph from the text parameter. Empty text gives the default
    /// graph, so a fresh node already does something real.
    pub fn parse(text: &str) -> Result<Graph, String> {
        if text.trim().is_empty() {
            return Ok(Graph::default_graph());
        }
        let graph: Graph = serde_json::from_str(text)
            .map_err(|error| format!("VOP Network could not read its graph: {error}"))?;
        for node in &graph.nodes {
            if !VopKind::is_known(&node.kind) {
                return Err(format!(
                    "VOP Network has no node called {} (node {})",
                    node.kind, node.id
                ));
            }
        }
        Ok(graph)
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The graph a node starts with: noise into a four stop ramp, written to
    /// `Cd`.
    pub fn default_graph() -> Graph {
        Graph {
            nodes: vec![
                VopNode {
                    id: 1,
                    kind: "Noise".to_string(),
                    inputs: vec![None],
                    values: VopKind::Noise.defaults(),
                },
                VopNode {
                    id: 2,
                    kind: "Ramp".to_string(),
                    inputs: vec![Some(1)],
                    values: VopKind::Ramp.defaults(),
                },
            ],
            outputs: vec![VopOutput {
                name: "Cd".to_string(),
                from: 2,
            }],
        }
    }

    pub fn node(&self, id: u32) -> Option<&VopNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn node_mut(&mut self, id: u32) -> Option<&mut VopNode> {
        self.nodes.iter_mut().find(|node| node.id == id)
    }

    pub fn next_id(&self) -> u32 {
        self.nodes.iter().map(|node| node.id).max().unwrap_or(0) + 1
    }

    /// Add a node of `kind`, wired to the newest node whose output type fits
    /// the first free input, so a new node joins the graph instead of sitting
    /// alone.
    pub fn add(&mut self, kind: VopKind) -> u32 {
        let id = self.next_id();
        let mut node = VopNode {
            id,
            kind: kind.name().to_string(),
            inputs: vec![None; kind.input_names().len()],
            values: kind.defaults(),
        };
        for (slot, wanted) in kind.input_kinds().iter().enumerate() {
            if let Some(source) = self
                .nodes
                .iter()
                .rev()
                .find(|candidate| candidate.output_kind() == *wanted)
            {
                node.inputs[slot] = Some(source.id);
            }
        }
        self.nodes.push(node);
        id
    }

    /// Remove a node, its wires and any output that read from it.
    pub fn remove(&mut self, id: u32) {
        self.nodes.retain(|node| node.id != id);
        for node in &mut self.nodes {
            for slot in &mut node.inputs {
                if *slot == Some(id) {
                    *slot = None;
                }
            }
        }
        self.outputs.retain(|output| output.from != id);
    }

    /// Wire input `slot` of `node` to the output of `source`, or clear it.
    pub fn connect(&mut self, node: u32, slot: usize, source: Option<u32>) {
        // Refuse a wire that would feed itself, directly or through the graph.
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

    /// Every node that could feed `slot` of `node`: no self wires, and no wire
    /// that would make a loop.
    pub fn candidates(&self, node: u32, slot: usize) -> Vec<u32> {
        let Some(target) = self.node(node) else {
            return Vec::new();
        };
        let wanted = target
            .kind_of()
            .and_then(|kind| kind.input_kinds().get(slot).copied())
            .unwrap_or(SocketKind::Float);
        self.nodes
            .iter()
            .filter(|candidate| candidate.id != node)
            .filter(|candidate| candidate.output_kind() == wanted)
            .filter(|candidate| !self.reaches(candidate.id, node))
            .map(|candidate| candidate.id)
            .collect()
    }

    /// Does `from` read `target` directly or through other nodes?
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

    /// Sort the nodes so every node comes after the nodes it reads, and check
    /// the wires and the outputs on the way.
    pub fn compile(&self) -> Result<Program, String> {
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
                .ok_or_else(|| format!("VOP Network lost node {id}"))?;
            let kind = node
                .kind_of()
                .ok_or_else(|| format!("VOP Network has no node called {}", node.kind))?;
            let names = kind.input_names();
            let mut inputs = Vec::with_capacity(names.len());
            for slot in 0..names.len() {
                inputs.push(
                    node.input(slot)
                        .map(|source| index.get(&source).copied().unwrap_or(usize::MAX)),
                );
            }
            steps.push(Step {
                kind,
                values: node.values.clone(),
                inputs,
                output: kind.output_kind(&node.values),
            });
        }
        let mut outputs = Vec::new();
        for output in &self.outputs {
            let slot = index.get(&output.from).copied().ok_or_else(|| {
                format!(
                    "VOP Network writes {} from node {}, which is not in the graph",
                    output.name, output.from
                )
            })?;
            let (name, kind) = attribute_name(&output.name, steps[slot].output)?;
            outputs.push(CompiledOutput {
                name,
                kind,
                step: slot,
            });
        }
        Ok(Program { steps, outputs })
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
                    "VOP Network has a loop through node {id}; a wire cannot feed itself"
                ));
            }
            None => {}
        }
        let node = self
            .node(id)
            .ok_or_else(|| format!("VOP Network is wired to node {id}, which is missing"))?;
        state.insert(id, 1);
        for source in node.inputs.iter().flatten().copied() {
            self.visit(source, state, order)?;
        }
        state.insert(id, 2);
        order.push(id);
        Ok(())
    }
}

/// Read `f@name`, `v@name` and `c@name`, and give `Cd`, `N` and `P` their own
/// types whatever the wire carries.
fn attribute_name(raw: &str, socket: SocketKind) -> Result<(String, SocketKind), String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("VOP Network writes an output with no attribute name".to_string());
    }
    for (prefix, kind) in [
        ("f@", SocketKind::Float),
        ("v@", SocketKind::Vector),
        ("c@", SocketKind::Colour),
    ] {
        if let Some(rest) = name.strip_prefix(prefix) {
            if rest.is_empty() {
                return Err(format!(
                    "VOP Network output {name} has no name after the type"
                ));
            }
            return Ok((rest.to_string(), kind));
        }
    }
    let forced = match name {
        "Cd" => Some(SocketKind::Colour),
        "N" | "P" => Some(SocketKind::Vector),
        _ => None,
    };
    Ok((name.to_string(), forced.unwrap_or(socket)))
}

// ---- the compiled program -----------------------------------------------------

#[derive(Clone, Debug)]
struct Step {
    kind: VopKind,
    values: Vec<f32>,
    /// One slot per input socket; `usize::MAX` is a disconnected input.
    inputs: Vec<Option<usize>>,
    output: SocketKind,
}

#[derive(Clone, Debug)]
struct CompiledOutput {
    name: String,
    kind: SocketKind,
    step: usize,
}

#[derive(Clone, Debug)]
pub struct Program {
    steps: Vec<Step>,
    outputs: Vec<CompiledOutput>,
}

impl Program {
    pub fn steps(&self) -> usize {
        self.steps.len()
    }

    /// Run every step for one point or primitive. `slots` holds one signal per
    /// step and is reused between points.
    fn eval(&self, slots: &mut [Signal], data: &PointData) {
        for index in 0..self.steps.len() {
            let step = &self.steps[index];
            let mut inputs: [Signal; 3] = [Signal::Float(0.0); 3];
            for (slot, source) in step.inputs.iter().enumerate().take(3) {
                inputs[slot] = match source {
                    Some(source) if *source != usize::MAX => slots[*source],
                    _ => default_signal(
                        step.kind
                            .input_kinds()
                            .get(slot)
                            .copied()
                            .unwrap_or(SocketKind::Float),
                    ),
                };
            }
            slots[index] = eval_step(step, &inputs, data);
        }
    }
}

/// What one point or primitive offers to the graph.
pub struct PointData<'a> {
    pub attributes: &'a Attributes,
    pub position: Vec3,
    pub normal: Vec3,
    /// The element index, which reads the bound attribute.
    pub index: usize,
    /// The point number, or 0 when the graph runs per primitive.
    pub point: usize,
    /// The primitive number, or 0 when the graph runs per point.
    pub prim: usize,
    pub bind: &'a str,
}

impl PointData<'_> {
    fn bound_float(&self) -> f32 {
        let name = self.bind.trim();
        if name.is_empty() {
            return 0.0;
        }
        self.attributes
            .floats
            .get(name)
            .and_then(|values| values.get(self.index))
            .copied()
            .unwrap_or(0.0)
    }

    fn bound_vector(&self) -> Vec3 {
        let name = self.bind.trim();
        if name.is_empty() {
            return Vec3::ZERO;
        }
        self.attributes
            .vectors
            .get(name)
            .and_then(|values| values.get(self.index))
            .copied()
            .unwrap_or(Vec3::ZERO)
    }
}

fn eval_step(step: &Step, inputs: &[Signal; 3], data: &PointData) -> Signal {
    let a = inputs[0];
    let b = inputs[1];
    let c = inputs[2];
    match step.kind {
        VopKind::Constant => match step.values.first().copied().unwrap_or(0.0) as i32 {
            1 => Signal::Vector(Vec3::new(
                step.values.get(1).copied().unwrap_or(0.0),
                step.values.get(2).copied().unwrap_or(0.0),
                step.values.get(3).copied().unwrap_or(0.0),
            )),
            2 => Signal::Colour(Vec3::new(
                step.values.get(1).copied().unwrap_or(0.0),
                step.values.get(2).copied().unwrap_or(0.0),
                step.values.get(3).copied().unwrap_or(0.0),
            )),
            _ => Signal::Float(step.values.get(1).copied().unwrap_or(0.0)),
        },
        VopKind::Parameter => match step.values.first().copied().unwrap_or(0.0) as i32 {
            1 => Signal::Vector(data.bound_vector()),
            2 => Signal::Vector(data.position),
            3 => Signal::Vector(data.normal),
            4 => Signal::Float(data.point as f32),
            5 => Signal::Float(data.prim as f32),
            _ => Signal::Float(data.bound_float()),
        },
        VopKind::Add => Signal::Float(a.to_float() + b.to_float()),
        VopKind::Subtract => Signal::Float(a.to_float() - b.to_float()),
        VopKind::Multiply => Signal::Float(a.to_float() * b.to_float()),
        VopKind::Divide => {
            let bottom = b.to_float();
            Signal::Float(if bottom.abs() < 1e-12 {
                0.0
            } else {
                a.to_float() / bottom
            })
        }
        VopKind::Dot => Signal::Float(a.to_vector().dot(b.to_vector())),
        VopKind::Cross => Signal::Vector(a.to_vector().cross(b.to_vector())),
        VopKind::Normalize => Signal::Vector(a.to_vector().normalize_or_zero()),
        VopKind::Length => Signal::Float(a.to_vector().length()),
        VopKind::Noise => {
            let position = match step.inputs.first() {
                Some(Some(_)) => a.to_vector(),
                _ => data.position,
            };
            Signal::Float(noise_value(step.values.as_slice(), position))
        }
        VopKind::Ramp => Signal::Colour(ramp_colour(&step.values, a.to_float())),
        VopKind::Mix => {
            let t = c.to_float().clamp(0.0, 1.0);
            Signal::Colour(a.to_colour().lerp(b.to_colour(), t))
        }
        VopKind::Compare => {
            let left = a.to_float();
            let right = b.to_float();
            let pass = match step.values.first().copied().unwrap_or(0.0) as i32 {
                1 => left <= right,
                2 => left > right,
                3 => left >= right,
                4 => (left - right).abs() < 1e-6,
                5 => (left - right).abs() >= 1e-6,
                _ => left < right,
            };
            Signal::Float(if pass { 1.0 } else { 0.0 })
        }
        VopKind::Switch => {
            if c.to_float() >= 0.5 {
                b
            } else {
                a
            }
        }
        VopKind::Sin => Signal::Float(a.to_float().sin()),
        VopKind::Cos => Signal::Float(a.to_float().cos()),
        VopKind::Pow => {
            let base = a.to_float();
            let power = b.to_float();
            if base < 0.0 || !power.is_finite() {
                Signal::Float(0.0)
            } else {
                Signal::Float(base.powf(power))
            }
        }
    }
}

/// Perlin noise at `position * frequency + offset`, scaled by `amplitude`. The
/// value is about -1 to 1, the same range as Houdini's noise.
fn noise_value(values: &[f32], position: Vec3) -> f32 {
    let frequency = values.first().copied().unwrap_or(1.0);
    let amplitude = values.get(1).copied().unwrap_or(1.0);
    let offset = Vec3::new(
        values.get(2).copied().unwrap_or(0.0),
        values.get(3).copied().unwrap_or(0.0),
        values.get(4).copied().unwrap_or(0.0),
    );
    let point = position * frequency + offset;
    let value =
        PERLIN.with(|perlin| perlin.get([point.x as f64, point.y as f64, point.z as f64]) as f32);
    value * amplitude
}

/// Linear interpolation between the four ramp stops. Values outside the first
/// and last stop clamp to their colours.
pub fn ramp_colour(values: &[f32], t: f32) -> Vec3 {
    let stop = |index: usize| {
        (
            values.get(index).copied().unwrap_or(index as f32 / 3.0),
            Vec3::new(
                values.get(4 + index * 3).copied().unwrap_or(0.0),
                values.get(5 + index * 3).copied().unwrap_or(0.0),
                values.get(6 + index * 3).copied().unwrap_or(0.0),
            ),
        )
    };
    let t = t.clamp(0.0, 1.0);
    let mut previous = stop(0);
    if t <= previous.0 {
        return previous.1;
    }
    for index in 1..4 {
        let next = stop(index);
        if t <= next.0 {
            let span = (next.0 - previous.0).max(1e-6);
            let weight = ((t - previous.0) / span).clamp(0.0, 1.0);
            return previous.1.lerp(next.1, weight);
        }
        previous = next;
    }
    previous.1
}

// ---- the network --------------------------------------------------------------

/// Which elements the graph runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Point,
    Primitive,
}

impl Class {
    pub fn label(self) -> &'static str {
        match self {
            Class::Point => "Point",
            Class::Primitive => "Primitive",
        }
    }

    fn from_index(index: i32) -> Self {
        if index == 1 {
            Class::Primitive
        } else {
            Class::Point
        }
    }
}

/// The network settings that live beside the graph.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub name: String,
    pub bind: String,
    pub class: Class,
}

impl Settings {
    pub fn from_values(values: &Values) -> Self {
        Self {
            name: values.string(P_NAME).to_string(),
            bind: values.string(P_BIND).to_string(),
            class: Class::from_index(values.iv(P_CLASS)),
        }
    }
}

pub const P_NAME: usize = 0;
pub const P_BIND: usize = 1;
pub const P_CLASS: usize = 2;
pub const P_GRAPH: usize = 3;

/// One output of the last cook, for the pane.
#[derive(Clone, Debug)]
pub struct OutputReport {
    pub name: String,
    pub kind: SocketKind,
    pub count: usize,
    pub samples: Vec<String>,
}

/// What the last cook did.
#[derive(Clone, Debug)]
pub struct Report {
    pub class: Class,
    pub bind: String,
    pub points: usize,
    pub prims: usize,
    pub nodes: usize,
    pub steps: usize,
    pub outputs: Vec<OutputReport>,
    pub milliseconds: f32,
}

fn sample_text(signal: Signal) -> String {
    match signal {
        Signal::Float(value) => format!("{value:.4}"),
        Signal::Vector(value) | Signal::Colour(value) => {
            format!("({:.3}, {:.3}, {:.3})", value.x, value.y, value.z)
        }
    }
}

/// Evaluate the whole graph over the geometry and write its outputs.
pub fn run(
    graph: &Graph,
    geometry: &Geometry,
    settings: &Settings,
) -> Result<(Geometry, Report), String> {
    let program = graph.compile()?;
    let start = Instant::now();
    let mut out = geometry.clone();
    let count = match settings.class {
        Class::Point => out.point_count(),
        Class::Primitive => out.tri_count(),
    };
    let mut slots = vec![Signal::Float(0.0); program.steps.len()];
    let mut columns: Vec<Vec<Signal>> = vec![Vec::with_capacity(count); program.outputs.len()];
    for index in 0..count {
        let mut data = PointData {
            attributes: match settings.class {
                Class::Point => &geometry.attributes,
                Class::Primitive => &geometry.prim_attributes,
            },
            position: Vec3::ZERO,
            normal: Vec3::Y,
            index,
            point: match settings.class {
                Class::Point => index,
                Class::Primitive => 0,
            },
            prim: match settings.class {
                Class::Point => 0,
                Class::Primitive => index,
            },
            bind: &settings.bind,
        };
        match settings.class {
            Class::Point => {
                data.position = geometry.positions[index];
                data.normal = geometry.normals.get(index).copied().unwrap_or(Vec3::Y);
            }
            Class::Primitive => {
                let triangle = &geometry.indices[index * 3..index * 3 + 3];
                let a = geometry.positions[triangle[0] as usize];
                let b = geometry.positions[triangle[1] as usize];
                let c = geometry.positions[triangle[2] as usize];
                data.position = (a + b + c) / 3.0;
                data.normal = (b - a).cross(c - a).normalize_or(Vec3::Y);
            }
        }
        program.eval(&mut slots, &data);
        for (output, column) in program.outputs.iter().zip(columns.iter_mut()) {
            column.push(slots[output.step]);
        }
    }
    let milliseconds = start.elapsed().as_secs_f32() * 1000.0;
    let mut report = Report {
        class: settings.class,
        bind: settings.bind.clone(),
        points: geometry.point_count(),
        prims: geometry.tri_count(),
        nodes: graph.nodes.len(),
        steps: program.steps(),
        outputs: Vec::new(),
        milliseconds,
    };
    for (output, column) in program.outputs.iter().zip(columns.iter()) {
        report.outputs.push(OutputReport {
            name: output.name.clone(),
            kind: output.kind,
            count: column.len(),
            samples: column.iter().take(3).copied().map(sample_text).collect(),
        });
        write_column(&mut out, settings.class, output, column);
    }
    Ok((out, report))
}

fn write_column(out: &mut Geometry, class: Class, output: &CompiledOutput, column: &[Signal]) {
    let store = match class {
        Class::Point => &mut out.attributes,
        Class::Primitive => &mut out.prim_attributes,
    };
    if output.kind == SocketKind::Float {
        store.floats.insert(
            output.name.clone(),
            column.iter().map(|signal| signal.to_float()).collect(),
        );
        return;
    }
    let values: Vec<Vec3> = column.iter().map(|signal| signal.to_vector()).collect();
    store.vectors.insert(output.name.clone(), values.clone());
    if class == Class::Point {
        match output.name.as_str() {
            "Cd" => out.colors = values,
            "N" => out.normals = values,
            "P" => out.positions = values,
            _ => {}
        }
    }
}

/// The node entry point: input 0 is the geometry, the graph comes from the text
/// parameter, and the report goes into the thread-local slot for the pane.
pub fn evaluate(inputs: &[Option<&Geometry>], values: &Values) -> Geometry {
    let Some(geometry) = inputs.first().and_then(|input| *input) else {
        return Geometry::new();
    };
    let settings = Settings::from_values(values);
    let graph = match Graph::parse(values.string(P_GRAPH)) {
        Ok(graph) => graph,
        Err(error) => {
            record_error(&error);
            return geometry.clone();
        }
    };
    match run(&graph, geometry, &settings) {
        Ok((out, report)) => {
            LAST_REPORT.with(|slot| *slot.borrow_mut() = Some(report));
            clear_last_error();
            out
        }
        Err(error) => {
            record_error(&error);
            geometry.clone()
        }
    }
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
    use crate::nodes::Value;

    fn values_for(graph: &Graph, bind: &str, class: Class) -> Values {
        let mut list = vec![Value::Float(0.0); P_GRAPH + 1];
        list[P_NAME] = Value::Text("vop".to_string());
        list[P_BIND] = Value::Text(bind.to_string());
        list[P_CLASS] = Value::Int(if class == Class::Primitive { 1 } else { 0 });
        list[P_GRAPH] = Value::Text(graph.to_text());
        Values(list)
    }

    /// A grid whose `amount` attribute runs from 0 to 1 along X.
    fn grid(divisions: usize) -> Geometry {
        let mut geometry = crate::geometry::grid_mesh(glam::Vec2::splat(4.0), divisions as u32);
        let amount: Vec<f32> = geometry
            .positions
            .iter()
            .map(|position| (position.x / 4.0 + 0.5).clamp(0.0, 1.0))
            .collect();
        geometry
            .attributes
            .floats
            .insert("amount".to_string(), amount);
        geometry
    }

    fn node(id: u32, kind: &str, inputs: Vec<Option<u32>>, values: Vec<f32>) -> VopNode {
        VopNode {
            id,
            kind: kind.to_string(),
            inputs,
            values,
        }
    }

    fn output(name: &str, from: u32) -> VopOutput {
        VopOutput {
            name: name.to_string(),
            from,
        }
    }

    fn first(name: &str, geometry: &Geometry) -> Signal {
        if let Some(column) = geometry.attributes.floats.get(name) {
            return Signal::Float(column[0]);
        }
        if let Some(column) = geometry.attributes.vectors.get(name) {
            return Signal::Vector(column[0]);
        }
        panic!("no attribute called {name}");
    }

    /// The four stop ramp, written out again so the check does not use the code
    /// under test.
    fn hand_ramp(values: &[f32], t: f32) -> Vec3 {
        let stop = |index: usize| {
            (
                values[index],
                Vec3::new(
                    values[4 + index * 3],
                    values[5 + index * 3],
                    values[6 + index * 3],
                ),
            )
        };
        let t = t.clamp(0.0, 1.0);
        let mut previous = stop(0);
        if t <= previous.0 {
            return previous.1;
        }
        for index in 1..4 {
            let next = stop(index);
            if t <= next.0 {
                let span = (next.0 - previous.0).max(1e-6);
                return previous
                    .1
                    .lerp(next.1, ((t - previous.0) / span).clamp(0.0, 1.0));
            }
            previous = next;
        }
        previous.1
    }

    #[test]
    fn a_constant_reaches_a_named_attribute() {
        let graph = Graph {
            nodes: vec![node(1, "Constant", vec![], vec![0.0, 2.5, 0.0, 0.0])],
            outputs: vec![output("f@amount2", 1)],
        };
        let input = grid(4);
        let values = values_for(&graph, "amount", Class::Point);
        let out = evaluate(&[Some(&input)], &values);
        let column = &out.attributes.floats["amount2"];
        assert_eq!(column.len(), input.point_count());
        assert!(column.iter().all(|value| (*value - 2.5).abs() < 1e-6));
    }

    #[test]
    fn noise_into_a_ramp_gives_the_hand_computed_colour() {
        let ramp = VopKind::Ramp.defaults();
        let graph = Graph {
            nodes: vec![
                node(1, "Noise", vec![None], vec![3.0, 1.0, 0.0, 0.0, 0.0]),
                node(2, "Ramp", vec![Some(1)], ramp.clone()),
            ],
            outputs: vec![output("Cd", 2), output("f@noise", 1)],
        };
        let input = grid(20);
        let values = values_for(&graph, "amount", Class::Point);
        let out = evaluate(&[Some(&input)], &values);
        assert_eq!(out.colors.len(), input.point_count());
        let noise = &out.attributes.floats["noise"];
        for (index, (value, colour)) in noise.iter().zip(&out.colors).enumerate() {
            let wanted = hand_ramp(&ramp, *value);
            assert!(
                (*colour - wanted).length() < 1e-4,
                "point {index}: noise {value} gave {colour:?}, the hand ramp is {wanted:?}"
            );
        }
        // The same graph on the same geometry gives the same colours.
        let again = evaluate(&[Some(&input)], &values);
        assert_eq!(again.colors, out.colors);
    }

    #[test]
    fn the_ramp_is_graded_across_the_grid() {
        let mut colours = Vec::new();
        let graph = Graph::default_graph();
        let input = grid(20);
        let values = values_for(&graph, "amount", Class::Point);
        let out = evaluate(&[Some(&input)], &values);
        for colour in &out.colors {
            if !colours.contains(colour) {
                colours.push(*colour);
            }
        }
        assert!(
            colours.len() > 20,
            "a graded colour needs many values, got {}",
            colours.len()
        );
    }

    #[test]
    fn a_parameter_reads_the_bound_attribute_per_point() {
        let graph = Graph {
            nodes: vec![
                node(1, "Parameter", vec![], vec![0.0]),
                node(2, "Constant", vec![], vec![0.0, 2.0, 0.0, 0.0]),
                node(3, "Multiply", vec![Some(1), Some(2)], vec![]),
            ],
            outputs: vec![output("f@twice", 3)],
        };
        let input = grid(6);
        let amount = input.attributes.floats["amount"].clone();
        let values = values_for(&graph, "amount", Class::Point);
        let out = evaluate(&[Some(&input)], &values);
        for (got, source) in out.attributes.floats["twice"].iter().zip(&amount) {
            assert!((got - source * 2.0).abs() < 1e-5, "{got} against {source}");
        }
        // The same graph reads a different attribute when the bind changes.
        let mut renamed = input.clone();
        let doubled: Vec<f32> = amount.iter().map(|value| value * 10.0).collect();
        renamed
            .attributes
            .floats
            .insert("weight".to_string(), doubled.clone());
        let values = values_for(&graph, "weight", Class::Point);
        let out = evaluate(&[Some(&renamed)], &values);
        for (got, source) in out.attributes.floats["twice"].iter().zip(&doubled) {
            assert!((got - source * 2.0).abs() < 1e-4, "{got} against {source}");
        }
    }

    #[test]
    fn a_missing_bound_attribute_reads_as_zero() {
        let graph = Graph {
            nodes: vec![node(1, "Parameter", vec![], vec![0.0])],
            outputs: vec![output("f@out", 1)],
        };
        let values = values_for(&graph, "nothing", Class::Point);
        let out = evaluate(&[Some(&grid(3))], &values);
        assert!(
            out.attributes.floats["out"]
                .iter()
                .all(|value| *value == 0.0)
        );
    }

    #[test]
    fn every_node_computes_a_real_value() {
        let cases: Vec<(Vec<f32>, &str, &str, Signal)> = vec![
            (
                vec![0.0, 2.5, 0.0, 0.0],
                "f@scalar",
                "scalar",
                Signal::Float(2.5),
            ),
            (
                vec![1.0, 0.6, 0.8, 0.0],
                "v@out",
                "out",
                Signal::Vector(Vec3::new(0.6, 0.8, 0.0)),
            ),
            (
                vec![2.0, 0.2, 0.4, 0.6],
                "c@tint",
                "tint",
                Signal::Colour(Vec3::new(0.2, 0.4, 0.6)),
            ),
        ];
        for (values, name, attribute, wanted) in &cases {
            let graph = Graph {
                nodes: vec![node(1, "Constant", vec![], values.clone())],
                outputs: vec![output(name, 1)],
            };
            let params = values_for(&graph, "amount", Class::Point);
            let out = evaluate(&[Some(&grid(2))], &params);
            let got = first(attribute, &out);
            match wanted {
                Signal::Float(value) => assert!((got.to_float() - value).abs() < 1e-6),
                Signal::Vector(value) | Signal::Colour(value) => {
                    assert!((got.to_vector() - *value).length() < 1e-6, "{got:?}")
                }
            }
        }

        // The arithmetic and vector nodes, from two constants.
        let graph = Graph {
            nodes: vec![
                node(1, "Constant", vec![], vec![0.0, 3.0, 0.0, 0.0]),
                node(2, "Constant", vec![], vec![0.0, 4.0, 0.0, 0.0]),
                node(3, "Add", vec![Some(1), Some(2)], vec![]),
                node(4, "Subtract", vec![Some(1), Some(2)], vec![]),
                node(5, "Multiply", vec![Some(1), Some(2)], vec![]),
                node(6, "Divide", vec![Some(1), Some(2)], vec![]),
                node(7, "Pow", vec![Some(1), Some(2)], vec![]),
                node(8, "Sin", vec![Some(1)], vec![]),
                node(9, "Cos", vec![Some(1)], vec![]),
                node(10, "Constant", vec![], vec![1.0, 3.0, 4.0, 0.0]),
                node(11, "Constant", vec![], vec![1.0, 0.0, 0.0, 1.0]),
                node(12, "Dot", vec![Some(10), Some(11)], vec![]),
                node(13, "Cross", vec![Some(10), Some(11)], vec![]),
                node(14, "Normalize", vec![Some(10)], vec![]),
                node(15, "Length", vec![Some(10)], vec![]),
                node(16, "Compare", vec![Some(1), Some(2)], vec![0.0]),
                node(17, "Switch", vec![Some(1), Some(2), Some(16)], vec![]),
                node(
                    18,
                    "Ramp",
                    vec![Some(6)],
                    vec![
                        0.0, 0.5, 0.75, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0,
                        1.0,
                    ],
                ),
                node(19, "Mix", vec![Some(1), Some(2), Some(16)], vec![]),
                node(20, "Noise", vec![Some(10)], vec![1.0, 1.0, 0.0, 0.0, 0.0]),
            ],
            outputs: vec![
                output("f@add", 3),
                output("f@sub", 4),
                output("f@mul", 5),
                output("f@div", 6),
                output("f@pow", 7),
                output("f@sin", 8),
                output("f@cos", 9),
                output("f@dot", 12),
                output("v@cross", 13),
                output("v@unit", 14),
                output("f@len", 15),
                output("f@test", 16),
                output("f@switch", 17),
                output("c@ramp", 18),
                output("f@noise", 20),
            ],
        };
        let values = values_for(&graph, "amount", Class::Point);
        let out = evaluate(&[Some(&grid(2))], &values);
        let check = |name: &str, wanted: f32| {
            let got = out.attributes.floats[name][0];
            assert!(
                (got - wanted).abs() < 1e-4,
                "{name} is {got}, wanted {wanted}"
            );
        };
        check("add", 7.0);
        check("sub", -1.0);
        check("mul", 12.0);
        check("div", 0.75);
        check("pow", 81.0);
        check("sin", 3.0f32.sin());
        check("cos", 3.0f32.cos());
        check("dot", 0.0);
        check("len", 5.0);
        check("test", 1.0);
        check("switch", 4.0);
        assert!((out.attributes.vectors["cross"][0] - Vec3::new(4.0, -3.0, 0.0)).length() < 1e-5);
        assert!((out.attributes.vectors["unit"][0] - Vec3::new(0.6, 0.8, 0.0)).length() < 1e-5);
        assert!(out.attributes.vectors["ramp"][0].is_finite());
        assert!(out.attributes.floats["noise"][0].abs() <= 1.5);
        assert_eq!(out.attributes.vectors["ramp"].len(), out.point_count());
        // Mix of 3 and 4 with a test that passes picks the second input.
        let mix = Graph {
            nodes: vec![
                node(1, "Constant", vec![], vec![2.0, 1.0, 0.0, 0.0]),
                node(2, "Constant", vec![], vec![2.0, 0.0, 0.0, 1.0]),
                node(3, "Constant", vec![], vec![0.0, 1.0, 0.0, 0.0]),
                node(4, "Mix", vec![Some(1), Some(2), Some(3)], vec![]),
            ],
            outputs: vec![output("c@mixed", 4)],
        };
        let params = values_for(&mix, "amount", Class::Point);
        let out = evaluate(&[Some(&grid(2))], &params);
        assert!((out.attributes.vectors["mixed"][0] - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-6);
    }

    #[test]
    fn a_primitive_output_lands_on_the_primitives() {
        let graph = Graph {
            nodes: vec![node(1, "Constant", vec![], vec![0.0, 1.0, 0.0, 0.0])],
            outputs: vec![output("f@face", 1)],
        };
        let input = crate::geometry::box_mesh(Vec3::splat(2.0), 2);
        let values = values_for(&graph, "amount", Class::Primitive);
        let out = evaluate(&[Some(&input)], &values);
        assert_eq!(out.prim_attributes.floats["face"].len(), input.tri_count());
        assert!(!out.attributes.floats.contains_key("face"));
        assert!(
            out.prim_attributes.floats["face"]
                .iter()
                .all(|value| *value == 1.0)
        );
    }

    #[test]
    fn an_output_name_sets_the_attribute_type() {
        let graph = Graph {
            nodes: vec![
                node(1, "Constant", vec![], vec![1.0, 1.0, 0.0, 0.0]),
                node(2, "Constant", vec![], vec![0.0, 0.5, 0.0, 0.0]),
            ],
            outputs: vec![
                output("f@scalar", 1),
                output("v@dir", 1),
                output("c@tint", 2),
            ],
        };
        let values = values_for(&graph, "amount", Class::Point);
        let out = evaluate(&[Some(&grid(2))], &values);
        assert!(out.attributes.floats.contains_key("scalar"));
        assert!(out.attributes.vectors.contains_key("dir"));
        assert!(out.attributes.vectors.contains_key("tint"));
        assert_eq!(out.attributes.vectors["dir"][0], Vec3::new(1.0, 0.0, 0.0));
    }

    #[test]
    fn the_default_graph_writes_a_colour() {
        let values = Values(vec![
            Value::Text("vop".to_string()),
            Value::Text("amount".to_string()),
            Value::Int(0),
            Value::Text(String::new()),
        ]);
        let input = grid(4);
        let out = evaluate(&[Some(&input)], &values);
        assert_eq!(out.colors.len(), input.point_count());
        assert!(out.colors.iter().all(|colour| colour.is_finite()));
        let report = last_report().expect("report");
        assert_eq!(report.nodes, 2);
        assert_eq!(report.steps, 2);
        assert_eq!(report.outputs.len(), 1);
        assert_eq!(report.outputs[0].name, "Cd");
        assert_eq!(report.outputs[0].kind, SocketKind::Colour);
    }

    #[test]
    fn a_new_node_joins_the_graph() {
        let mut graph = Graph::default_graph();
        let id = graph.add(VopKind::Multiply);
        assert_eq!(id, 3);
        let node = graph.node(id).expect("node");
        assert_eq!(node.kind, "Multiply");
        assert!(
            node.inputs.iter().flatten().count() >= 1,
            "the new node is wired"
        );
        // A wire that would make a loop is refused.
        let mut looped = graph.clone();
        looped.connect(1, 0, Some(3));
        assert_eq!(looped.node(1).and_then(|n| n.input(0)), None);
        assert!(looped.candidates(1, 0).iter().all(|id| *id != 3));
    }

    #[test]
    fn removing_a_node_clears_its_wires() {
        let mut graph = Graph::default_graph();
        graph.remove(1);
        assert!(graph.node(1).is_none());
        assert_eq!(graph.node(2).and_then(|node| node.input(0)), None);
        assert!(graph.compile().is_ok());
    }

    #[test]
    fn a_loop_and_an_unknown_node_are_reported() {
        let looped = Graph {
            nodes: vec![
                node(1, "Add", vec![Some(2), None], vec![]),
                node(2, "Add", vec![Some(1), None], vec![]),
            ],
            outputs: vec![output("f@v", 1)],
        };
        let error = looped.compile().err().expect("a loop must fail");
        assert!(error.contains("loop"), "{error}");

        let unknown = Graph::parse(r#"{"nodes":[{"id":1,"kind":"Wrangle"}],"outputs":[]}"#)
            .err()
            .expect("an unknown node must fail");
        assert!(unknown.contains("Wrangle"), "{unknown}");

        let damaged = Graph::parse("{").err().expect("bad json");
        assert!(damaged.contains("graph"), "{damaged}");
    }

    #[test]
    fn the_text_parameter_round_trips_the_graph() {
        let graph = Graph::default_graph();
        let text = graph.to_text();
        let back = Graph::parse(&text).expect("parse");
        assert_eq!(back, graph);
        let mut values = values_for(&graph, "amount", Class::Point);
        store_graph(&mut values, &graph);
        assert_eq!(graph_from_values(&values), graph);
    }
}
