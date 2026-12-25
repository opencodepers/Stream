//! The VOP network inside a POP chain: a small graph of typed nodes that reads
//! particle attributes, changes them with Math, Noise, Mix and Ramp nodes and
//! writes P, v, N or Cd back.
//!
//! The graph is JSON in one text parameter of the POP Network node, so a scene
//! saves and reloads it with everything else. Every cook compiles the graph to
//! a VEX snippet and runs that snippet through the same particle path as the
//! POP Wrangle node, so the two give the same result and the same error text.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The socket type a node reads or gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Socket {
    Float,
    Vector,
}

impl Socket {
    pub fn label(self) -> &'static str {
        match self {
            Socket::Float => "float",
            Socket::Vector => "vector",
        }
    }
}

/// What an input socket accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    Float,
    Vector,
    /// A float or a vector; the Math node uses this.
    Any,
}

impl Wanted {
    pub fn label(self) -> &'static str {
        match self {
            Wanted::Float => "float",
            Wanted::Vector => "vector",
            Wanted::Any => "number",
        }
    }

    pub fn accepts(self, socket: Option<Socket>) -> bool {
        match (self, socket) {
            (_, None) => false,
            (Wanted::Any, Some(_)) => true,
            (Wanted::Float, Some(Socket::Float)) => true,
            (Wanted::Vector, Some(Socket::Vector)) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    InputP,
    InputV,
    InputN,
    InputCd,
    InputAge,
    InputLife,
    InputMass,
    Math,
    Noise,
    Mix,
    Ramp,
    OutputP,
    OutputV,
    OutputN,
    OutputCd,
}

impl Kind {
    pub const ALL: [Kind; 15] = [
        Kind::InputP,
        Kind::InputV,
        Kind::InputN,
        Kind::InputCd,
        Kind::InputAge,
        Kind::InputLife,
        Kind::InputMass,
        Kind::Math,
        Kind::Noise,
        Kind::Mix,
        Kind::Ramp,
        Kind::OutputP,
        Kind::OutputV,
        Kind::OutputN,
        Kind::OutputCd,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::InputP => "InputP",
            Kind::InputV => "InputV",
            Kind::InputN => "InputN",
            Kind::InputCd => "InputCd",
            Kind::InputAge => "InputAge",
            Kind::InputLife => "InputLife",
            Kind::InputMass => "InputMass",
            Kind::Math => "Math",
            Kind::Noise => "Noise",
            Kind::Mix => "Mix",
            Kind::Ramp => "Ramp",
            Kind::OutputP => "OutputP",
            Kind::OutputV => "OutputV",
            Kind::OutputN => "OutputN",
            Kind::OutputCd => "OutputCd",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::InputP => "P (@P)",
            Kind::InputV => "v (@v)",
            Kind::InputN => "N (@N)",
            Kind::InputCd => "Cd (@Cd)",
            Kind::InputAge => "age (@age)",
            Kind::InputLife => "life (@life)",
            Kind::InputMass => "mass (@mass)",
            Kind::Math => "Math",
            Kind::Noise => "Noise",
            Kind::Mix => "Mix",
            Kind::Ramp => "Ramp",
            Kind::OutputP => "Output P",
            Kind::OutputV => "Output v",
            Kind::OutputN => "Output N",
            Kind::OutputCd => "Output Cd",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Kind::ALL
            .iter()
            .copied()
            .find(|kind| kind.name().eq_ignore_ascii_case(name.trim()))
    }

    pub fn is_output(self) -> bool {
        matches!(
            self,
            Kind::OutputP | Kind::OutputV | Kind::OutputN | Kind::OutputCd
        )
    }

    pub fn input_names(self) -> &'static [&'static str] {
        match self {
            Kind::InputP
            | Kind::InputV
            | Kind::InputN
            | Kind::InputCd
            | Kind::InputAge
            | Kind::InputLife
            | Kind::InputMass => &[],
            Kind::Math => &["a", "b"],
            Kind::Noise => &["p"],
            Kind::Mix => &["a", "b", "t"],
            Kind::Ramp => &["t"],
            Kind::OutputP | Kind::OutputV | Kind::OutputN | Kind::OutputCd => &["value"],
        }
    }

    pub fn input_kinds(self) -> &'static [Wanted] {
        match self {
            Kind::InputP
            | Kind::InputV
            | Kind::InputN
            | Kind::InputCd
            | Kind::InputAge
            | Kind::InputLife
            | Kind::InputMass => &[],
            Kind::Math => &[Wanted::Any, Wanted::Any],
            Kind::Noise => &[Wanted::Vector],
            Kind::Mix => &[Wanted::Vector, Wanted::Vector, Wanted::Float],
            Kind::Ramp => &[Wanted::Float],
            Kind::OutputP | Kind::OutputV | Kind::OutputN | Kind::OutputCd => &[Wanted::Vector],
        }
    }

    /// The output type, or None for an output node.
    pub fn fixed_output(self) -> Option<Socket> {
        match self {
            Kind::InputP | Kind::InputV | Kind::InputN | Kind::InputCd => Some(Socket::Vector),
            Kind::InputAge | Kind::InputLife | Kind::InputMass | Kind::Noise => {
                Some(Socket::Float)
            }
            Kind::Mix | Kind::Ramp => Some(Socket::Vector),
            Kind::Math => None,
            Kind::OutputP | Kind::OutputV | Kind::OutputN | Kind::OutputCd => None,
        }
    }

    pub fn defaults(self) -> Vec<f32> {
        match self {
            Kind::Math => vec![0.0],
            Kind::Noise => vec![2.0, 1.0, 0.0, 0.0, 0.0],
            Kind::Ramp => vec![
                0.0, 0.33, 0.66, 1.0, // stop positions
                0.02, 0.02, 0.05, // stop 0 colour
                0.15, 0.30, 0.75, // stop 1 colour
                0.95, 0.45, 0.12, // stop 2 colour
                1.0, 1.0, 1.0, // stop 3 colour
            ],
            _ => Vec::new(),
        }
    }

    pub fn value_labels(self) -> &'static [&'static str] {
        match self {
            Kind::Math => &["Operation"],
            Kind::Noise => &["Frequency", "Amplitude", "Offset X", "Offset Y", "Offset Z"],
            Kind::Ramp => &[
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
            _ => &[],
        }
    }

    pub fn value_choice(self, index: usize) -> Option<&'static [&'static str]> {
        match (self, index) {
            (Kind::Math, 0) => Some(&["Add", "Subtract", "Multiply", "Divide"]),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: u32,
    pub kind: String,
    #[serde(default)]
    pub inputs: Vec<Option<u32>>,
    #[serde(default)]
    pub values: Vec<f32>,
}

impl Node {
    pub fn kind_of(&self) -> Option<Kind> {
        Kind::from_name(&self.kind)
    }

    pub fn input(&self, slot: usize) -> Option<u32> {
        self.inputs.get(slot).copied().flatten()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Graph {
    #[serde(default)]
    pub nodes: Vec<Node>,
}

/// The JSON text a fresh VOP network starts with.
pub fn default_graph_text() -> String {
    Graph::default_graph().to_text()
}

impl Graph {
    pub fn parse(text: &str) -> Result<Graph, String> {
        if text.trim().is_empty() {
            return Ok(Graph::default_graph());
        }
        let graph: Graph = serde_json::from_str(text)
            .map_err(|error| format!("VOP Network could not read its graph: {error}"))?;
        for node in &graph.nodes {
            if node.kind_of().is_none() {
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

    /// Noise into a four stop Ramp, written to Cd: a fresh POP VOP node changes
    /// the particle colours at once.
    pub fn default_graph() -> Graph {
        Graph {
            nodes: vec![
                node(1, Kind::InputP, vec![]),
                node(2, Kind::Noise, vec![Some(1)]),
                node(3, Kind::Ramp, vec![Some(2)]),
                node(4, Kind::OutputCd, vec![Some(3)]),
            ],
        }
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

    /// The type of a node's output, or None for an output node or a missing
    /// node. Math is a vector when either wired input is a vector.
    pub fn output_kind(&self, id: u32) -> Option<Socket> {
        self.kind_of_with(id, &mut Vec::new())
    }

    fn kind_of_with(&self, id: u32, seen: &mut Vec<u32>) -> Option<Socket> {
        if seen.contains(&id) {
            return None;
        }
        let node = self.node(id)?;
        let kind = node.kind_of()?;
        if let Some(socket) = kind.fixed_output() {
            return Some(socket);
        }
        if kind != Kind::Math {
            return None;
        }
        seen.push(id);
        let mut output = Socket::Float;
        for slot in 0..2 {
            if let Some(source) = node.input(slot) {
                if self.kind_of_with(source, seen) == Some(Socket::Vector) {
                    output = Socket::Vector;
                }
            }
        }
        seen.pop();
        Some(output)
    }

    /// Add a node, wired to the newest node whose output type fits each input.
    pub fn add(&mut self, kind: Kind) -> u32 {
        let id = self.next_id();
        let mut node = Node {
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
                .find(|candidate| wanted.accepts(self.output_kind(candidate.id)))
            {
                node.inputs[slot] = Some(source.id);
            }
        }
        self.nodes.push(node);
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
    }

    pub fn connect(&mut self, node: u32, slot: usize, source: Option<u32>) {
        let Some(target_kind) = self.node(node).and_then(Node::kind_of) else {
            return;
        };
        let wanted = target_kind.input_kinds().get(slot).copied();
        let source = match (source, wanted) {
            (Some(source), Some(wanted))
                if source != node
                    && self.node(source).is_some()
                    && wanted.accepts(self.output_kind(source))
                    && !self.reaches(source, node) =>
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

    /// Every node that can feed `slot` of `node`, with a matching output type
    /// and no loop.
    pub fn candidates(&self, node: u32, slot: usize) -> Vec<u32> {
        let Some(wanted) = self
            .node(node)
            .and_then(Node::kind_of)
            .and_then(|kind| kind.input_kinds().get(slot).copied())
        else {
            return Vec::new();
        };
        self.nodes
            .iter()
            .filter(|candidate| candidate.id != node)
            .filter(|candidate| wanted.accepts(self.output_kind(candidate.id)))
            .filter(|candidate| !self.reaches(candidate.id, node))
            .map(|candidate| candidate.id)
            .collect()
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

    /// Compile the graph to a VEX snippet. Every node becomes one local
    /// variable, and every output node becomes an assignment to `@P`, `@v`,
    /// `@N` or `@Cd`.
    pub fn compile(&self) -> Result<String, String> {
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut state: BTreeMap<u32, u8> = BTreeMap::new();
        for node in &self.nodes {
            self.visit(node.id, &mut state, &mut order)?;
        }
        let mut code = String::new();
        for id in &order {
            let node = self
                .node(*id)
                .ok_or_else(|| format!("VOP Network lost node {id}"))?;
            let kind = node
                .kind_of()
                .ok_or_else(|| format!("VOP Network has no node called {}", node.kind))?;
            for (slot, wanted) in kind.input_kinds().iter().enumerate() {
                let name = kind.input_names()[slot];
                match node.input(slot) {
                    Some(source) => {
                        let socket = self.output_kind(source);
                        if !wanted.accepts(socket) {
                            let gives = socket.map(Socket::label).unwrap_or("no output");
                            return Err(format!(
                                "VOP Network node {id} input {name} wants a {}, but node {source} gives {gives}",
                                wanted.label()
                            ));
                        }
                    }
                    None if kind.is_output() => {
                        return Err(format!(
                            "VOP Network output {} has no input",
                            kind.label()
                        ));
                    }
                    None => {}
                }
            }
            let input = |slot: usize, fallback: &str| {
                node.input(slot)
                    .map(|source| format!("vop_{source}"))
                    .unwrap_or_else(|| fallback.to_string())
            };
            let value = |index: usize, fallback: f32| {
                node.values
                    .get(index)
                    .copied()
                    .filter(|value| value.is_finite())
                    .unwrap_or(fallback)
            };
            match kind {
                Kind::InputP => code.push_str(&format!("vector vop_{id} = @P;\n")),
                Kind::InputV => code.push_str(&format!("vector vop_{id} = @v;\n")),
                Kind::InputN => code.push_str(&format!("vector vop_{id} = @N;\n")),
                Kind::InputCd => code.push_str(&format!("vector vop_{id} = @Cd;\n")),
                Kind::InputAge => code.push_str(&format!("float vop_{id} = @age;\n")),
                Kind::InputLife => code.push_str(&format!("float vop_{id} = @life;\n")),
                Kind::InputMass => code.push_str(&format!("float vop_{id} = @mass;\n")),
                Kind::Math => {
                    let symbol = match value(0, 0.0) as i32 {
                        1 => "-",
                        2 => "*",
                        3 => "/",
                        _ => "+",
                    };
                    let output = match self.output_kind(*id) {
                        Some(Socket::Vector) => "vector",
                        _ => "float",
                    };
                    let a = input(0, "0.0");
                    let b = input(1, "0.0");
                    code.push_str(&format!(
                        "{output} vop_{id} = {a} {symbol} {b};\n"
                    ));
                }
                Kind::Noise => {
                    let p = input(0, "@P");
                    let frequency = number(value(0, 1.0));
                    let amplitude = number(value(1, 1.0));
                    let ox = number(value(2, 0.0));
                    let oy = number(value(3, 0.0));
                    let oz = number(value(4, 0.0));
                    code.push_str(&format!(
                        "float vop_{id} = noise({p} * {frequency} + {{{ox}, {oy}, {oz}}}) * {amplitude};\n"
                    ));
                }
                Kind::Mix => {
                    let a = input(0, "{0.0, 0.0, 0.0}");
                    let b = input(1, "{0.0, 0.0, 0.0}");
                    let t = input(2, "0.0");
                    code.push_str(&format!(
                        "vector vop_{id} = {a} + ({b} - {a}) * clamp({t}, 0.0, 1.0);\n"
                    ));
                }
                Kind::Ramp => {
                    let t = input(0, "0.0");
                    let stop = |index: usize| value(index, index as f32 / 3.0);
                    let colour = |index: usize| {
                        format!(
                            "{{{}, {}, {}}}",
                            number(value(4 + index * 3, 0.0)),
                            number(value(5 + index * 3, 0.0)),
                            number(value(6 + index * 3, 0.0))
                        )
                    };
                    let scaled = format!("vop_t{id}");
                    code.push_str(&format!("float {scaled} = clamp({t}, 0.0, 1.0);\n"));
                    code.push_str(&format!(
                        "vector vop_{id} = {};\n",
                        colour(0)
                    ));
                    for index in 1..4 {
                        let low = number(stop(index - 1));
                        let high = number(stop(index));
                        code.push_str(&format!(
                            "vop_{id} = vop_{id} + ({} - vop_{id}) * clamp(({scaled} - {low}) / max({high} - {low}, 0.000001), 0.0, 1.0);\n",
                            colour(index)
                        ));
                    }
                }
                Kind::OutputP | Kind::OutputV | Kind::OutputN | Kind::OutputCd => {
                    let attribute = match kind {
                        Kind::OutputP => "P",
                        Kind::OutputV => "v",
                        Kind::OutputN => "N",
                        _ => "Cd",
                    };
                    code.push_str(&format!("@{attribute} = {};\n", input(0, "")));
                }
            }
        }
        Ok(code)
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

fn node(id: u32, kind: Kind, inputs: Vec<Option<u32>>) -> Node {
    Node {
        id,
        kind: kind.name().to_string(),
        inputs,
        values: kind.defaults(),
    }
}

fn number(value: f32) -> String {
    let value = if value.is_finite() { value } else { 0.0 };
    let mut text = format!("{:.6}", value);
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.push('0');
    }
    if text == "-0.0" {
        text = "0.0".to_string();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_graph_writes_a_ramp_colour() {
        let graph = Graph::default_graph();
        let code = graph.compile().expect("default graph compiles");
        assert!(code.contains("noise(vop_1 * 2.0 + {0.0, 0.0, 0.0})"));
        assert!(code.contains("@Cd = vop_3;"));
        assert_eq!(Graph::parse(&default_graph_text()).expect("parse"), graph);
    }

    #[test]
    fn a_loop_and_a_bad_wire_are_reported() {
        let mut graph = Graph::default_graph();
        graph.node_mut(2).expect("noise").inputs[0] = Some(3);
        let error = graph.compile().expect_err("a loop must fail");
        assert!(error.contains("loop"), "{error}");

        let mut bad = Graph {
            nodes: vec![
                node(1, Kind::InputP, vec![]),
                node(2, Kind::Ramp, vec![Some(1)]),
            ],
        };
        let error = bad.compile().expect_err("a type mismatch must fail");
        assert!(error.contains("wants a float"), "{error}");
        bad.connect(2, 0, Some(1));
        assert_eq!(bad.node(2).unwrap().input(0), None);
    }

    #[test]
    fn math_output_follows_its_wired_inputs() {
        let mut graph = Graph {
            nodes: vec![
                node(1, Kind::InputP, vec![]),
                node(2, Kind::InputAge, vec![]),
                node(3, Kind::Math, vec![Some(2), None]),
                node(4, Kind::Math, vec![Some(1), Some(3)]),
            ],
        };
        assert_eq!(graph.output_kind(3), Some(Socket::Float));
        assert_eq!(graph.output_kind(4), Some(Socket::Vector));
        graph.connect(4, 0, Some(1));
        let code = graph.compile().expect("vector math compiles");
        assert!(code.contains("float vop_3 = vop_2 + 0.0;"));
        assert!(code.contains("vector vop_4 = vop_1 + vop_3;"));
    }
}
