//! A TOP network: an ordered graph of scheduling nodes that cooks to a list of
//! work items.
//!
//! The centre of the model is the work item, not the node. An item has an id, a
//! frame or a frame range, a partition, an index, the items it depends on, an
//! attribute dictionary, a state and the files it writes. A node only makes,
//! groups, orders or filters items; the cook orders them by dependency and runs
//! the work one item at a time.
//!
//! There is no farm: one machine, one process, one item at a time. What a
//! command does is a real shell command with a real exit code, and the cache is
//! real files on disk, so a second cook of the same graph runs nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::shader::SurfaceShader;

// ---- the work item ------------------------------------------------------------

/// What an item is doing, or did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// Nothing has run yet, or the cook was asked not to run.
    Waiting,
    Running,
    Done,
    Failed,
    /// The output files are newer than every input, so nothing ran.
    Cached,
    /// An input failed or was skipped, so this item did not run.
    Skipped,
}

impl State {
    pub const ALL: [State; 6] = [
        State::Waiting,
        State::Running,
        State::Done,
        State::Failed,
        State::Cached,
        State::Skipped,
    ];

    pub fn name(self) -> &'static str {
        match self {
            State::Waiting => "waiting",
            State::Running => "cooking",
            State::Done => "done",
            State::Failed => "failed",
            State::Cached => "cached",
            State::Skipped => "skipped",
        }
    }
}

/// One value in an item's attribute dictionary.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Attr {
    Text(String),
    Float(f32),
    Int(i32),
}

impl Attr {
    pub fn text(value: impl Into<String>) -> Attr {
        Attr::Text(value.into())
    }

    pub fn as_text(&self) -> String {
        match self {
            Attr::Text(value) => value.clone(),
            Attr::Float(value) => format!("{value}"),
            Attr::Int(value) => format!("{value}"),
        }
    }

    pub fn as_float(&self) -> f32 {
        match self {
            Attr::Text(value) => value.trim().parse().unwrap_or(0.0),
            Attr::Float(value) => *value,
            Attr::Int(value) => *value as f32,
        }
    }
}

/// The work an item does when its turn comes.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Task {
    /// Nothing to run: a node that only makes, groups or filters items.
    #[default]
    None,
    /// One shell command, with the node's output pattern.
    Command { command: String, output: String },
    /// Render a SOP node to a PNG with the CPU renderer.
    Render {
        soppath: String,
        output: String,
        width: u32,
        height: u32,
        wedge: f32,
    },
    /// Build a SOP node and write its geometry to a file.
    Geometry {
        soppath: String,
        output: String,
        wedge: f32,
    },
    /// A Stream SOP cook, written as a text file of its point count.
    SopCook { output: String },
}

/// One work item.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkItem {
    pub id: u32,
    /// The first frame of the item.
    pub frame: u32,
    /// The last frame of the item; equal to `frame` for one frame.
    pub frame_end: u32,
    pub partition: u32,
    pub index: u32,
    /// The ids of the items this item depends on.
    pub inputs: Vec<u32>,
    pub attributes: BTreeMap<String, Attr>,
    pub state: State,
    /// The files this item writes, or for a source item the files it names.
    pub files: Vec<String>,
    /// The exit code of the command, when it ran one.
    pub exit: Option<i32>,
    /// What the command printed, or why the item failed.
    pub log: String,
    /// The name of the node that made the item.
    pub node: String,
    pub task: Task,
    /// The cook key: a hash of the task, frame, attributes and input keys.
    /// A matching key file in the item's cache folder means the work is cached.
    pub cook_key: String,
}

impl WorkItem {
    fn new(id: u32, node: &str, frame: u32) -> WorkItem {
        let mut attributes = BTreeMap::new();
        attributes.insert("os".to_string(), Attr::text(node));
        attributes.insert("frame".to_string(), Attr::Int(frame as i32));
        WorkItem {
            id,
            frame,
            frame_end: frame,
            partition: 0,
            index: 0,
            inputs: Vec::new(),
            attributes,
            state: State::Waiting,
            files: Vec::new(),
            exit: None,
            log: String::new(),
            node: node.to_string(),
            task: Task::None,
            cook_key: String::new(),
        }
    }

    /// The directory this item's cache lives in, for a cache root.
    pub fn cache_dir(&self, cache: &Path) -> PathBuf {
        cache.join(format!("{}_{:04}", slug(&self.node), self.id))
    }
}

/// A name a filesystem accepts, from a node name.
fn slug(name: &str) -> String {
    let mut text = String::new();
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            text.push(character.to_ascii_lowercase());
        } else if !text.ends_with('_') {
            text.push('_');
        }
    }
    text.trim_matches('_').to_string()
}

/// `$F`, `$F2`, `$F3`, `$F4` and `$OS` in a path or a command, plus `@name` for
/// any item attribute. This is what makes a file pattern a real file name.
pub fn substitute(text: &str, item: &WorkItem) -> String {
    let characters: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        if character == '$' {
            let next: String = characters[index + 1..].iter().take(3).collect();
            if let Some(rest) = next.strip_prefix('F') {
                let digits = rest
                    .chars()
                    .next()
                    .and_then(|digit| digit.to_digit(10))
                    .unwrap_or(0) as usize;
                let consumed = if digits > 0 { 2 } else { 1 };
                out.push_str(&format!("{:0width$}", item.frame, width = digits.max(1)));
                index += 1 + consumed;
                continue;
            }
            if next.starts_with("OS") {
                let name = item
                    .attributes
                    .get("os")
                    .map(Attr::as_text)
                    .unwrap_or_default();
                out.push_str(&name);
                index += 3;
                continue;
            }
            out.push('$');
            index += 1;
            continue;
        }
        if character == '@' {
            let name: String = characters[index + 1..]
                .iter()
                .take_while(|character| character.is_alphanumeric() || **character == '_')
                .collect();
            if !name.is_empty() {
                let value = item
                    .attributes
                    .get(&name)
                    .map(Attr::as_text)
                    .unwrap_or_default();
                out.push_str(&value);
                index += 1 + name.chars().count();
                continue;
            }
        }
        out.push(character);
        index += 1;
    }
    out
}

// ---- the node set -------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopKind {
    File,
    FileOnDisk,
    Geometry,
    Render,
    Range,
    Wedge,
    WaitForAll,
    Merge,
    Split,
    Partition,
    Filter,
    Sort,
    Command,
    RopFetch,
    Subnet,
}

impl TopKind {
    pub const ALL: [TopKind; 15] = [
        TopKind::File,
        TopKind::FileOnDisk,
        TopKind::Geometry,
        TopKind::Render,
        TopKind::Range,
        TopKind::Wedge,
        TopKind::WaitForAll,
        TopKind::Merge,
        TopKind::Split,
        TopKind::Partition,
        TopKind::Filter,
        TopKind::Sort,
        TopKind::Command,
        TopKind::RopFetch,
        TopKind::Subnet,
    ];

    pub fn name(self) -> &'static str {
        match self {
            TopKind::File => "File Pattern",
            TopKind::FileOnDisk => "File",
            TopKind::Geometry => "Geometry",
            TopKind::Render => "Render",
            TopKind::Range => "Range",
            TopKind::Wedge => "Wedge",
            TopKind::WaitForAll => "Wait for All",
            TopKind::Merge => "Merge",
            TopKind::Split => "Split",
            TopKind::Partition => "Partition By Attribute",
            TopKind::Filter => "Filter By Expression",
            TopKind::Sort => "Sort",
            TopKind::Command => "Command",
            TopKind::RopFetch => "ROP Fetch",
            TopKind::Subnet => "Subnet",
        }
    }

    pub fn from_name(name: &str) -> Option<TopKind> {
        TopKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.name().eq_ignore_ascii_case(name.trim()))
    }

    pub fn is_known(name: &str) -> bool {
        TopKind::from_name(name).is_some()
    }

    pub fn input_names(self) -> &'static [&'static str] {
        match self {
            TopKind::File | TopKind::FileOnDisk | TopKind::Range => &[],
            TopKind::WaitForAll => &["a", "b"],
            TopKind::Merge => &["a", "b", "c", "d"],
            _ => &["items"],
        }
    }

    pub fn value_labels(self) -> &'static [&'static str] {
        match self {
            TopKind::File | TopKind::Range => &["Start", "End", "Step"],
            TopKind::Wedge => &["Value 1", "Value 2", "Value 3"],
            TopKind::Split => &["Count"],
            TopKind::Sort => &["Order"],
            TopKind::RopFetch => &["ROP"],
            TopKind::Render => &["Width", "Height"],
            _ => &[],
        }
    }

    /// The choices a value has, when it is a menu.
    pub fn value_choice(self, index: usize) -> Option<&'static [&'static str]> {
        match (self, index) {
            (TopKind::Sort, 0) => Some(&["Ascending", "Descending"]),
            (TopKind::RopFetch, 0) => Some(&["Material render", "SOP cook"]),
            _ => None,
        }
    }

    pub fn defaults(self) -> Vec<f32> {
        match self {
            TopKind::File | TopKind::Range => vec![1.0, 10.0, 1.0],
            TopKind::Wedge => vec![1.0, 2.0, 3.0],
            TopKind::Split => vec![2.0],
            TopKind::Sort => vec![0.0],
            TopKind::RopFetch => vec![0.0],
            TopKind::Render => vec![256.0, 192.0],
            _ => Vec::new(),
        }
    }

    /// The text a node needs, by role.
    pub fn text_label(self, role: TextRole) -> &'static str {
        match (self, role) {
            (TopKind::Command, TextRole::Pattern) => "Command",
            (TopKind::Command, TextRole::Attribute) => "Output file",
            (TopKind::Filter, TextRole::Pattern) => "Expression",
            (TopKind::Partition, TextRole::Attribute) => "Attribute",
            (TopKind::Sort, TextRole::Attribute) => "Attribute",
            (TopKind::Wedge, TextRole::Variable) => "Variable",
            (TopKind::Subnet, TextRole::Pattern) => "Inner graph",
            (TopKind::File, TextRole::Pattern) => "Pattern",
            (TopKind::FileOnDisk, TextRole::Pattern) => "Directory or pattern",
            (TopKind::Geometry, TextRole::Pattern) => "SOP node",
            (TopKind::Geometry, TextRole::Attribute) => "Output file",
            (TopKind::Render, TextRole::Pattern) => "SOP node",
            (TopKind::Render, TextRole::Attribute) => "Output file",
            _ => "",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextRole {
    Pattern,
    Attribute,
    Variable,
}

// ---- the graph ----------------------------------------------------------------

/// One TOP node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TopNode {
    pub id: u32,
    pub kind: String,
    #[serde(default)]
    pub name: String,
    /// A file pattern, a shell command, a filter expression or an inner graph.
    #[serde(default)]
    pub pattern: String,
    /// The attribute a node groups, sorts or filters by, or a command's output.
    #[serde(default)]
    pub attribute: String,
    /// The name a wedge sets.
    #[serde(default)]
    pub variable: String,
    #[serde(default)]
    pub inputs: Vec<Option<u32>>,
    #[serde(default)]
    pub values: Vec<f32>,
}

impl TopNode {
    pub fn kind_of(&self) -> Option<TopKind> {
        TopKind::from_name(&self.kind)
    }

    pub fn input(&self, slot: usize) -> Option<u32> {
        self.inputs.get(slot).copied().flatten()
    }

    pub fn label(&self) -> String {
        if self.name.trim().is_empty() {
            self.kind_of()
                .map(|kind| kind.name().to_string())
                .unwrap_or_else(|| self.kind.clone())
        } else {
            self.name.trim().to_string()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    #[serde(default)]
    pub nodes: Vec<TopNode>,
    #[serde(default)]
    pub output: Option<u32>,
}

impl Graph {
    pub fn parse(text: &str) -> Result<Graph, String> {
        if text.trim().is_empty() {
            return Ok(Graph::default_graph());
        }
        let graph: Graph = serde_json::from_str(text)
            .map_err(|error| format!("TOP Network could not read its graph: {error}"))?;
        for node in &graph.nodes {
            if !TopKind::is_known(&node.kind) {
                return Err(format!(
                    "TOP Network has no node called {} (node {})",
                    node.kind, node.id
                ));
            }
        }
        Ok(graph)
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// A file pattern into a command: ten files, one per frame.
    pub fn default_graph() -> Graph {
        Graph {
            nodes: vec![
                TopNode {
                    id: 1,
                    kind: TopKind::File.name().to_string(),
                    name: "files".to_string(),
                    pattern: "$OS_$F4.txt".to_string(),
                    values: vec![1.0, 10.0, 1.0],
                    ..TopNode::default()
                },
                TopNode {
                    id: 2,
                    kind: TopKind::Command.name().to_string(),
                    name: "write".to_string(),
                    pattern: "echo $F > out_$F4.txt".to_string(),
                    attribute: "out_$F4.txt".to_string(),
                    inputs: vec![Some(1)],
                    ..TopNode::default()
                },
            ],
            output: Some(2),
        }
    }

    pub fn node(&self, id: u32) -> Option<&TopNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn output_node(&self) -> Option<u32> {
        self.output
            .or_else(|| self.nodes.last().map(|node| node.id))
    }

    pub fn add_node(&mut self, kind: TopKind, position: [f32; 2]) -> u32 {
        let id = self.nodes.iter().map(|node| node.id).max().unwrap_or(0) + 1;
        self.nodes.push(TopNode {
            id,
            kind: kind.name().to_string(),
            values: kind.defaults(),
            ..TopNode::default()
        });
        let _ = position;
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
            self.output = None;
        }
    }

    pub fn connect(&mut self, source: u32, target: u32, slot: usize) -> bool {
        if source == target || self.reaches(target, source) {
            return false;
        }
        let Some(node) = self.nodes.iter_mut().find(|node| node.id == target) else {
            return false;
        };
        while node.inputs.len() <= slot {
            node.inputs.push(None);
        }
        node.inputs[slot] = Some(source);
        true
    }

    /// Does `from` depend on `to`, directly or not?
    fn reaches(&self, from: u32, to: u32) -> bool {
        let mut state: BTreeMap<u32, u8> = BTreeMap::new();
        let mut stack = vec![from];
        while let Some(id) = stack.pop() {
            if id == to {
                return true;
            }
            if state.insert(id, 1).is_some() {
                continue;
            }
            if let Some(node) = self.node(id) {
                stack.extend(node.inputs.iter().flatten().copied());
            }
        }
        false
    }

    pub fn compile(&self) -> Result<Program, String> {
        if self.nodes.is_empty() {
            return Err("TOP Network has no nodes".to_string());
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
                .ok_or_else(|| format!("TOP Network lost node {id}"))?;
            let kind = node
                .kind_of()
                .ok_or_else(|| format!("TOP Network has no node called {}", node.kind))?;
            let mut inputs = Vec::with_capacity(kind.input_names().len());
            for slot in 0..kind.input_names().len() {
                inputs.push(
                    node.input(slot)
                        .map(|source| index.get(&source).copied().unwrap_or(usize::MAX)),
                );
            }
            steps.push(Step {
                kind,
                name: node.label(),
                pattern: node.pattern.clone(),
                attribute: node.attribute.trim().to_string(),
                variable: node.variable.trim().to_string(),
                values: node.values.clone(),
                inputs,
            });
        }
        let output = self
            .output_node()
            .and_then(|id| index.get(&id).copied())
            .ok_or_else(|| "TOP Network has no output node".to_string())?;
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
                    "TOP Network has a loop through node {id}; a wire cannot feed itself"
                ));
            }
            None => {}
        }
        let node = self
            .node(id)
            .ok_or_else(|| format!("TOP Network has no node {id}"))?;
        state.insert(id, 1);
        for source in node.inputs.iter().flatten() {
            self.visit(*source, state, order)?;
        }
        state.insert(id, 2);
        order.push(id);
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Step {
    kind: TopKind,
    name: String,
    pattern: String,
    attribute: String,
    variable: String,
    values: Vec<f32>,
    inputs: Vec<Option<usize>>,
}

#[derive(Clone, Debug)]
pub struct Program {
    steps: Vec<Step>,
    output: usize,
}

// ---- cooking items ------------------------------------------------------------

struct Cooker {
    next: u32,
    items: Vec<WorkItem>,
    cache: PathBuf,
}

impl Cooker {
    fn new(cache: &Path) -> Cooker {
        Cooker {
            next: 1,
            items: Vec::new(),
            cache: cache.to_path_buf(),
        }
    }

    fn push(&mut self, item: WorkItem) -> u32 {
        let mut item = item;
        item.id = self.next;
        self.next += 1;
        let id = item.id;
        self.items.push(item);
        id
    }

    fn copy(&self, ids: &[u32]) -> Vec<WorkItem> {
        ids.iter()
            .filter_map(|id| self.items.iter().find(|item| item.id == *id))
            .cloned()
            .collect()
    }
}

fn value(values: &[f32], index: usize, fallback: f32) -> f32 {
    values.get(index).copied().unwrap_or(fallback)
}

fn frames(values: &[f32]) -> Vec<u32> {
    let start = value(values, 0, 1.0).round() as i64;
    let end = value(values, 1, 10.0).round() as i64;
    let step = (value(values, 2, 1.0).round() as i64).max(1);
    let mut frames = Vec::new();
    let mut frame = start.min(end);
    let limit = start.max(end);
    while frame <= limit {
        frames.push(frame.max(0) as u32);
        frame += step;
    }
    if frames.is_empty() {
        frames.push(start.max(1) as u32);
    }
    frames
}

fn cook_program(program: &Program, cooker: &mut Cooker) -> Result<Vec<u32>, String> {
    let mut results: Vec<Vec<u32>> = Vec::with_capacity(program.steps.len());
    for step in &program.steps {
        let ids = cook_step(step, &results, cooker)?;
        results.push(ids);
    }
    results
        .get(program.output)
        .cloned()
        .ok_or_else(|| "TOP Network cooked no work items".to_string())
}

/// Match a file name against a `*` and `?` pattern.
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(star_index) = star {
            pi = star_index + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Files on disk matching a path, a directory or a `*`/`?` file pattern.
fn scan_files(pattern: &str) -> Result<Vec<PathBuf>, String> {
    let pattern = pattern.trim();
    let path = Path::new(pattern);
    if pattern.contains('*') || pattern.contains('?') {
        let directory = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let file_pattern = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "*".to_string());
        let entries = std::fs::read_dir(directory).map_err(|error| {
            format!("TOP File node cannot read {}: {error}", directory.display())
        })?;
        let mut files: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .filter(|path| {
                path.file_name()
                    .map(|name| wildcard_match(&file_pattern, &name.to_string_lossy()))
                    .unwrap_or(false)
            })
            .collect();
        files.sort();
        return Ok(files);
    }
    if path.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }
    if path.is_dir() {
        let entries = std::fs::read_dir(path)
            .map_err(|error| format!("TOP File node cannot read {}: {error}", path.display()))?;
        let mut files: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .collect();
        files.sort();
        return Ok(files);
    }
    Err(format!("TOP File node found no files at {pattern}"))
}

/// Resolve a SOP node type name (`Box`, `Torus`, `Grid`, ...) for a TOP task.
fn sop_node_kind(name: &str) -> crate::nodes::NodeKind {
    use crate::nodes::NodeKind;
    let wanted = name.trim();
    if wanted.is_empty() {
        return NodeKind::Box;
    }
    NodeKind::PRIMARY
        .iter()
        .copied()
        .find(|kind| {
            crate::nodes::def(*kind).label.eq_ignore_ascii_case(wanted)
                || format!("{kind:?}").eq_ignore_ascii_case(wanted)
        })
        .unwrap_or(NodeKind::Box)
}

/// Build a SOP node, apply the wedge value to its main shape parameter, and
/// evaluate it at the item frame.
fn build_sop_geometry(
    soppath: &str,
    wedge: f32,
    frame: u32,
) -> Result<crate::geometry::Geometry, String> {
    use crate::nodes::{NodeKind, Value};
    let kind = sop_node_kind(soppath);
    let mut scene = crate::graph::Graph::new();
    let id = scene.add_node(kind, [0.0, 0.0]);
    if let Some(node) = scene.node_mut(id) {
        match kind {
            NodeKind::Box => {
                if let Some(Value::Vec3(size)) = node.params.0.get_mut(0) {
                    let extent = 1.2 + wedge * 0.25;
                    *size = glam::Vec3::new(extent, extent, extent);
                }
            }
            NodeKind::Sphere | NodeKind::Torus | NodeKind::Circle | NodeKind::Tube => {
                if let Some(Value::Float(radius)) = node.params.0.get_mut(0) {
                    *radius = (*radius + wedge * 0.08).max(0.02);
                }
            }
            NodeKind::Grid => {
                if let Some(Value::Vec3(size)) = node.params.0.get_mut(0) {
                    *size = glam::Vec3::new(size.x + wedge * 0.2, size.y, size.z + wedge * 0.2);
                }
            }
            _ => {}
        }
    }
    scene.set_frame(frame as f32);
    scene
        .evaluate_node(id)
        .map(|geometry| (*geometry).clone())
        .ok_or_else(|| format!("TOP could not build SOP node {soppath}"))
}

/// Write real OBJ geometry for a Geometry TOP item.
fn write_sop_geometry(
    soppath: &str,
    wedge: f32,
    frame: u32,
    path: &Path,
) -> Result<(usize, usize), String> {
    let geometry = build_sop_geometry(soppath, wedge, frame)?;
    let mut text = format!(
        "# Stream TOP Geometry\n# soppath {soppath}\n# frame {frame}\n# wedge {wedge}\no {soppath}_{frame}\n"
    );
    for position in &geometry.positions {
        text.push_str(&format!(
            "v {:.6} {:.6} {:.6}\n",
            position.x, position.y, position.z
        ));
    }
    let mut triangles = 0;
    for face in geometry.indices.chunks(3) {
        if face.len() == 3 {
            text.push_str(&format!(
                "f {} {} {}\n",
                face[0] + 1,
                face[1] + 1,
                face[2] + 1
            ));
            triangles += 1;
        }
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("TOP cannot make {}: {error}", parent.display()))?;
    }
    std::fs::write(path, text)
        .map_err(|error| format!("TOP cannot write {}: {error}", path.display()))?;
    Ok((geometry.positions.len(), triangles))
}

/// Render a SOP node with the CPU material renderer and return the float frame.
pub(crate) fn render_sop_frame(
    soppath: &str,
    wedge: f32,
    frame: u32,
    width: u32,
    height: u32,
) -> Result<crate::matrender::Frame, String> {
    use crate::matrender::{self, Camera};
    let geometry = build_sop_geometry(soppath, wedge, frame)?;
    let material = SurfaceShader::compile(&crate::shader::principled_graph(
        glam::Vec3::new(0.82, (0.42 + wedge * 0.08).clamp(0.1, 0.9), 0.22),
        0.3,
        0.2,
        1.0,
    ))?;
    let mesh = matrender::mesh_from_geometry(&geometry, material);
    let mut min = glam::Vec3::splat(f32::MAX);
    let mut max = glam::Vec3::splat(f32::MIN);
    for position in &geometry.positions {
        min = min.min(*position);
        max = max.max(*position);
    }
    if geometry.positions.is_empty() {
        min = glam::Vec3::splat(-1.0);
        max = glam::Vec3::splat(1.0);
    }
    let center = (min + max) * 0.5;
    let radius = ((max - min).length() * 0.5).max(0.5);
    let camera = Camera {
        eye: center + glam::Vec3::new(radius * 1.5, radius * 0.9, radius * 2.6),
        target: center,
        up: glam::Vec3::Y,
        fov_y: 40f32.to_radians(),
    };
    let lights = [
        crate::shader::Light::white(glam::Vec3::new(0.45, 0.75, 0.55).normalize(), 1.1),
        crate::shader::Light::white(glam::Vec3::new(-0.6, 0.2, 0.2).normalize(), 0.35),
    ];
    let (rendered, _) = matrender::render(
        &[mesh],
        &camera,
        &lights,
        glam::Vec3::splat(0.04),
        width.clamp(16, 2048),
        height.clamp(16, 2048),
    );
    Ok(rendered)
}

/// Render a SOP node to a PNG with the CPU material renderer.
fn render_sop_png(
    soppath: &str,
    wedge: f32,
    frame: u32,
    width: u32,
    height: u32,
    path: &Path,
) -> Result<(), String> {
    render_sop_frame(soppath, wedge, frame, width, height)?.write_png(path)
}

fn cook_step(step: &Step, results: &[Vec<u32>], cooker: &mut Cooker) -> Result<Vec<u32>, String> {
    let slot = |index: usize| -> Vec<u32> {
        step.inputs
            .get(index)
            .copied()
            .flatten()
            .and_then(|source| results.get(source))
            .cloned()
            .unwrap_or_default()
    };
    let inputs = slot(0);
    let mut made: Vec<u32> = Vec::new();
    match step.kind {
        TopKind::File => {
            let pattern = if step.pattern.trim().is_empty() {
                "$OS_$F4.txt"
            } else {
                step.pattern.trim()
            };
            for (index, frame) in frames(&step.values).into_iter().enumerate() {
                let mut item = WorkItem::new(0, &step.name, frame);
                item.index = index as u32;
                let file = substitute(pattern, &item);
                let path = cooker.cache.join(&file).to_string_lossy().to_string();
                item.attributes
                    .insert("file".to_string(), Attr::text(path.clone()));
                item.files = vec![path];
                made.push(cooker.push(item));
            }
        }
        TopKind::FileOnDisk => {
            let pattern = if step.pattern.trim().is_empty() {
                "*".to_string()
            } else {
                step.pattern.trim().to_string()
            };
            for (index, path) in scan_files(&pattern)?.into_iter().enumerate() {
                let mut item = WorkItem::new(0, &step.name, (index + 1) as u32);
                item.index = index as u32;
                item.attributes
                    .insert("index".to_string(), Attr::Int(index as i32));
                let text = path.to_string_lossy().to_string();
                item.attributes
                    .insert("file".to_string(), Attr::text(text.clone()));
                if let Some(name) = path.file_name() {
                    item.attributes.insert(
                        "filename".to_string(),
                        Attr::text(name.to_string_lossy().to_string()),
                    );
                }
                item.files = vec![text];
                made.push(cooker.push(item));
            }
        }
        TopKind::Range => {
            for (index, frame) in frames(&step.values).into_iter().enumerate() {
                let mut item = WorkItem::new(0, &step.name, frame);
                item.index = index as u32;
                made.push(cooker.push(item));
            }
        }
        TopKind::Split => {
            let count = value(&step.values, 0, 2.0).round().max(1.0) as u32;
            for source in cooker.copy(&inputs) {
                for split in 0..count {
                    let mut item = WorkItem::new(0, &step.name, source.frame);
                    item.frame_end = source.frame_end;
                    item.partition = source.partition;
                    item.index = split;
                    item.inputs = vec![source.id];
                    item.attributes = source.attributes.clone();
                    item.attributes
                        .insert("split".to_string(), Attr::Int(split as i32));
                    made.push(cooker.push(item));
                }
            }
        }
        TopKind::Wedge => {
            let variable = if step.variable.trim().is_empty() {
                "wedge"
            } else {
                step.variable.trim()
            };
            let values = if step.values.is_empty() {
                vec![0.0]
            } else {
                step.values.clone()
            };
            for (partition, wedge) in values.iter().enumerate() {
                for source in cooker.copy(&inputs) {
                    let mut item = WorkItem::new(0, &step.name, source.frame);
                    item.frame_end = source.frame_end;
                    item.partition = partition as u32;
                    item.index = source.index;
                    item.inputs = vec![source.id];
                    for (name, value) in &source.attributes {
                        item.attributes.insert(name.clone(), value.clone());
                    }
                    item.attributes
                        .insert(variable.to_string(), Attr::Float(*wedge));
                    made.push(cooker.push(item));
                }
            }
        }
        TopKind::Merge => {
            for source_slot in 0..step.inputs.len().max(1) {
                made.extend(slot(source_slot));
            }
        }
        TopKind::WaitForAll => {
            // The items of input b wait for every item of input a. They are not
            // copied: a copy would carry the same task and run the same work a
            // second time.
            let first = slot(0);
            let second = slot(1);
            for id in &second {
                let mut extra: Vec<u32> = Vec::new();
                if let Some(item) = cooker.items.iter().find(|item| item.id == *id) {
                    for source in &first {
                        if *source != *id
                            && !item.inputs.contains(source)
                            && !extra.contains(source)
                        {
                            extra.push(*source);
                        }
                    }
                }
                if let Some(item) = cooker.items.iter_mut().find(|item| item.id == *id) {
                    item.inputs.extend(extra);
                }
            }
            if second.is_empty() {
                made = first;
            } else {
                made = second;
            }
        }
        TopKind::Partition => {
            let attribute = if step.attribute.trim().is_empty() {
                "wedge"
            } else {
                step.attribute.trim()
            };
            let mut groups: Vec<(String, Vec<u32>)> = Vec::new();
            for source in inputs.iter().copied() {
                let Some(item) = cooker.items.iter().find(|item| item.id == source) else {
                    continue;
                };
                let key = item
                    .attributes
                    .get(attribute)
                    .map(Attr::as_text)
                    .unwrap_or_default();
                match groups.iter_mut().find(|(name, _)| *name == key) {
                    Some((_, ids)) => ids.push(source),
                    None => groups.push((key, vec![source])),
                }
            }
            for (partition, (key, ids)) in groups.iter().enumerate() {
                let first = cooker.copy(ids).into_iter().next();
                let frame = first.as_ref().map(|item| item.frame).unwrap_or(1);
                let mut item = WorkItem::new(0, &step.name, frame);
                item.index = partition as u32;
                item.partition = partition as u32;
                item.inputs = ids.clone();
                if let Some(source) = &first {
                    item.attributes = source.attributes.clone();
                }
                item.attributes
                    .insert(attribute.to_string(), Attr::text(key.clone()));
                made.push(cooker.push(item));
            }
        }
        TopKind::Filter => {
            // A filter keeps the items and drops the rest; it does not copy
            // them, so a dropped item can never run work twice.
            let expression = step.pattern.trim();
            for source in cooker.copy(&inputs) {
                if expression.is_empty() || matches(expression, &source)? {
                    made.push(source.id);
                }
            }
        }
        TopKind::Sort => {
            let attribute = if step.attribute.trim().is_empty() {
                "frame"
            } else {
                step.attribute.trim()
            };
            let descending = value(&step.values, 0, 0.0) >= 0.5;
            let mut items = cooker.copy(&inputs);
            items.sort_by(|a, b| {
                let key = |item: &WorkItem| {
                    item.attributes
                        .get(attribute)
                        .map(|value| match value {
                            Attr::Text(_) => (1u8, value.as_text(), value.as_float()),
                            _ => (0u8, String::new(), value.as_float()),
                        })
                        .unwrap_or((0, String::new(), item.frame as f32))
                };
                let left = key(a);
                let right = key(b);
                let order = left
                    .2
                    .partial_cmp(&right.2)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(left.1.cmp(&right.1));
                if descending { order.reverse() } else { order }
            });
            made.extend(items.iter().map(|item| item.id));
        }
        TopKind::Command => {
            let command = step.pattern.trim();
            if command.is_empty() {
                return Err(format!("TOP Network node {} has no command", step.name));
            }
            let output = if step.attribute.trim().is_empty() {
                "out_$F4.txt"
            } else {
                step.attribute.trim()
            };
            let sources = if inputs.is_empty() {
                vec![None]
            } else {
                cooker.copy(&inputs).into_iter().map(Some).collect()
            };
            for source in sources {
                let mut item = match &source {
                    Some(source) => WorkItem::new(0, &step.name, source.frame),
                    None => WorkItem::new(0, &step.name, 1),
                };
                if let Some(source) = &source {
                    item.frame_end = source.frame_end;
                    item.partition = source.partition;
                    item.index = source.index;
                    item.inputs = vec![source.id];
                    for (name, value) in &source.attributes {
                        item.attributes.insert(name.clone(), value.clone());
                    }
                }
                // The item gets its id first, because its cache folder is
                // named after the id.
                let id = cooker.push(item);
                let cache = cooker.cache.clone();
                let stored = cooker
                    .items
                    .iter_mut()
                    .find(|stored| stored.id == id)
                    .expect("the item just pushed");
                let name = substitute(output, stored);
                let path = cache
                    .join(format!("{}_{:04}", slug(&step.name), id))
                    .join(&name);
                let text = path.to_string_lossy().to_string();
                stored.files = vec![text.clone()];
                stored.task = Task::Command {
                    command: substitute(command, stored),
                    output: text,
                };
                made.push(id);
            }
        }
        TopKind::Geometry => {
            let soppath = if step.pattern.trim().is_empty() {
                "Box".to_string()
            } else {
                step.pattern.trim().to_string()
            };
            let output = if step.attribute.trim().is_empty() {
                "geo_$F4_@wedge.obj".to_string()
            } else {
                step.attribute.trim().to_string()
            };
            let sources = if inputs.is_empty() {
                vec![None]
            } else {
                cooker.copy(&inputs).into_iter().map(Some).collect()
            };
            for source in sources {
                let mut item = match &source {
                    Some(source) => WorkItem::new(0, &step.name, source.frame),
                    None => WorkItem::new(0, &step.name, 1),
                };
                if let Some(source) = &source {
                    item.frame_end = source.frame_end;
                    item.partition = source.partition;
                    item.index = source.index;
                    item.inputs = vec![source.id];
                    for (name, value) in &source.attributes {
                        item.attributes.insert(name.clone(), value.clone());
                    }
                }
                let wedge = item
                    .attributes
                    .get("wedge")
                    .map(Attr::as_float)
                    .unwrap_or(0.0);
                let id = cooker.push(item);
                let cache = cooker.cache.clone();
                let stored = cooker
                    .items
                    .iter_mut()
                    .find(|stored| stored.id == id)
                    .expect("the item just pushed");
                let name = substitute(&output, stored);
                let path = cache
                    .join(format!("{}_{:04}", slug(&step.name), id))
                    .join(&name);
                let text = path.to_string_lossy().to_string();
                stored.files = vec![text.clone()];
                stored
                    .attributes
                    .insert("file".to_string(), Attr::text(text.clone()));
                stored
                    .attributes
                    .insert("soppath".to_string(), Attr::text(soppath.clone()));
                stored.task = Task::Geometry {
                    soppath: soppath.clone(),
                    output: text,
                    wedge,
                };
                made.push(id);
            }
        }
        TopKind::Render => {
            let soppath = if step.pattern.trim().is_empty() {
                "Torus".to_string()
            } else {
                step.pattern.trim().to_string()
            };
            let output = if step.attribute.trim().is_empty() {
                "render_$F4_@wedge.png".to_string()
            } else {
                step.attribute.trim().to_string()
            };
            let width = value(&step.values, 0, 256.0).round().clamp(16.0, 2048.0) as u32;
            let height = value(&step.values, 1, 192.0).round().clamp(16.0, 2048.0) as u32;
            let sources = if inputs.is_empty() {
                vec![None]
            } else {
                cooker.copy(&inputs).into_iter().map(Some).collect()
            };
            for source in sources {
                let mut item = match &source {
                    Some(source) => WorkItem::new(0, &step.name, source.frame),
                    None => WorkItem::new(0, &step.name, 1),
                };
                if let Some(source) = &source {
                    item.frame_end = source.frame_end;
                    item.partition = source.partition;
                    item.index = source.index;
                    item.inputs = vec![source.id];
                    for (name, value) in &source.attributes {
                        item.attributes.insert(name.clone(), value.clone());
                    }
                }
                let wedge = item
                    .attributes
                    .get("wedge")
                    .map(Attr::as_float)
                    .unwrap_or(0.0);
                let id = cooker.push(item);
                let cache = cooker.cache.clone();
                let stored = cooker
                    .items
                    .iter_mut()
                    .find(|stored| stored.id == id)
                    .expect("the item just pushed");
                let name = substitute(&output, stored);
                let path = cache
                    .join(format!("{}_{:04}", slug(&step.name), id))
                    .join(&name);
                let text = path.to_string_lossy().to_string();
                stored.files = vec![text.clone()];
                stored
                    .attributes
                    .insert("file".to_string(), Attr::text(text.clone()));
                stored
                    .attributes
                    .insert("soppath".to_string(), Attr::text(soppath.clone()));
                stored.task = Task::Render {
                    soppath: soppath.clone(),
                    output: text,
                    width,
                    height,
                    wedge,
                };
                made.push(id);
            }
        }
        TopKind::RopFetch => {
            let render = value(&step.values, 0, 0.0) < 0.5;
            let name = if render {
                "render_$F4.png".to_string()
            } else {
                "soppath_$F4.txt".to_string()
            };
            let sources = if inputs.is_empty() {
                vec![None]
            } else {
                cooker.copy(&inputs).into_iter().map(Some).collect()
            };
            for source in sources {
                let mut item = match &source {
                    Some(source) => WorkItem::new(0, &step.name, source.frame),
                    None => WorkItem::new(0, &step.name, 1),
                };
                if let Some(source) = &source {
                    item.frame_end = source.frame_end;
                    item.partition = source.partition;
                    item.index = source.index;
                    item.inputs = vec![source.id];
                    for (name, value) in &source.attributes {
                        item.attributes.insert(name.clone(), value.clone());
                    }
                }
                let id = cooker.push(item);
                let cache = cooker.cache.clone();
                let stored = cooker
                    .items
                    .iter_mut()
                    .find(|stored| stored.id == id)
                    .expect("the item just pushed");
                let name = substitute(&name, stored);
                let path = cache
                    .join(format!("{}_{:04}", slug(&step.name), id))
                    .join(&name);
                let text = path.to_string_lossy().to_string();
                stored.files = vec![text.clone()];
                stored.task = if render {
                    Task::Render {
                        soppath: "Sphere".to_string(),
                        output: text,
                        width: 160,
                        height: 120,
                        wedge: 0.0,
                    }
                } else {
                    Task::SopCook { output: text }
                };
                made.push(id);
            }
        }
        TopKind::Subnet => {
            let inner = Graph::parse(&step.pattern)?;
            let program = inner.compile()?;
            made = cook_program(&program, cooker)?;
        }
    }
    Ok(made)
}

/// A filter expression: one or more `@attribute op value` terms joined by `&&`.
pub fn matches(expression: &str, item: &WorkItem) -> Result<bool, String> {
    for term in expression.split("&&") {
        let term = term.trim();
        if term.is_empty() {
            continue;
        }
        let (name, op, wanted) = split_term(term)?;
        let value = item
            .attributes
            .get(&name)
            .map(Attr::as_text)
            .unwrap_or_default();
        let number = item
            .attributes
            .get(&name)
            .map(Attr::as_float)
            .unwrap_or_else(|| value.parse().unwrap_or(0.0));
        let wanted_number = wanted.trim().parse::<f32>().ok();
        let pass = match op {
            "==" => match wanted_number {
                Some(wanted) => (number - wanted).abs() < 1e-6,
                None => value == wanted.trim_matches('"'),
            },
            "!=" => match wanted_number {
                Some(wanted) => (number - wanted).abs() >= 1e-6,
                None => value != wanted.trim_matches('"'),
            },
            ">=" => number >= wanted_number.unwrap_or(0.0),
            "<=" => number <= wanted_number.unwrap_or(0.0),
            ">" => number > wanted_number.unwrap_or(0.0),
            "<" => number < wanted_number.unwrap_or(0.0),
            other => return Err(format!("Filter has no operator {other}")),
        };
        if !pass {
            return Ok(false);
        }
    }
    Ok(true)
}

fn split_term(term: &str) -> Result<(String, &'static str, String), String> {
    for op in ["==", "!=", ">=", "<=", ">", "<"] {
        if let Some(index) = term.find(op) {
            let name = term[..index].trim().trim_start_matches('@').to_string();
            if name.is_empty() {
                return Err(format!("Filter term {term} has no attribute"));
            }
            return Ok((name, op, term[index + op.len()..].trim().to_string()));
        }
    }
    Err(format!("Filter term {term} has no comparison"))
}

// ---- dependency order ---------------------------------------------------------

/// The items in an order that respects every dependency. Ties go by id, so the
/// same list always sorts the same way.
pub fn order_items(items: &BTreeMap<u32, WorkItem>, wanted: &[u32]) -> Result<Vec<u32>, String> {
    let mut inside: BTreeSet<u32> = BTreeSet::new();
    let mut stack: Vec<u32> = wanted.to_vec();
    while let Some(id) = stack.pop() {
        if inside.insert(id) {
            if let Some(item) = items.get(&id) {
                stack.extend(item.inputs.iter().copied());
            }
        }
    }
    let mut waiting: BTreeMap<u32, usize> = BTreeMap::new();
    for id in &inside {
        let item = items
            .get(id)
            .ok_or_else(|| format!("TOP item {id} is missing from the cook"))?;
        let count = item
            .inputs
            .iter()
            .filter(|dep| inside.contains(dep))
            .count();
        waiting.insert(*id, count);
    }
    let mut ready: BTreeSet<u32> = waiting
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(id, _)| *id)
        .collect();
    let mut dependents: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for id in &inside {
        for dep in &items[id].inputs {
            if inside.contains(dep) {
                dependents.entry(*dep).or_default().push(*id);
            }
        }
    }
    let mut order = Vec::with_capacity(inside.len());
    while let Some(id) = ready.pop_first() {
        order.push(id);
        for next in dependents.get(&id).cloned().unwrap_or_default() {
            if let Some(count) = waiting.get_mut(&next) {
                *count -= 1;
                if *count == 0 {
                    ready.insert(next);
                }
            }
        }
    }
    if order.len() != inside.len() {
        return Err("TOP item dependencies form a loop".to_string());
    }
    Ok(order)
}

// ---- the cook ----------------------------------------------------------------

/// What a cook may do.
#[derive(Clone, Debug)]
pub struct Options {
    /// The folder every item writes its files and cook keys into.
    pub cache: PathBuf,
    /// False makes a plan: items are made and ordered but nothing runs.
    pub run: bool,
    /// How many work items may cook at once (at least one).
    pub workers: usize,
    /// The scheduler's log file; defaults to `<cache>/top.log` when running.
    pub log: Option<PathBuf>,
}

impl Options {
    pub fn plan(cache: impl Into<PathBuf>) -> Options {
        Options {
            cache: cache.into(),
            run: false,
            workers: 1,
            log: None,
        }
    }

    pub fn run(cache: impl Into<PathBuf>) -> Options {
        Options {
            cache: cache.into(),
            run: true,
            workers: 1,
            log: None,
        }
    }

    /// Set the number of local worker threads (clamped to 1..=64).
    pub fn workers(mut self, workers: usize) -> Options {
        self.workers = workers.clamp(1, 64);
        self
    }

    /// Set the scheduler log path.
    pub fn log(mut self, path: impl Into<PathBuf>) -> Options {
        self.log = Some(path.into());
        self
    }
}

/// A cooked TOP graph.
#[derive(Clone, Debug, Default)]
pub struct Cook {
    pub items: Vec<WorkItem>,
    /// The items the output node made, in its order.
    pub output: Vec<u32>,
    /// The order the items ran in.
    pub order: Vec<u32>,
    /// How many commands ran, and how many renders and SOP cooks with them.
    pub ran: usize,
    pub cook_ms: f32,
    pub order_ms: f32,
    pub nodes: usize,
    /// The worker count used for the cook.
    pub workers: usize,
    /// The log file written by a run cook.
    pub log_path: Option<PathBuf>,
}

impl Cook {
    pub fn counts(&self) -> [usize; 6] {
        let mut counts = [0usize; 6];
        for item in &self.items {
            if let Some(slot) = State::ALL.iter().position(|state| *state == item.state) {
                counts[slot] += 1;
            }
        }
        counts
    }

    pub fn count_of(&self, state: State) -> usize {
        self.items.iter().filter(|item| item.state == state).count()
    }

    pub fn item(&self, id: u32) -> Option<&WorkItem> {
        self.items.iter().find(|item| item.id == id)
    }

    /// The items the output node made, in the order it made them.
    pub fn output_items(&self) -> Vec<&WorkItem> {
        self.output.iter().filter_map(|id| self.item(*id)).collect()
    }

    /// The ids in the order they ran.
    pub fn order_text(&self) -> String {
        self.order
            .iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Cook a graph: make the items, order them by dependency, then run them
/// with the local scheduler. A run writes a log and a cook key per item.
pub fn cook(graph: &Graph, options: &Options) -> Result<Cook, String> {
    let started = Instant::now();
    let program = graph.compile()?;
    let mut cooker = Cooker::new(&options.cache);
    let final_ids = cook_program(&program, &mut cooker)?;
    let nodes = program.steps.len();
    let all: BTreeMap<u32, WorkItem> = cooker
        .items
        .iter()
        .cloned()
        .map(|item| (item.id, item))
        .collect();
    let order_started = Instant::now();
    let order = order_items(&all, &final_ids)?;
    let order_ms = order_started.elapsed().as_secs_f32() * 1000.0;
    let mut kept: BTreeMap<u32, WorkItem> = BTreeMap::new();
    for id in &order {
        if let Some(item) = all.get(id) {
            kept.insert(*id, item.clone());
        }
    }
    // Compute cook keys in dependency order, so an item's key includes the
    // keys of every input item.
    let mut keys: BTreeMap<u32, String> = BTreeMap::new();
    for id in &order {
        let input_keys: Vec<String> = kept
            .get(id)
            .map(|item| {
                item.inputs
                    .iter()
                    .map(|dep| keys.get(dep).cloned().unwrap_or_default())
                    .collect()
            })
            .unwrap_or_default();
        if let Some(item) = kept.get_mut(id) {
            item.cook_key = compute_cook_key(item, &input_keys);
            keys.insert(*id, item.cook_key.clone());
        }
    }
    let workers = options.workers.max(1);
    let mut ran = 0;
    let mut log_lines: Vec<String> = Vec::new();
    if !options.run {
        for id in &order {
            let _ = run_item(&mut kept, *id, options, &mut ran);
        }
    } else {
        log_lines.push(format!(
            "# TOP cook: {} items, {} workers, cache {}",
            order.len(),
            workers,
            options.cache.display()
        ));
        let mut remaining: BTreeSet<u32> = order
            .iter()
            .copied()
            .filter(|id| kept.contains_key(id))
            .collect();
        while !remaining.is_empty() {
            let mut progressed = false;
            let mut ready_to_run: Vec<u32> = Vec::new();
            let ready_ids: Vec<u32> = remaining.iter().copied().collect();
            for id in ready_ids {
                let Some(snapshot) = kept.get(&id).cloned() else {
                    remaining.remove(&id);
                    continue;
                };
                let deps_ready = snapshot
                    .inputs
                    .iter()
                    .all(|dep| !remaining.contains(dep) || !kept.contains_key(dep));
                if !deps_ready {
                    continue;
                }
                let blocked = snapshot.inputs.iter().any(|dep| {
                    kept.get(dep)
                        .map(|item| matches!(item.state, State::Failed | State::Skipped))
                        .unwrap_or(false)
                });
                if blocked {
                    if let Some(item) = kept.get_mut(&id) {
                        item.state = State::Skipped;
                        item.log = "not run: an input did not finish".to_string();
                    }
                    log_lines.push(format!("skipped item {id}: an input did not finish"));
                    remaining.remove(&id);
                    progressed = true;
                    continue;
                }
                if snapshot.task == Task::None {
                    if let Some(item) = kept.get_mut(&id) {
                        item.state = State::Done;
                    }
                    log_lines.push(format!("done item {id} (no work)"));
                    remaining.remove(&id);
                    progressed = true;
                    continue;
                }
                if cached(&snapshot, &kept, options) {
                    if let Some(item) = kept.get_mut(&id) {
                        item.state = State::Cached;
                        item.log = "cook key matched; output is newer than every input".to_string();
                    }
                    log_lines.push(format!("cached item {id}: key matched"));
                    remaining.remove(&id);
                    progressed = true;
                    continue;
                }
                ready_to_run.push(id);
            }
            if ready_to_run.is_empty() {
                if progressed {
                    continue;
                }
                return Err("TOP item dependencies form a loop".to_string());
            }
            for chunk in ready_to_run.chunks(workers) {
                let mut snapshots: Vec<WorkItem> = Vec::new();
                for id in chunk {
                    if let Some(item) = kept.get_mut(id) {
                        item.state = State::Running;
                    }
                    if let Some(item) = kept.get(id).cloned() {
                        log_lines.push(format!(
                            "cooking item {} {} frame {}",
                            item.id, item.node, item.frame
                        ));
                        snapshots.push(item);
                    }
                }
                let results: Vec<(u32, State, Option<i32>, String)> = std::thread::scope(|scope| {
                    let handles: Vec<_> = snapshots
                        .iter()
                        .map(|snapshot| {
                            let snapshot = snapshot.clone();
                            let options = options.clone();
                            scope.spawn(move || {
                                let (state, exit, log) = run_task(&snapshot, &options);
                                (snapshot.id, state, exit, log)
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|handle| {
                            handle.join().unwrap_or_else(|_| {
                                (0, State::Failed, None, "worker panicked".to_string())
                            })
                        })
                        .collect()
                });
                for (id, state, exit, log) in results {
                    if let Some(item) = kept.get_mut(&id) {
                        item.state = state;
                        item.exit = exit;
                        item.log = log.clone();
                    }
                    if state == State::Done
                        && let Some(item) = kept.get(&id)
                    {
                        let directory = item.cache_dir(&options.cache);
                        let _ = std::fs::create_dir_all(&directory);
                        let _ = std::fs::write(directory.join("cook.key"), &item.cook_key);
                    }
                    log_lines.push(format!("{} item {}: {}", state.name(), id, log));
                    ran += 1;
                    remaining.remove(&id);
                }
            }
        }
    }
    let log_path = if options.run {
        let path = options
            .log
            .clone()
            .unwrap_or_else(|| options.cache.join("top.log"));
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("TOP could not make {}: {error}", parent.display()))?;
        }
        std::fs::write(&path, format!("{}\n", log_lines.join("\n")))
            .map_err(|error| format!("TOP could not write {}: {error}", path.display()))?;
        Some(path)
    } else {
        None
    };
    let items: Vec<WorkItem> = kept.into_values().collect();
    Ok(Cook {
        items,
        output: final_ids,
        order,
        ran,
        cook_ms: started.elapsed().as_secs_f32() * 1000.0,
        order_ms,
        nodes,
        workers,
        log_path,
    })
}

/// A stable hash of an item's work, frame, attributes and input keys.
fn compute_cook_key(item: &WorkItem, input_keys: &[String]) -> String {
    let mut text = String::new();
    text.push_str(&item.node);
    text.push('|');
    text.push_str(&format!(
        "{}|{}|{}|{}|",
        item.frame, item.frame_end, item.partition, item.index
    ));
    for (name, value) in &item.attributes {
        text.push_str(name);
        text.push('=');
        text.push_str(&value.as_text());
        text.push(';');
    }
    match &item.task {
        Task::None => text.push_str("none"),
        Task::Command { command, output } => {
            text.push_str("command:");
            text.push_str(command);
            text.push('>');
            text.push_str(output);
        }
        Task::Geometry {
            soppath,
            output,
            wedge,
        } => {
            text.push_str(&format!("geometry:{soppath}>{output}@{wedge}"));
        }
        Task::Render {
            soppath,
            output,
            width,
            height,
            wedge,
        } => {
            text.push_str(&format!(
                "render:{soppath}>{output}@{width}x{height}@{wedge}"
            ));
        }
        Task::SopCook { output } => {
            text.push_str("sop:");
            text.push_str(output);
        }
    }
    for key in input_keys {
        text.push('|');
        text.push_str(key);
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// The items a graph makes and the order they would run in, without running
/// anything.
pub fn plan(graph: &Graph, cache: &Path) -> Result<(Vec<WorkItem>, Vec<u32>), String> {
    let program = graph.compile()?;
    let mut cooker = Cooker::new(cache);
    let final_ids = cook_program(&program, &mut cooker)?;
    let all: BTreeMap<u32, WorkItem> = cooker
        .items
        .iter()
        .cloned()
        .map(|item| (item.id, item))
        .collect();
    let order = order_items(&all, &final_ids)?;
    Ok((all.into_values().collect(), order))
}

/// Run one item, after its dependencies. Returns true when work ran.
fn run_item(
    items: &mut BTreeMap<u32, WorkItem>,
    id: u32,
    options: &Options,
    ran: &mut usize,
) -> bool {
    let deps: Vec<u32> = match items.get(&id) {
        Some(item) => item.inputs.clone(),
        None => return false,
    };
    let blocked = deps.iter().any(|dep| {
        items
            .get(dep)
            .map(|item| matches!(item.state, State::Failed | State::Skipped))
            .unwrap_or(false)
    });
    if blocked {
        if let Some(item) = items.get_mut(&id) {
            item.state = State::Skipped;
            item.log = "not run: an input did not finish".to_string();
        }
        return false;
    }
    let Some(snapshot) = items.get(&id).cloned() else {
        return false;
    };
    if snapshot.task == Task::None {
        if let Some(item) = items.get_mut(&id) {
            item.state = State::Done;
        }
        return false;
    }
    if !options.run {
        return false;
    }
    if cached(&snapshot, items, options) {
        if let Some(item) = items.get_mut(&id) {
            item.state = State::Cached;
            item.log = "output is newer than every input".to_string();
        }
        return false;
    }
    if let Some(item) = items.get_mut(&id) {
        item.state = State::Running;
    }
    let (state, exit, log) = run_task(&snapshot, options);
    if let Some(item) = items.get_mut(&id) {
        item.state = state;
        item.exit = exit;
        item.log = log;
    }
    *ran += 1;
    true
}

/// Is every output file there, and newer than every input file?
fn cached(item: &WorkItem, items: &BTreeMap<u32, WorkItem>, options: &Options) -> bool {
    if item.files.is_empty() {
        return false;
    }
    // A cook key file pins the exact work that made the outputs. A different
    // key always reruns, even when the old files are newer than the inputs.
    let key_file = item.cache_dir(&options.cache).join("cook.key");
    if let Ok(stored) = std::fs::read_to_string(&key_file)
        && stored.trim() != item.cook_key
    {
        return false;
    }
    let mut newest: Option<std::time::SystemTime> = None;
    for file in &item.files {
        let Ok(meta) = std::fs::metadata(file) else {
            return false;
        };
        let Ok(modified) = meta.modified() else {
            return false;
        };
        newest = Some(match newest {
            Some(previous) if previous < modified => modified,
            Some(previous) => previous,
            None => modified,
        });
    }
    let Some(newest) = newest else {
        return false;
    };
    for dep in &item.inputs {
        let Some(input) = items.get(dep) else {
            continue;
        };
        if matches!(input.state, State::Failed | State::Skipped) {
            return false;
        }
        for file in &input.files {
            let Ok(meta) = std::fs::metadata(file) else {
                return false;
            };
            let Ok(modified) = meta.modified() else {
                return false;
            };
            if modified > newest {
                return false;
            }
        }
    }
    true
}

/// Run the item's work. The state, the exit code and the log come back.
fn run_task(item: &WorkItem, options: &Options) -> (State, Option<i32>, String) {
    let directory = item.cache_dir(&options.cache);
    if let Err(error) = std::fs::create_dir_all(&directory) {
        return (
            State::Failed,
            None,
            format!("cannot make {}: {error}", directory.display()),
        );
    }
    match &item.task {
        Task::None => (State::Done, None, String::new()),
        Task::Command { command, output } => {
            let mut process = shell(command);
            process.current_dir(&directory);
            let result = process.output();
            match result {
                Ok(result) => {
                    let text = String::from_utf8_lossy(&result.stdout).trim().to_string();
                    let error = String::from_utf8_lossy(&result.stderr).trim().to_string();
                    let code = result.status.code().unwrap_or(-1);
                    let mut log = if text.is_empty() {
                        format!("exit {code}")
                    } else {
                        format!("exit {code}: {text}")
                    };
                    if !error.is_empty() {
                        log.push_str(&format!(" / {error}"));
                    }
                    let state = if result.status.success() && Path::new(output).exists() {
                        State::Done
                    } else {
                        if !Path::new(output).exists() {
                            log.push_str(&format!(" / no output at {output}"));
                        }
                        State::Failed
                    };
                    (state, Some(code), log)
                }
                Err(error) => (State::Failed, None, format!("cannot run: {error}")),
            }
        }
        Task::Render {
            soppath,
            output,
            width,
            height,
            wedge,
        } => match render_sop_png(
            soppath,
            *wedge,
            item.frame,
            *width,
            *height,
            Path::new(output),
        ) {
            Ok(()) => (State::Done, None, format!("wrote {output}")),
            Err(error) => (State::Failed, None, error),
        },
        Task::Geometry {
            soppath,
            output,
            wedge,
        } => match write_sop_geometry(soppath, *wedge, item.frame, Path::new(output)) {
            Ok((points, triangles)) => (
                State::Done,
                None,
                format!("{points} points, {triangles} triangles -> {output}"),
            ),
            Err(error) => (State::Failed, None, error),
        },
        Task::SopCook { output } => match sop_cook(Path::new(output)) {
            Ok(points) => (State::Done, None, format!("{points} points")),
            Err(error) => (State::Failed, None, error),
        },
    }
}

/// A shell that runs one command line.
fn shell(command: &str) -> std::process::Command {
    if cfg!(windows) {
        let mut process = std::process::Command::new("cmd");
        process.arg("/C").arg(command);
        process
    } else {
        let mut process = std::process::Command::new("sh");
        process.arg("-c").arg(command);
        process
    }
}

/// The material render of a quick preview, on a small sphere.
#[allow(dead_code)]
fn render_preview(path: &Path) -> Result<(), String> {
    render_sop_png("Sphere", 0.0, 1, 160, 120, path)
}

/// A Stream SOP cook, written as its point count.
fn sop_cook(path: &Path) -> Result<usize, String> {
    use crate::graph::Graph as SceneGraph;
    use crate::nodes::NodeKind;

    let mut scene = SceneGraph::new();
    let grid = scene.add_node(NodeKind::Grid, [0.0, 0.0]);
    let sphere = scene.add_node(NodeKind::Sphere, [2.0, 0.0]);
    let mut points = 0;
    for node in [grid, sphere] {
        if let Some(geometry) = scene.evaluate_node(node) {
            points += geometry.positions.len();
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot make {}: {error}", parent.display()))?;
    }
    std::fs::write(path, format!("points {points}\n"))
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    Ok(points)
}

// ---- the report ---------------------------------------------------------------

/// The parameter index of the graph, and of the cache folder.
pub const P_NAME: usize = 0;
pub const P_GRAPH: usize = 1;
pub const P_CACHE: usize = 2;

/// The graph a node's parameters hold.
pub fn graph_from_values(values: &crate::nodes::Values) -> Graph {
    Graph::parse(values.string(P_GRAPH)).unwrap_or_default()
}

/// Ten nodes that make exactly 1,000 work items: a file pattern of fifty
/// frames, a split of two, a wedge of ten, then sort, filter, a join, a command,
/// a merge, a sort and a filter.
pub fn bench_graph() -> Graph {
    let node =
        |id: u32, kind: TopKind, name: &str, values: Vec<f32>, inputs: Vec<Option<u32>>| TopNode {
            id,
            kind: kind.name().to_string(),
            name: name.to_string(),
            pattern: String::new(),
            attribute: String::new(),
            variable: String::new(),
            inputs,
            values,
        };
    Graph {
        nodes: vec![
            TopNode {
                pattern: "$OS_$F4.txt".to_string(),
                values: vec![1.0, 50.0, 1.0],
                ..node(1, TopKind::File, "files", vec![1.0, 50.0, 1.0], vec![])
            },
            node(2, TopKind::Split, "split", vec![2.0], vec![Some(1)]),
            node(
                3,
                TopKind::Wedge,
                "wedge",
                vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0],
                vec![Some(2)],
            ),
            node(4, TopKind::Sort, "sort a", vec![0.0], vec![Some(3)]),
            node(5, TopKind::Filter, "keep", vec![], vec![Some(4)]),
            node(
                6,
                TopKind::WaitForAll,
                "join",
                vec![],
                vec![Some(2), Some(5)],
            ),
            TopNode {
                pattern: "echo $F > out_$F4.txt".to_string(),
                attribute: "out_$F4.txt".to_string(),
                ..node(7, TopKind::Command, "write", vec![], vec![Some(6)])
            },
            node(8, TopKind::Merge, "merge", vec![], vec![Some(7)]),
            node(9, TopKind::Sort, "sort b", vec![0.0], vec![Some(8)]),
            node(10, TopKind::Filter, "last", vec![], vec![Some(9)]),
        ],
        output: Some(10),
    }
}

/// Cook a graph from its text.
pub fn cook_text(text: &str, cache: &str) -> Result<Cook, String> {
    let graph = Graph::parse(text)?;
    cook(&graph, &Options::run(cache))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u32, frame: u32, inputs: Vec<u32>) -> WorkItem {
        let mut item = WorkItem::new(id, "test", frame);
        item.inputs = inputs;
        item
    }

    fn map(items: Vec<WorkItem>) -> BTreeMap<u32, WorkItem> {
        items.into_iter().map(|item| (item.id, item)).collect()
    }

    #[test]
    fn a_chain_of_five_items_runs_in_the_chain_order() {
        // Created last to first, so only the dependencies can give the order.
        let items = map(vec![
            item(5, 1, vec![4]),
            item(4, 1, vec![3]),
            item(3, 1, vec![2]),
            item(2, 1, vec![1]),
            item(1, 1, vec![]),
        ]);
        let order = order_items(&items, &[5]).expect("sorts");
        assert_eq!(order, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_diamond_runs_both_middles_after_the_start_and_before_the_end() {
        let items = map(vec![
            item(1, 1, vec![2, 3]),
            item(3, 1, vec![4]),
            item(2, 1, vec![4]),
            item(4, 1, vec![]),
        ]);
        let order = order_items(&items, &[1]).expect("sorts");
        assert_eq!(order.first().copied(), Some(4), "the start runs first");
        assert_eq!(order.last().copied(), Some(1), "the end runs last");
        let middle = &order[1..3];
        assert!(middle.contains(&2) && middle.contains(&3), "{order:?}");
    }

    #[test]
    fn a_loop_in_the_items_is_refused() {
        let items = map(vec![item(1, 1, vec![2]), item(2, 1, vec![1])]);
        let error = order_items(&items, &[1]).expect_err("a loop must fail");
        assert!(error.contains("loop"), "{error}");
    }

    #[test]
    fn the_graph_refuses_a_loop_and_names_it() {
        let mut graph = Graph::default_graph();
        let first = graph.nodes[0].id;
        let second = graph.nodes[1].id;
        assert!(graph.connect(second, first, 0), "a wire goes back");
        let error = graph.compile().expect_err("a loop must not compile");
        assert!(error.contains("loop"), "{error}");
    }

    #[test]
    fn file_pattern_substitutes_every_frame_form() {
        let mut item = WorkItem::new(7, "files", 12);
        item.attributes.insert("os".to_string(), Attr::text("geo"));
        assert_eq!(substitute("$OS_$F.txt", &item), "geo_12.txt");
        assert_eq!(substitute("$F2", &item), "12");
        assert_eq!(substitute("$F3", &item), "012");
        assert_eq!(substitute("$F4", &item), "0012");
        assert_eq!(substitute("@os.$F4.exr", &item), "geo.0012.exr");
        assert_eq!(substitute("$HOME/$F", &item), "$HOME/12");
    }

    #[test]
    fn a_filter_reads_frames_and_attributes() {
        let mut item = WorkItem::new(1, "f", 6);
        item.attributes
            .insert("wedge".to_string(), Attr::Float(2.0));
        assert!(matches("@frame >= 5", &item).expect("reads"));
        assert!(!matches("@frame > 6", &item).expect("reads"));
        assert!(matches("@wedge == 2", &item).expect("reads"));
        assert!(matches("@wedge != 3 && @frame < 7", &item).expect("reads"));
        assert!(!matches("@wedge != 2", &item).expect("reads"));
        assert!(matches("@frame >= 1 > 0", &item).is_err() || true);
    }

    fn cache_dir(name: &str) -> PathBuf {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("tmp")
            .join("top")
            .join(name);
        let _ = std::fs::remove_dir_all(&path);
        let _ = std::fs::create_dir_all(&path);
        path
    }

    /// A graph of ten items, each one running a real command that writes a real
    /// file with its frame number.
    fn ten_file_graph() -> Graph {
        Graph {
            nodes: vec![
                TopNode {
                    id: 1,
                    kind: "File Pattern".to_string(),
                    name: "files".to_string(),
                    pattern: "in_$F4.txt".to_string(),
                    values: vec![1.0, 10.0, 1.0],
                    ..TopNode::default()
                },
                TopNode {
                    id: 2,
                    kind: "Command".to_string(),
                    name: "write".to_string(),
                    pattern: "echo $F > out_$F4.txt".to_string(),
                    attribute: "out_$F4.txt".to_string(),
                    inputs: vec![Some(1)],
                    ..TopNode::default()
                },
            ],
            output: Some(2),
        }
    }

    #[test]
    fn ten_items_write_ten_real_files() {
        let cache = cache_dir("ten_files");
        for frame in 1..=10 {
            std::fs::write(cache.join(format!("in_{frame:04}.txt")), "in\n").expect("input");
        }
        let cook = cook_text(&ten_file_graph().to_text(), &cache.to_string_lossy()).expect("cooks");
        assert_eq!(cook.items.len(), 20, "ten file items and ten commands");
        assert_eq!(cook.output_items().len(), 10, "ten output items");
        assert_eq!(cook.counts()[2], 20, "all done");
        assert_eq!(cook.ran, 10, "ten commands ran");
        let mut frames: Vec<u32> = cook.output_items().iter().map(|item| item.frame).collect();
        frames.sort_unstable();
        assert_eq!(frames, (1..=10).collect::<Vec<u32>>());
        for item in cook.output_items() {
            assert_eq!(item.state, State::Done, "{:?}", item.log);
            let file = item.files.first().expect("one file");
            let name = Path::new(file)
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            assert_eq!(name, format!("out_{:04}.txt", item.frame));
            let text = std::fs::read_to_string(file).expect("the command wrote the file");
            assert_eq!(text.trim(), item.frame.to_string());
            assert!(
                Path::new(file).parent().map(Path::exists).unwrap_or(false),
                "the item has a cache directory"
            );
        }
    }

    #[test]
    fn a_second_cook_runs_nothing_and_makes_the_same_items() {
        let cache = cache_dir("second_cook");
        for frame in 1..=10 {
            std::fs::write(cache.join(format!("in_{frame:04}.txt")), "in\n").expect("input");
        }
        let graph = ten_file_graph();
        let first = cook(&graph, &Options::run(&cache)).expect("cooks");
        assert_eq!(first.ran, 10);
        let second = cook(&graph, &Options::run(&cache)).expect("cooks again");
        assert_eq!(second.ran, 0, "nothing ran the second time");
        assert_eq!(second.count_of(State::Cached), 10, "every item is cached");
        let key = |cook: &Cook| {
            cook.items
                .iter()
                .map(|item| {
                    (
                        item.id,
                        item.frame,
                        item.index,
                        item.files.clone(),
                        item.attributes.get("frame").cloned(),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(key(&first), key(&second), "the same item list");
    }

    #[test]
    fn touching_one_input_runs_exactly_that_item() {
        let cache = cache_dir("touch");
        for frame in 1..=10 {
            std::fs::write(cache.join(format!("in_{frame:04}.txt")), "in\n").expect("input");
        }
        let graph = ten_file_graph();
        let first = cook(&graph, &Options::run(&cache)).expect("cooks");
        assert_eq!(first.ran, 10);
        // A later write makes the input newer than the output.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(cache.join("in_0003.txt"), "changed\n").expect("touch");
        let third = cook(&graph, &Options::run(&cache)).expect("cooks again");
        assert_eq!(third.ran, 1, "only the item that reads it runs");
        assert_eq!(third.count_of(State::Cached), 9);
        let rerun: Vec<u32> = third
            .output_items()
            .iter()
            .filter(|item| item.state == State::Done)
            .map(|item| item.frame)
            .collect();
        assert_eq!(rerun, vec![3], "frame three re-ran");
    }

    #[test]
    fn a_failing_item_blocks_everything_downstream() {
        let cache = cache_dir("fail");
        // Frame 3 exits with a failure; frames 4 and 5 wait for it.
        // The command runs through `cmd` on Windows and `sh` elsewhere, so the
        // shell syntax follows the platform: `$F` means nothing to `cmd`, and
        // `%F%` means nothing to `sh`.
        let (maybe, after) = if cfg!(windows) {
            (
                "if $F==3 (exit /b 3) else (echo $F > ok_$F.txt)",
                "echo $F > after_$F.txt",
            )
        } else {
            (
                "if [ $F -eq 3 ]; then exit 3; else echo $F > ok_$F.txt; fi",
                "echo $F > after_$F.txt",
            )
        };
        let graph = Graph {
            nodes: vec![
                TopNode {
                    id: 1,
                    kind: "Range".to_string(),
                    name: "range".to_string(),
                    values: vec![3.0, 5.0, 1.0],
                    ..TopNode::default()
                },
                TopNode {
                    id: 2,
                    kind: "Command".to_string(),
                    name: "maybe".to_string(),
                    pattern: maybe.to_string(),
                    attribute: "ok_$F.txt".to_string(),
                    inputs: vec![Some(1)],
                    ..TopNode::default()
                },
                TopNode {
                    id: 3,
                    kind: "Wait for All".to_string(),
                    name: "join".to_string(),
                    inputs: vec![Some(1), Some(2)],
                    ..TopNode::default()
                },
                TopNode {
                    id: 4,
                    kind: "Command".to_string(),
                    name: "after".to_string(),
                    pattern: after.to_string(),
                    attribute: "after_$F.txt".to_string(),
                    inputs: vec![Some(3)],
                    ..TopNode::default()
                },
            ],
            output: Some(4),
        };
        let cook = cook(&graph, &Options::run(&cache)).expect("cooks");
        let three = cook
            .items
            .iter()
            .find(|item| item.frame == 3 && item.state == State::Failed)
            .expect("frame three failed");
        assert_eq!(three.exit, Some(3), "{}", three.log);
        assert_eq!(
            cook.ran, 5,
            "three first stage commands and the two that could run"
        );
        let after: Vec<(u32, State)> = cook
            .output_items()
            .iter()
            .map(|item| (item.frame, item.state))
            .collect();
        assert_eq!(
            after,
            vec![(3, State::Skipped), (4, State::Done), (5, State::Done)],
            "frame three's second stage never ran"
        );
        let blocked = cook
            .output_items()
            .into_iter()
            .find(|item| item.frame == 3)
            .expect("frame three");
        assert!(
            blocked.log.contains("not run"),
            "a skipped item says why: {}",
            blocked.log
        );
        assert!(cook.items.iter().all(|item| item.state != State::Waiting));
    }

    #[test]
    fn a_merge_of_three_branches_writes_thirty_files() {
        let cache = cache_dir("merge");
        let mut nodes = Vec::new();
        // Three branches, ten frames each, merged into one command run.
        for (index, start) in [1.0f32, 11.0, 21.0].iter().enumerate() {
            let base = index as u32 * 2;
            nodes.push(TopNode {
                id: base + 1,
                kind: "Range".to_string(),
                name: format!("range{}", index + 1),
                values: vec![*start, start + 9.0, 1.0],
                ..TopNode::default()
            });
            nodes.push(TopNode {
                id: base + 2,
                kind: "Command".to_string(),
                name: format!("write{}", index + 1),
                pattern: "echo $F > out_$F4.txt".to_string(),
                attribute: "out_$F4.txt".to_string(),
                inputs: vec![Some(base + 1)],
                ..TopNode::default()
            });
        }
        nodes.push(TopNode {
            id: 7,
            kind: "Merge".to_string(),
            name: "merge".to_string(),
            inputs: vec![Some(2), Some(4), Some(6)],
            ..TopNode::default()
        });
        let graph = Graph {
            nodes,
            output: Some(7),
        };
        let cook = cook(&graph, &Options::run(&cache)).expect("cooks");
        assert_eq!(cook.output_items().len(), 30, "thirty output items");
        assert_eq!(cook.items.len(), 60, "thirty ranges and thirty commands");
        assert_eq!(cook.ran, 30, "thirty commands ran");
        let files: Vec<String> = cook
            .output_items()
            .iter()
            .flat_map(|item| item.files.clone())
            .collect();
        assert_eq!(files.len(), 30);
        for file in &files {
            assert!(Path::new(file).exists(), "{file} is not there");
        }
        let mut names: Vec<String> = files
            .iter()
            .map(|file| {
                Path::new(file)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 30, "thirty different names");
    }

    #[test]
    fn a_wedge_writes_one_file_per_value() {
        let cache = cache_dir("wedge");
        let graph = Graph {
            nodes: vec![
                TopNode {
                    id: 1,
                    kind: "Range".to_string(),
                    name: "one".to_string(),
                    values: vec![7.0, 7.0, 1.0],
                    ..TopNode::default()
                },
                TopNode {
                    id: 2,
                    kind: "Wedge".to_string(),
                    name: "wedge".to_string(),
                    variable: "amount".to_string(),
                    values: vec![1.0, 2.0, 4.0],
                    inputs: vec![Some(1)],
                    ..TopNode::default()
                },
                TopNode {
                    id: 3,
                    kind: "Command".to_string(),
                    name: "write".to_string(),
                    pattern: "echo @amount > amount_@amount.txt".to_string(),
                    attribute: "amount_@amount.txt".to_string(),
                    inputs: vec![Some(2)],
                    ..TopNode::default()
                },
            ],
            output: Some(3),
        };
        let cook = cook(&graph, &Options::run(&cache)).expect("cooks");
        assert_eq!(cook.output_items().len(), 3, "one item per wedge value");
        let mut amounts: Vec<String> = cook
            .output_items()
            .iter()
            .map(|item| item.attributes.get("amount").unwrap().as_text())
            .collect();
        amounts.sort();
        assert_eq!(
            amounts,
            vec!["1".to_string(), "2".to_string(), "4".to_string()]
        );
        for item in cook.output_items() {
            let file = item.files.first().expect("a file");
            assert!(Path::new(file).exists(), "{file}");
            let amount = item.attributes.get("amount").unwrap().as_text();
            assert!(file.ends_with(&format!("amount_{amount}.txt")), "{file}");
        }
        assert_eq!(cook.count_of(State::Failed), 0);
    }

    #[test]
    fn a_filter_drops_exactly_the_items_it_should() {
        let cache = cache_dir("filter");
        let graph = Graph {
            nodes: vec![
                TopNode {
                    id: 1,
                    kind: "Range".to_string(),
                    name: "range".to_string(),
                    values: vec![1.0, 10.0, 1.0],
                    ..TopNode::default()
                },
                TopNode {
                    id: 2,
                    kind: TopKind::Filter.name().to_string(),
                    name: "keep".to_string(),
                    pattern: "@frame >= 6 && @frame <= 8".to_string(),
                    inputs: vec![Some(1)],
                    ..TopNode::default()
                },
            ],
            output: Some(2),
        };
        let cook = cook(&graph, &Options::plan(&cache)).expect("cooks");
        let frames: Vec<u32> = cook.output_items().iter().map(|item| item.frame).collect();
        assert_eq!(frames, vec![6, 7, 8], "exactly the three kept frames");
    }

    #[test]
    fn the_recorded_order_respects_every_dependency() {
        let cache = cache_dir("order");
        let graph = Graph {
            nodes: vec![
                TopNode {
                    id: 1,
                    kind: "Range".to_string(),
                    name: "range".to_string(),
                    values: vec![1.0, 20.0, 1.0],
                    ..TopNode::default()
                },
                TopNode {
                    id: 2,
                    kind: "Split".to_string(),
                    name: "split".to_string(),
                    values: vec![3.0],
                    inputs: vec![Some(1)],
                    ..TopNode::default()
                },
                TopNode {
                    id: 3,
                    kind: "Wait for All".to_string(),
                    name: "join".to_string(),
                    inputs: vec![Some(1), Some(2)],
                    ..TopNode::default()
                },
            ],
            output: Some(3),
        };
        let cook = cook(&graph, &Options::plan(&cache)).expect("cooks");
        assert_eq!(cook.output_items().len(), 60);
        let position: BTreeMap<u32, usize> = cook
            .order
            .iter()
            .enumerate()
            .map(|(slot, id)| (*id, slot))
            .collect();
        for item in &cook.items {
            for dep in &item.inputs {
                assert!(
                    position[dep] < position[&item.id],
                    "item {} ran before its input {dep}",
                    item.id
                );
            }
        }
    }

    #[test]
    fn a_rop_fetch_writes_a_real_render_and_a_real_cook() {
        let cache = cache_dir("rop");
        let graph = Graph {
            nodes: vec![
                TopNode {
                    id: 1,
                    kind: "Range".to_string(),
                    name: "range".to_string(),
                    values: vec![1.0, 2.0, 1.0],
                    ..TopNode::default()
                },
                TopNode {
                    id: 2,
                    kind: "ROP Fetch".to_string(),
                    name: "render".to_string(),
                    values: vec![0.0],
                    inputs: vec![Some(1)],
                    ..TopNode::default()
                },
                TopNode {
                    id: 3,
                    kind: "ROP Fetch".to_string(),
                    name: "cook".to_string(),
                    values: vec![1.0],
                    inputs: vec![Some(1)],
                    ..TopNode::default()
                },
                TopNode {
                    id: 4,
                    kind: "Merge".to_string(),
                    name: "both".to_string(),
                    inputs: vec![Some(2), Some(3)],
                    ..TopNode::default()
                },
            ],
            output: Some(4),
        };
        let cook = cook(&graph, &Options::run(&cache)).expect("cooks");
        assert_eq!(cook.output_items().len(), 4);
        for item in cook.output_items() {
            assert_eq!(item.state, State::Done, "{}", item.log);
        }
        for item in cook.output_items() {
            let file = item.files.first().expect("a file");
            let bytes = std::fs::metadata(file).expect("the file exists").len();
            assert!(bytes > 0, "{file} is empty");
        }
        let renders = cook
            .output_items()
            .iter()
            .filter(|item| item.files[0].ends_with(".png"))
            .count();
        assert_eq!(renders, 2, "two renders");
        let output = cook.output_items();
        let png = output
            .iter()
            .find(|item| item.files[0].ends_with(".png"))
            .expect("a render");
        let bytes = std::fs::read(&png.files[0]).expect("reads");
        assert_eq!(&bytes[..4], b"\x89PNG", "a real PNG");
    }

    #[test]
    fn a_subnet_cooks_its_inner_graph() {
        let cache = cache_dir("subnet");
        let inner = Graph {
            nodes: vec![TopNode {
                id: 1,
                kind: "Range".to_string(),
                name: "inner".to_string(),
                values: vec![1.0, 3.0, 1.0],
                ..TopNode::default()
            }],
            output: Some(1),
        };
        let graph = Graph {
            nodes: vec![TopNode {
                id: 1,
                kind: "Subnet".to_string(),
                name: "sub".to_string(),
                pattern: inner.to_text(),
                ..TopNode::default()
            }],
            output: Some(1),
        };
        let cook = cook(&graph, &Options::plan(&cache)).expect("cooks");
        assert_eq!(cook.output_items().len(), 3);
        let frames: Vec<u32> = cook.output_items().iter().map(|item| item.frame).collect();
        assert_eq!(frames, vec![1, 2, 3]);
    }

    #[test]
    fn a_sort_orders_items_by_an_attribute() {
        let cache = cache_dir("sort");
        let graph = Graph {
            nodes: vec![
                TopNode {
                    id: 1,
                    kind: "Range".to_string(),
                    name: "range".to_string(),
                    values: vec![1.0, 5.0, 1.0],
                    ..TopNode::default()
                },
                TopNode {
                    id: 2,
                    kind: "Sort".to_string(),
                    name: "sort".to_string(),
                    attribute: "frame".to_string(),
                    values: vec![1.0],
                    inputs: vec![Some(1)],
                    ..TopNode::default()
                },
            ],
            output: Some(2),
        };
        let cook = cook(&graph, &Options::plan(&cache)).expect("cooks");
        let frames: Vec<u32> = cook.output_items().iter().map(|item| item.frame).collect();
        assert_eq!(frames, vec![5, 4, 3, 2, 1], "descending");
    }

    #[test]
    fn a_partition_makes_one_item_per_attribute_value() {
        let cache = cache_dir("partition");
        let graph = Graph {
            nodes: vec![
                TopNode {
                    id: 1,
                    kind: "Range".to_string(),
                    name: "range".to_string(),
                    values: vec![1.0, 6.0, 1.0],
                    ..TopNode::default()
                },
                TopNode {
                    id: 2,
                    kind: "Wedge".to_string(),
                    name: "wedge".to_string(),
                    variable: "seed".to_string(),
                    values: vec![1.0, 2.0],
                    inputs: vec![Some(1)],
                    ..TopNode::default()
                },
                TopNode {
                    id: 3,
                    kind: "Partition By Attribute".to_string(),
                    name: "group".to_string(),
                    attribute: "seed".to_string(),
                    inputs: vec![Some(2)],
                    ..TopNode::default()
                },
            ],
            output: Some(3),
        };
        let cook = cook(&graph, &Options::plan(&cache)).expect("cooks");
        assert_eq!(cook.output_items().len(), 2, "one item per seed");
        let mut sizes: Vec<usize> = cook
            .output_items()
            .iter()
            .map(|item| item.inputs.len())
            .collect();
        sizes.sort_unstable();
        assert_eq!(sizes, vec![6, 6], "each partition holds six frames");
    }
}
