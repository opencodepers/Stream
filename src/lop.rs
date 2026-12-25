//! A LOP network: an ordered graph of scene description operators.
//!
//! The node holds a graph in one text parameter. The graph is compiled into a
//! topological order and cooked into a stage. A stage is a list of layers,
//! strongest first: a layer holds prims keyed by path, and a prim has a type,
//! attributes and a transform.
//!
//! Composition follows a written rule:
//!
//! - A layer list runs strongest to weakest. The root layer wins over its
//!   sublayers, the first sublayer wins over the second, and a sublayer's own
//!   sublayers come directly after it. A reference is weaker than every layer
//!   beside it, so a local opinion always wins over a referenced one.
//! - A prim exists in the stage when any layer has a spec for its path. The
//!   strongest layer that has a spec sets its type.
//! - An attribute takes the opinion of the strongest layer that carries it.
//   Attributes do not add up: the strongest opinion replaces the weaker one.
//! - A reference maps the referenced stage's default prim onto the target prim,
//!   so `/root/geo/box` in a referenced stage lands at `target/geo/box`.
//!
//! Flattening composes the stage into one layer, and `.usda` is written from
//! that layer. The reader below reads the same subset the writer writes.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Instant;

use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

use crate::nodes::{Value, Values};

thread_local! {
    static LAST_REPORT: RefCell<Option<Report>> = const { RefCell::new(None) };
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn last_report() -> Option<Report> {
    LAST_REPORT.with(|report| report.borrow().clone())
}

pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

fn record_error(message: &str) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
}

fn clear_error() {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = None);
}

// ---- attributes ---------------------------------------------------------------

/// One attribute value. This is the subset of USD types Stream understands.
#[derive(Clone, Debug, PartialEq)]
pub enum AttrValue {
    Float(f32),
    Double(f64),
    Int(i64),
    Bool(bool),
    Token(String),
    Text(String),
    Float3(f32, f32, f32),
    Color3f(f32, f32, f32),
    Matrix4(Mat4),
    /// A relationship: one target path, or a list for a collection.
    Rel(Vec<String>),
}

impl AttrValue {
    pub fn type_name(&self) -> &'static str {
        match self {
            AttrValue::Float(_) => "float",
            AttrValue::Double(_) => "double",
            AttrValue::Int(_) => "int",
            AttrValue::Bool(_) => "bool",
            AttrValue::Token(_) => "token",
            AttrValue::Text(_) => "string",
            AttrValue::Float3(..) => "float3",
            AttrValue::Color3f(..) => "color3f",
            AttrValue::Matrix4(_) => "matrix4d",
            AttrValue::Rel(_) => "rel",
        }
    }

    /// The value the way `.usda` writes it, without the type or the name.
    pub fn usda(&self) -> String {
        match self {
            AttrValue::Float(value) => format!("{value:.6}"),
            AttrValue::Double(value) => format!("{value:.6}"),
            AttrValue::Int(value) => format!("{value}"),
            AttrValue::Bool(value) => {
                if *value {
                    "1".to_string()
                } else {
                    "0".to_string()
                }
            }
            AttrValue::Token(value) | AttrValue::Text(value) => format!("\"{}\"", escape(value)),
            AttrValue::Float3(x, y, z) | AttrValue::Color3f(x, y, z) => {
                format!("({x:.6}, {y:.6}, {z:.6})")
            }
            AttrValue::Matrix4(matrix) => {
                // USD writes a matrix row major with row vectors, so the flat
                // column major array is already the row major order of the
                // transposed matrix. The translation lands in the last row.
                let values = matrix.to_cols_array();
                let mut out = String::from("(");
                for row in 0..4 {
                    out.push('(');
                    for column in 0..4 {
                        if column > 0 {
                            out.push_str(", ");
                        }
                        out.push_str(&format!("{:.6}", values[row * 4 + column]));
                    }
                    out.push(')');
                    if row < 3 {
                        out.push_str(", ");
                    }
                }
                out.push(')');
                out
            }
            AttrValue::Rel(targets) => {
                if targets.len() == 1 {
                    format!("<{}>", targets[0])
                } else {
                    let list: Vec<String> =
                        targets.iter().map(|path| format!("<{path}>")).collect();
                    format!("[{}]", list.join(", "))
                }
            }
        }
    }

    /// A short reading for the pane.
    pub fn short(&self) -> String {
        match self {
            AttrValue::Matrix4(_) => "matrix".to_string(),
            other => other.usda(),
        }
    }
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

// ---- prims and layers ---------------------------------------------------------

/// One prim: a path, a type and its attributes. A transform is the
/// `xformOp:transform` attribute, so it composes like any other attribute.
#[derive(Clone, Debug, PartialEq)]
pub struct Prim {
    pub path: String,
    pub kind: String,
    pub attributes: BTreeMap<String, AttrValue>,
}

impl Prim {
    pub fn new(path: &str, kind: &str) -> Self {
        Self {
            path: path.to_string(),
            kind: kind.to_string(),
            attributes: BTreeMap::new(),
        }
    }

    pub fn transform(&self) -> Option<Mat4> {
        match self.attributes.get("xformOp:transform") {
            Some(AttrValue::Matrix4(matrix)) => Some(*matrix),
            _ => None,
        }
    }

    pub fn set_transform(&mut self, matrix: Mat4) {
        self.attributes
            .insert("xformOp:transform".to_string(), AttrValue::Matrix4(matrix));
    }

    /// The prim's own name, the last part of its path.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// One layer: a name, a default prim, and the prims it holds as specs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    pub name: String,
    pub default_prim: Option<String>,
    pub prims: BTreeMap<String, Prim>,
}

impl Layer {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            default_prim: None,
            prims: BTreeMap::new(),
        }
    }

    /// Write a prim spec, and give every missing parent a spec too, so the
    /// file nests and the composed stage has the whole path.
    pub fn set_prim(&mut self, prim: Prim) {
        for ancestor in ancestors(&prim.path) {
            self.prims
                .entry(ancestor.clone())
                .or_insert_with(|| Prim::new(&ancestor, "Xform"));
        }
        self.prims.insert(prim.path.clone(), prim);
    }

    /// Add or replace one attribute on a prim, creating the spec when needed.
    /// A spec made only for an attribute is an `over`: it has no type opinion,
    /// so a weaker layer's type still wins.
    pub fn set_attribute(&mut self, path: &str, name: &str, value: AttrValue) {
        let entry = self
            .prims
            .entry(path.to_string())
            .or_insert_with(|| Prim::new(path, ""));
        entry.attributes.insert(name.to_string(), value);
        for ancestor in ancestors(path) {
            self.prims
                .entry(ancestor.clone())
                .or_insert_with(|| Prim::new(&ancestor, "Xform"));
        }
    }
}

/// Every ancestor path of `path`, parents first, without the root `/`.
fn ancestors(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = path.to_string();
    while let Some(index) = current.rfind('/') {
        if index == 0 {
            break;
        }
        current = current[..index].to_string();
        out.push(current.clone());
    }
    out.reverse();
    out
}

/// A stage: layers strongest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stage {
    pub layers: Vec<Layer>,
}

impl Stage {
    pub fn new(layer: Layer) -> Self {
        Self {
            layers: vec![layer],
        }
    }

    pub fn root(&self) -> &Layer {
        &self.layers[0]
    }

    pub fn root_mut(&mut self) -> &mut Layer {
        &mut self.layers[0]
    }

    pub fn default_prim(&self) -> Option<String> {
        self.layers
            .iter()
            .find_map(|layer| layer.default_prim.clone())
    }

    /// The composed stage: one map of every prim, with the strongest opinion of
    /// every attribute. Weakest first, so the strongest write wins.
    pub fn compose(&self) -> BTreeMap<String, Prim> {
        let mut out: BTreeMap<String, Prim> = BTreeMap::new();
        for layer in self.layers.iter().rev() {
            for (path, prim) in &layer.prims {
                match out.get_mut(path) {
                    Some(existing) => {
                        // An `over` carries no type opinion, so it leaves the
                        // weaker layer's type in place.
                        if !prim.kind.is_empty() {
                            existing.kind = prim.kind.clone();
                        }
                        for (name, value) in &prim.attributes {
                            existing.attributes.insert(name.clone(), value.clone());
                        }
                    }
                    None => {
                        out.insert(path.clone(), prim.clone());
                    }
                }
            }
        }
        out
    }

    /// Flatten the stage into one layer, the way a LOP Flatten does.
    pub fn flatten(&self) -> Layer {
        let prims = self.compose();
        let mut layer = Layer::new("flattened");
        layer.default_prim = self
            .default_prim()
            .or_else(|| prims.keys().find(|path| !path[1..].contains('/')).cloned());
        layer.prims = prims;
        layer
    }
}

/// Compose a referenced stage into a layer, mapped onto `target`. The
/// referenced default prim lands on `target`, so its children keep their names.
pub fn reference_layer(stage: &Stage, target: &str) -> Layer {
    let mut layer = Layer::new("reference");
    let root = stage
        .default_prim()
        .or_else(|| stage.compose().keys().next().cloned())
        .unwrap_or_else(|| "/".to_string());
    for (path, prim) in stage.compose() {
        let rest = path
            .strip_prefix(&root)
            .filter(|_| path == root || path.starts_with(&format!("{root}/")))
            .unwrap_or(path.as_str());
        let mapped = format!("{}{}", target.trim_end_matches('/'), rest);
        let mapped = if mapped.is_empty() {
            target.to_string()
        } else {
            mapped
        };
        let mut copied = prim.clone();
        copied.path = mapped.clone();
        layer.set_prim(copied);
    }
    layer.default_prim = Some(target.to_string());
    layer
}

// ---- .usda text ---------------------------------------------------------------

/// Write one layer as `.usda`. Prims nest by path, in path order.
pub fn to_usda(layer: &Layer) -> String {
    let mut out = String::with_capacity(1024 + layer.prims.len() * 128);
    out.push_str("#usda 1.0\n(\n");
    if let Some(default) = &layer.default_prim {
        let name = default.rsplit('/').next().unwrap_or(default);
        out.push_str(&format!("    defaultPrim = \"{}\"\n", escape(name)));
    }
    out.push_str("    metersPerUnit = 1\n    upAxis = \"Y\"\n)\n\n");
    let mut open: Vec<String> = Vec::new();
    for (path, prim) in &layer.prims {
        let depth = path.matches('/').count() - 1;
        while open.len() > depth {
            open.pop();
            let indent = "    ".repeat(open.len());
            out.push_str(&format!("{indent}}}\n"));
        }
        while open.len() < depth {
            // A gap in the path: hold it with a Xform so the file nests.
            let indent = "    ".repeat(open.len());
            let name = path
                .split('/')
                .nth(open.len() + 1)
                .unwrap_or("Prim")
                .to_string();
            out.push_str(&format!(
                "{indent}def Xform \"{}\"\n{indent}{{\n",
                escape(&name)
            ));
            open.push(name);
        }
        let indent = "    ".repeat(depth);
        if prim.kind.is_empty() {
            // An `over` only overrides attributes; it sets no type.
            out.push_str(&format!(
                "{indent}over \"{}\"\n{indent}{{\n",
                escape(prim.name())
            ));
        } else {
            out.push_str(&format!(
                "{indent}def {} \"{}\"\n{indent}{{\n",
                prim.kind,
                escape(prim.name())
            ));
        }
        let inner = "    ".repeat(depth + 1);
        for (attribute, value) in &prim.attributes {
            if matches!(value, AttrValue::Rel(_)) {
                out.push_str(&format!("{inner}rel {attribute} = {}\n", value.usda()));
            } else {
                out.push_str(&format!(
                    "{inner}{} {attribute} = {}\n",
                    value.type_name(),
                    value.usda()
                ));
            }
        }
        if prim.transform().is_some() {
            out.push_str(&format!(
                "{inner}uniform token[] xformOpOrder = [\"xformOp:transform\"]\n"
            ));
        }
        open.push(prim.name().to_string());
    }
    while let Some(_name) = open.pop() {
        let indent = "    ".repeat(open.len());
        out.push_str(&format!("{indent}}}\n"));
    }
    out
}

/// A parse error carries the line number so a bad file reads clearly.
fn parse_error(line: usize, message: &str) -> String {
    format!("line {line}: {message}")
}

fn unquote(text: &str) -> String {
    let trimmed = text.trim();
    let inner = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.strip_suffix('"').unwrap_or(trimmed)
    } else if let Some(rest) = trimmed.strip_prefix('\'') {
        rest.strip_suffix('\'').unwrap_or(trimmed)
    } else {
        trimmed
    };
    inner
        .replace("\\\"", "\"")
        .replace("\\'", "'")
        .replace("\\\\", "\\")
}

fn numbers(text: &str) -> Vec<f64> {
    let cleaned: String = text
        .chars()
        .map(|ch| {
            if ch.is_ascii_digit() || matches!(ch, '-' | '+' | '.' | 'e' | 'E') {
                ch
            } else {
                ' '
            }
        })
        .collect();
    cleaned
        .split_whitespace()
        .filter_map(|word| word.parse::<f64>().ok())
        .collect()
}

fn parse_relationship(text: &str) -> Vec<String> {
    text.split('<')
        .skip(1)
        .filter_map(|part| part.split('>').next())
        .map(|path| path.trim().to_string())
        .filter(|path| path.starts_with('/'))
        .collect()
}

fn parse_value(kind: &str, text: &str) -> Option<AttrValue> {
    let text = text.trim();
    match kind {
        "rel" | "relationship" => {
            let targets = parse_relationship(text);
            if targets.is_empty() {
                None
            } else {
                Some(AttrValue::Rel(targets))
            }
        }
        "token" => Some(AttrValue::Token(unquote(text))),
        "string" => Some(AttrValue::Text(unquote(text))),
        "bool" => Some(AttrValue::Bool(!text.starts_with('0') && text != "false")),
        "int" | "uint" => text.parse::<i64>().ok().map(AttrValue::Int),
        "float" => text.parse::<f32>().ok().map(AttrValue::Float),
        "double" => text.parse::<f64>().ok().map(AttrValue::Double),
        "float3" | "vector3f" | "normal3f" | "point3f" => {
            let values = numbers(text);
            (values.len() >= 3)
                .then(|| AttrValue::Float3(values[0] as f32, values[1] as f32, values[2] as f32))
        }
        "color3f" => {
            let values = numbers(text);
            (values.len() >= 3)
                .then(|| AttrValue::Color3f(values[0] as f32, values[1] as f32, values[2] as f32))
        }
        "matrix4d" | "matrix4f" => {
            let values = numbers(text);
            if values.len() < 16 {
                return None;
            }
            // The file holds the rows USD multiplies a point row vector by,
            // which is the transpose of the matrix, so the numbers are already
            // in the column major order glam stores.
            let mut flat = [0.0f32; 16];
            for (index, value) in values.iter().take(16).enumerate() {
                flat[index] = *value as f32;
            }
            Some(AttrValue::Matrix4(Mat4::from_cols_array(&flat)))
        }
        _ => None,
    }
}

/// Read a `.usda` file into one layer. This reads the subset Stream writes:
/// the header metadata, nested `def` prims, attributes with the types above and
/// `rel` relationships. Everything else is skipped, not guessed.
pub fn parse_usda(text: &str) -> Result<Layer, String> {
    let mut layer = Layer::new("root");
    let mut prims: BTreeMap<String, Prim> = BTreeMap::new();
    // The open prims: their name, and the depth at which their body closes.
    let mut frames: Vec<(String, usize)> = Vec::new();
    let mut depth = 0usize;
    let mut in_header = false;
    let mut started = false;
    // Join attribute values that span several lines before parsing.
    let mut logical_lines: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            if let Some(value) = pending.take() {
                logical_lines.push(value);
            }
            logical_lines.push(String::new());
            continue;
        }
        if let Some(buffer) = &mut pending {
            *buffer = format!("{} {}", buffer, trimmed);
            if brackets_balanced(buffer) {
                logical_lines.push(buffer.clone());
                pending = None;
            }
            continue;
        }
        if parse_attribute(trimmed).is_some() && !brackets_balanced(trimmed) {
            pending = Some(trimmed.to_string());
        } else {
            logical_lines.push(trimmed.to_string());
        }
    }
    if let Some(value) = pending.take() {
        logical_lines.push(value);
    }

    for (index, logical) in logical_lines.iter().enumerate() {
        let line = index + 1;
        let trimmed = logical.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            if trimmed.starts_with("#usda") {
                started = true;
            }
            continue;
        }
        if !started {
            return Err(parse_error(
                line,
                "the file does not start with `#usda 1.0`",
            ));
        }
        if trimmed == "(" && !in_header && depth == 0 {
            in_header = true;
            continue;
        }
        if trimmed == ")" && in_header {
            in_header = false;
            continue;
        }
        if in_header {
            if let Some(rest) = trimmed.strip_prefix("defaultPrim") {
                let value = unquote(rest.trim_start_matches(['=', ' ']));
                let name = value.trim_start_matches('/').to_string();
                layer.default_prim = Some(format!("/{name}"));
            }
            continue;
        }
        if trimmed == "{" {
            depth += 1;
            continue;
        }
        if trimmed == "}" {
            if frames.last().is_some_and(|(_, close)| *close == depth) {
                frames.pop();
            }
            depth = depth.saturating_sub(1);
            continue;
        }
        let words: Vec<&str> = trimmed.split_whitespace().collect();
        if words.len() >= 2 && words[0] == "over" {
            let name = unquote(words[1]);
            frames.push((name, depth + 1));
            let full = path_of(&frames);
            prims
                .entry(full.clone())
                .or_insert_with(|| Prim::new(&full, ""));
            continue;
        }
        if words.len() >= 3 && matches!(words[0], "def" | "class") {
            let kind = words[1].to_string();
            let name = unquote(words[2]);
            frames.push((name, depth + 1));
            let full = path_of(&frames);
            prims
                .entry(full.clone())
                .or_insert_with(|| Prim::new(&full, &kind));
            continue;
        }
        // An attribute line: `[uniform] [custom] <type> <name> = <value>`
        if let Some((type_word, name, value_text)) = parse_attribute(&trimmed) {
            if name == "xformOpOrder" || frames.is_empty() {
                continue;
            }
            let Some(value) = parse_value(type_word, value_text) else {
                continue;
            };
            let full = path_of(&frames);
            prims
                .entry(full.clone())
                .or_insert_with(|| Prim::new(&full, "Xform"))
                .attributes
                .insert(name, value);
        }
    }
    layer.prims = prims;
    Ok(layer)
}

fn path_of(frames: &[(String, usize)]) -> String {
    let mut full = String::new();
    for (name, _) in frames {
        full.push('/');
        full.push_str(name);
    }
    full
}

fn brackets_balanced(text: &str) -> bool {
    let mut depth = 0i32;
    for ch in text.chars() {
        match ch {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth -= 1,
            _ => {}
        }
    }
    depth == 0
}

/// Split `float x = 1`, `rel material:binding = </a>` and
/// `uniform token[] xformOpOrder = [...]` into type, name and value.
fn parse_attribute(line: &str) -> Option<(&str, String, &str)> {
    let (left, right) = line.split_once('=')?;
    let words: Vec<&str> = left.split_whitespace().collect();
    if words.len() < 2 {
        return None;
    }
    let type_word = words[0];
    let name = words[words.len() - 1];
    if name == "defaultPrim" {
        return None;
    }
    let name = name.trim_end_matches("[]").to_string();
    Some((type_word, name, right.trim()))
}

/// Write one layer as binary `.usdc`.
#[cfg(not(target_arch = "wasm32"))]
pub fn to_usdc(layer: &Layer) -> Result<Vec<u8>, String> {
    let text = to_usda(layer);
    let data = openusd::usda::parse(&text)
        .map_err(|error| format!("cannot parse generated usda: {error}"))?;
    let mut bytes = Vec::new();
    openusd::usdc::CrateWriter::write(&data, &mut std::io::Cursor::new(&mut bytes))
        .map_err(|error| format!("cannot write usdc: {error}"))?;
    Ok(bytes)
}

/// Read binary `.usdc` bytes into one layer.
#[cfg(not(target_arch = "wasm32"))]
pub fn parse_usdc(bytes: &[u8]) -> Result<Layer, String> {
    let data = openusd::usdc::CrateData::open(bytes.to_vec(), true)
        .map_err(|error| format!("cannot read usdc: {error}"))?;
    let text = openusd::usda::TextWriter::write_to_string(&data)
        .map_err(|error| format!("cannot write usda from usdc: {error}"))?;
    parse_usda(&text)
}

/// Binary USD needs the native OpenUSD crate; the browser reads and writes ASCII only.
#[cfg(target_arch = "wasm32")]
pub fn to_usdc(_layer: &Layer) -> Result<Vec<u8>, String> {
    Err("binary USD is not available in the browser build".to_string())
}

/// Binary USD needs the native OpenUSD crate; the browser reads and writes ASCII only.
#[cfg(target_arch = "wasm32")]
pub fn parse_usdc(_bytes: &[u8]) -> Result<Layer, String> {
    Err("binary USD is not available in the browser build".to_string())
}

/// Read a `.usda` file from disk into a stage of one layer.
pub fn read_file(path: &str) -> Result<Stage, String> {
    let trimmed = path.trim();
    if std::path::Path::new(trimmed)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("usdc"))
    {
        let bytes =
            std::fs::read(trimmed).map_err(|error| format!("cannot read {path}: {error}"))?;
        let mut layer = parse_usdc(&bytes)?;
        let name = std::path::Path::new(trimmed)
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| "root".to_string());
        layer.name = name;
        return Ok(Stage::new(layer));
    }
    let text =
        std::fs::read_to_string(trimmed).map_err(|error| format!("cannot read {path}: {error}"))?;
    let mut layer = parse_usda(&text)?;
    let name = std::path::Path::new(path.trim())
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "root".to_string());
    layer.name = name;
    Ok(Stage::new(layer))
}

// ---- the node set -------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LopKind {
    Stage,
    Sublayer,
    Reference,
    Xform,
    Transform,
    Modify,
    Merge,
    Group,
    AssignMaterial,
    Material,
    Switch,
    Subnet,
}

impl LopKind {
    pub const ALL: [LopKind; 12] = [
        LopKind::Stage,
        LopKind::Sublayer,
        LopKind::Reference,
        LopKind::Xform,
        LopKind::Transform,
        LopKind::Modify,
        LopKind::Merge,
        LopKind::Group,
        LopKind::AssignMaterial,
        LopKind::Material,
        LopKind::Switch,
        LopKind::Subnet,
    ];

    pub fn name(self) -> &'static str {
        match self {
            LopKind::Stage => "Stage",
            LopKind::Sublayer => "Sublayer",
            LopKind::Reference => "Reference",
            LopKind::Xform => "Xform",
            LopKind::Transform => "Transform",
            LopKind::Modify => "Modify",
            LopKind::Merge => "Merge",
            LopKind::Group => "Group",
            LopKind::AssignMaterial => "Assign Material",
            LopKind::Material => "Material",
            LopKind::Switch => "Switch",
            LopKind::Subnet => "Subnet",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        LopKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.name().eq_ignore_ascii_case(name.trim()))
    }

    pub fn is_known(name: &str) -> bool {
        LopKind::from_name(name).is_some()
    }

    pub fn input_names(self) -> &'static [&'static str] {
        match self {
            LopKind::Stage => &[],
            LopKind::Merge | LopKind::Switch => &["a", "b"],
            _ => &["input"],
        }
    }

    pub fn value_labels(self) -> &'static [&'static str] {
        match self {
            LopKind::Xform | LopKind::Transform => &[
                "Translate X",
                "Translate Y",
                "Translate Z",
                "Rotate X",
                "Rotate Y",
                "Rotate Z",
                "Scale X",
                "Scale Y",
                "Scale Z",
            ],
            LopKind::Modify => &["Type", "X", "Y", "Z"],
            LopKind::Material => &[
                "Base Red",
                "Base Green",
                "Base Blue",
                "Roughness",
                "Metallic",
                "Specular",
                "Emission Red",
                "Emission Green",
                "Emission Blue",
                "Opacity",
            ],
            LopKind::Switch => &["Input"],
            _ => &[],
        }
    }

    pub fn defaults(self) -> Vec<f32> {
        match self {
            LopKind::Xform | LopKind::Transform => {
                vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
            }
            LopKind::Modify => vec![0.0, 1.0, 0.0, 0.0],
            LopKind::Material => vec![0.8, 0.8, 0.8, 0.5, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            LopKind::Switch => vec![0.0],
            _ => Vec::new(),
        }
    }

    pub fn value_choice(self, index: usize) -> Option<&'static [&'static str]> {
        match (self, index) {
            (LopKind::Modify, 0) => Some(&[
                "float", "double", "int", "bool", "token", "string", "float3", "color3f",
            ]),
            _ => None,
        }
    }

    /// The label of the node's `name` field, which is the prim path or layer
    /// name for most kinds.
    pub fn name_label(self) -> &'static str {
        match self {
            LopKind::Stage => "Layer name",
            LopKind::Reference => "Target path",
            LopKind::Xform | LopKind::Transform | LopKind::Modify => "Prim path",
            LopKind::Group => "Collection",
            LopKind::AssignMaterial | LopKind::Material => "Material path",
            LopKind::Sublayer | LopKind::Merge | LopKind::Switch | LopKind::Subnet => "",
        }
    }

    pub fn path_label(self) -> &'static str {
        match self {
            LopKind::Stage => "Open file",
            LopKind::Sublayer => "Sublayer file",
            LopKind::Reference => "Reference file",
            LopKind::Group | LopKind::AssignMaterial => "Match",
            LopKind::Material => "Shading graph",
            LopKind::Subnet => "Nested graph",
            _ => "",
        }
    }

    pub fn attribute_label(self) -> &'static str {
        match self {
            LopKind::Xform => "Prim type",
            LopKind::Modify => "Attribute",
            _ => "",
        }
    }

    /// The prim a node makes when it has no prim path.
    pub fn default_path(self) -> &'static str {
        match self {
            LopKind::Stage => "/root",
            LopKind::Xform => "/root/geo/prim",
            LopKind::Material => "/root/materials/material",
            _ => "",
        }
    }
}

// ---- the graph ----------------------------------------------------------------

/// One LOP node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LopNode {
    pub id: u32,
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub attribute: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub inputs: Vec<Option<u32>>,
    #[serde(default)]
    pub values: Vec<f32>,
}

impl LopNode {
    pub fn kind_of(&self) -> Option<LopKind> {
        LopKind::from_name(&self.kind)
    }

    pub fn input(&self, slot: usize) -> Option<u32> {
        self.inputs.get(slot).copied().flatten()
    }

    fn label(&self) -> String {
        if self.name.trim().is_empty() {
            self.kind_of()
                .map(|kind| kind.default_path().to_string())
                .unwrap_or_default()
        } else {
            self.name.trim().to_string()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Graph {
    #[serde(default)]
    pub nodes: Vec<LopNode>,
    #[serde(default)]
    pub output: Option<u32>,
}

impl Graph {
    pub fn parse(text: &str) -> Result<Graph, String> {
        if text.trim().is_empty() {
            return Ok(Graph::default_graph());
        }
        let graph: Graph = serde_json::from_str(text)
            .map_err(|error| format!("LOP Network could not read its graph: {error}"))?;
        for node in &graph.nodes {
            if !LopKind::is_known(&node.kind) {
                return Err(format!(
                    "LOP Network has no node called {} (node {})",
                    node.kind, node.id
                ));
            }
        }
        Ok(graph)
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// A stage with a box under it: Stage, Xform, Transform.
    pub fn default_graph() -> Graph {
        Graph {
            nodes: vec![
                LopNode {
                    id: 1,
                    kind: "Stage".to_string(),
                    name: "root".to_string(),
                    path: String::new(),
                    attribute: String::new(),
                    value: String::new(),
                    inputs: vec![],
                    values: vec![],
                },
                LopNode {
                    id: 2,
                    kind: "Xform".to_string(),
                    name: "/root/geo/box".to_string(),
                    path: String::new(),
                    attribute: "Cube".to_string(),
                    value: String::new(),
                    inputs: vec![Some(1)],
                    values: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                },
                LopNode {
                    id: 3,
                    kind: "Transform".to_string(),
                    name: "/root/geo/box".to_string(),
                    path: String::new(),
                    attribute: String::new(),
                    value: String::new(),
                    inputs: vec![Some(2)],
                    values: vec![0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                },
            ],
            output: Some(3),
        }
    }

    pub fn node(&self, id: u32) -> Option<&LopNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn node_mut(&mut self, id: u32) -> Option<&mut LopNode> {
        self.nodes.iter_mut().find(|node| node.id == id)
    }

    pub fn next_id(&self) -> u32 {
        self.nodes.iter().map(|node| node.id).max().unwrap_or(0) + 1
    }

    pub fn output_node(&self) -> Option<u32> {
        self.output
            .filter(|id| self.node(*id).is_some())
            .or_else(|| self.nodes.last().map(|node| node.id))
    }

    pub fn add(&mut self, kind: LopKind) -> u32 {
        let id = self.next_id();
        let node = LopNode {
            id,
            kind: kind.name().to_string(),
            name: kind.default_path().to_string(),
            path: String::new(),
            attribute: if kind == LopKind::Xform {
                "Xform".to_string()
            } else {
                String::new()
            },
            value: String::new(),
            inputs: vec![None; kind.input_names().len()],
            values: kind.defaults(),
        };
        self.nodes.push(node);
        let previous = self.nodes.iter().rev().nth(1).map(|node| node.id);
        if let (Some(previous), Some(node)) = (previous, self.nodes.last_mut()) {
            for slot in 0..node.inputs.len() {
                node.inputs[slot] = Some(previous);
            }
        }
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

    pub fn candidates(&self, node: u32, _slot: usize) -> Vec<u32> {
        self.nodes
            .iter()
            .filter(|candidate| candidate.id != node)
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

    pub fn compile(&self) -> Result<Program, String> {
        if self.nodes.is_empty() {
            return Err("LOP Network has no nodes".to_string());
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
                .ok_or_else(|| format!("LOP Network lost node {id}"))?;
            let kind = node
                .kind_of()
                .ok_or_else(|| format!("LOP Network has no node called {}", node.kind))?;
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
                file: node.path.trim().to_string(),
                attribute: node.attribute.trim().to_string(),
                value: node.value.clone(),
                values: node.values.clone(),
                inputs,
            });
        }
        let output = self
            .output_node()
            .and_then(|id| index.get(&id).copied())
            .ok_or_else(|| "LOP Network has no output node".to_string())?;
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
                    "LOP Network has a loop through node {id}; a wire cannot feed itself"
                ));
            }
            None => {}
        }
        let node = self
            .node(id)
            .ok_or_else(|| format!("LOP Network is wired to node {id}, which is missing"))?;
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
    kind: LopKind,
    name: String,
    file: String,
    attribute: String,
    value: String,
    values: Vec<f32>,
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

fn value(values: &[f32], index: usize, fallback: f32) -> f32 {
    values.get(index).copied().unwrap_or(fallback)
}

/// The transform a Xform or Transform node writes.
fn matrix_of(values: &[f32]) -> Mat4 {
    let translate = Vec3::new(
        value(values, 0, 0.0),
        value(values, 1, 0.0),
        value(values, 2, 0.0),
    );
    let rotate = Vec3::new(
        value(values, 3, 0.0),
        value(values, 4, 0.0),
        value(values, 5, 0.0),
    );
    let scale = Vec3::new(
        value(values, 6, 1.0),
        value(values, 7, 1.0),
        value(values, 8, 1.0),
    );
    Mat4::from_scale_rotation_translation(
        scale,
        glam::Quat::from_euler(
            glam::EulerRot::XYZ,
            rotate.x.to_radians(),
            rotate.y.to_radians(),
            rotate.z.to_radians(),
        ),
        translate,
    )
}

/// Match a prim path against a rule. An empty rule matches every prim, a rule
/// that starts with `/` matches that path and everything under it, and any
/// other rule is a glob on the prim's own name.
pub fn matches(rule: &str, path: &str) -> bool {
    let rule = rule.trim();
    if rule.is_empty() {
        return true;
    }
    if rule.starts_with('/') {
        return path == rule || path.starts_with(&format!("{}/", rule.trim_end_matches('/')));
    }
    glob(rule, path.rsplit('/').next().unwrap_or(path))
}

fn glob(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let mut memo = vec![vec![None; text.len() + 1]; pattern.len() + 1];
    fn walk(
        pattern: &[char],
        text: &[char],
        i: usize,
        j: usize,
        memo: &mut [Vec<Option<bool>>],
    ) -> bool {
        if let Some(known) = memo[i][j] {
            return known;
        }
        let answer = if i == pattern.len() {
            j == text.len()
        } else if pattern[i] == '*' {
            walk(pattern, text, i + 1, j, memo)
                || (j < text.len() && walk(pattern, text, i, j + 1, memo))
        } else if j < text.len() && (pattern[i] == '?' || pattern[i] == text[j]) {
            walk(pattern, text, i + 1, j + 1, memo)
        } else {
            false
        };
        memo[i][j] = Some(answer);
        answer
    }
    walk(&pattern, &text, 0, 0, &mut memo)
}

fn eval_step(
    step: &Step,
    inputs: &[Option<&Stage>],
    base: Option<&Stage>,
) -> Result<Stage, String> {
    let first = inputs.first().copied().flatten().or(base);
    let second = inputs.get(1).copied().flatten();
    let input = |name: &str| -> Result<Stage, String> {
        first.cloned().ok_or_else(|| {
            format!(
                "LOP Network {} node {} has no input stage",
                step.kind.name(),
                name
            )
        })
    };
    match step.kind {
        LopKind::Stage => {
            let mut stage = if step.file.trim().is_empty() {
                let mut layer = Layer::new(if step.name.is_empty() {
                    "root"
                } else {
                    &step.name
                });
                let root = if step.name.starts_with('/') {
                    step.name.clone()
                } else {
                    format!(
                        "/{}",
                        if step.name.is_empty() {
                            "root"
                        } else {
                            &step.name
                        }
                    )
                };
                let name = root.rsplit('/').next().unwrap_or("root").to_string();
                let path = format!("/{name}");
                layer.set_prim(Prim::new(&path, "Xform"));
                layer.default_prim = Some(path);
                Stage::new(layer)
            } else {
                read_file(&step.file)?
            };
            if stage.root().default_prim.is_none() {
                let root = stage.compose().keys().next().cloned();
                if let Some(root) = root {
                    stage.root_mut().default_prim = Some(root);
                }
            }
            Ok(stage)
        }
        LopKind::Sublayer => {
            let mut stage = input(&step.name)?;
            let sub = read_file(&step.file)?;
            let mut layer = sub.flatten();
            layer.name = std::path::Path::new(step.file.trim())
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_else(|| "sublayer".to_string());
            stage.layers.push(layer);
            Ok(stage)
        }
        LopKind::Reference => {
            let mut stage = input(&step.name)?;
            let referenced = read_file(&step.file)?;
            let target = if step.name.trim().is_empty() {
                "/root".to_string()
            } else {
                step.name.trim().to_string()
            };
            let layer = reference_layer(&referenced, &target);
            stage.layers.push(layer);
            Ok(stage)
        }
        LopKind::Xform => {
            let mut stage = input(&step.name)?;
            let path = if step.name.trim().is_empty() {
                "/root/prim".to_string()
            } else {
                step.name.trim().to_string()
            };
            let kind = if step.attribute.is_empty() {
                "Xform"
            } else {
                &step.attribute
            };
            let mut prim = Prim::new(&path, kind);
            if step.values.iter().any(|value| *value != 0.0) || step.values.len() >= 9 {
                prim.set_transform(matrix_of(&step.values));
            }
            stage.root_mut().set_prim(prim);
            Ok(stage)
        }
        LopKind::Transform => {
            let mut stage = input(&step.name)?;
            let rule = step.name.trim();
            let paths = matching(&stage, rule);
            if paths.is_empty() {
                return Err(format!(
                    "LOP Network Transform found no prim matching `{rule}`"
                ));
            }
            let matrix = matrix_of(&step.values);
            for path in paths {
                stage.root_mut().set_attribute(
                    &path,
                    "xformOp:transform",
                    AttrValue::Matrix4(matrix),
                );
            }
            Ok(stage)
        }
        LopKind::Modify => {
            let mut stage = input(&step.name)?;
            let rule = step.name.trim();
            let attribute = if step.attribute.trim().is_empty() {
                "custom:value"
            } else {
                step.attribute.trim()
            };
            let kind = value(&step.values, 0, 0.0) as i32;
            let number = |index: usize| value(&step.values, index, 0.0);
            let attr = match kind {
                1 => AttrValue::Double(number(1) as f64),
                2 => AttrValue::Int(number(1) as i64),
                3 => AttrValue::Bool(number(1) != 0.0),
                4 => AttrValue::Token(step.value.clone()),
                5 => AttrValue::Text(step.value.clone()),
                6 => AttrValue::Float3(number(1), number(2), number(3)),
                7 => AttrValue::Color3f(number(1), number(2), number(3)),
                _ => AttrValue::Float(number(1)),
            };
            let paths = matching(&stage, rule);
            if paths.is_empty() {
                return Err(format!(
                    "LOP Network Modify found no prim matching `{rule}`"
                ));
            }
            for path in paths {
                stage
                    .root_mut()
                    .set_attribute(&path, attribute, attr.clone());
            }
            Ok(stage)
        }
        LopKind::Merge => {
            let mut stage = input(&step.name)?;
            if let Some(second) = second {
                stage.layers.extend(second.layers.iter().cloned());
            }
            Ok(stage)
        }
        LopKind::Group => {
            let mut stage = input(&step.name)?;
            let rule = step.file.trim();
            let collection = if step.name.trim().is_empty() {
                "group"
            } else {
                step.name.trim()
            };
            let paths: Vec<String> = matching(&stage, rule)
                .into_iter()
                .filter(|path| {
                    let prim = stage.compose().get(path).cloned();
                    prim.is_some_and(|prim| prim.kind != "Material")
                })
                .collect();
            if paths.is_empty() {
                return Err(format!("LOP Network Group found no prim matching `{rule}`"));
            }
            let target = stage.default_prim().unwrap_or_else(|| "/root".to_string());
            stage.root_mut().set_attribute(
                &target,
                &format!("collection:{collection}:expansionRule"),
                AttrValue::Token("explicitOnly".to_string()),
            );
            stage.root_mut().set_attribute(
                &target,
                &format!("collection:{collection}:includes"),
                AttrValue::Rel(paths),
            );
            Ok(stage)
        }
        LopKind::AssignMaterial => {
            let mut stage = input(&step.name)?;
            let rule = step.file.trim();
            let material = if step.name.trim().is_empty() {
                "/root/materials/material".to_string()
            } else {
                step.name.trim().to_string()
            };
            let paths = matching(&stage, rule);
            if paths.is_empty() {
                return Err(format!(
                    "LOP Network Assign Material found no prim matching `{rule}`"
                ));
            }
            for path in paths {
                stage.root_mut().set_attribute(
                    &path,
                    "material:binding",
                    AttrValue::Rel(vec![material.clone()]),
                );
            }
            Ok(stage)
        }
        LopKind::Material => {
            let mut stage = input(&step.name)?;
            let path = if step.name.trim().is_empty() {
                "/root/materials/material".to_string()
            } else {
                step.name.trim().to_string()
            };
            let number = |index: usize, fallback: f32| value(&step.values, index, fallback);
            let mut material = Prim::new(&path, "Material");
            // A material points at the shader that makes its surface.
            material.attributes.insert(
                "outputs:surface".to_string(),
                AttrValue::Rel(vec![format!("{path}/Surface")]),
            );
            let mut shader = Prim::new(&format!("{path}/Surface"), "Shader");
            shader.attributes.insert(
                "info:id".to_string(),
                AttrValue::Token("UsdPreviewSurface".to_string()),
            );
            shader.attributes.insert(
                "inputs:diffuseColor".to_string(),
                AttrValue::Color3f(number(0, 0.8), number(1, 0.8), number(2, 0.8)),
            );
            shader.attributes.insert(
                "inputs:roughness".to_string(),
                AttrValue::Float(number(3, 0.5)),
            );
            shader.attributes.insert(
                "inputs:metallic".to_string(),
                AttrValue::Float(number(4, 0.0)),
            );
            shader.attributes.insert(
                "inputs:specular".to_string(),
                AttrValue::Float(number(5, 1.0)),
            );
            shader.attributes.insert(
                "inputs:emissiveColor".to_string(),
                AttrValue::Color3f(number(6, 0.0), number(7, 0.0), number(8, 0.0)),
            );
            shader.attributes.insert(
                "inputs:opacity".to_string(),
                AttrValue::Float(number(9, 1.0)),
            );
            // A shading graph turns the inputs into the whole material.
            if !step.file.trim().is_empty() {
                shader.attributes.insert(
                    "string stream:shader".to_string(),
                    AttrValue::Text(step.file.clone()),
                );
            }
            stage.root_mut().set_prim(material);
            stage.root_mut().set_prim(shader);
            Ok(stage)
        }
        LopKind::Switch => {
            let index = value(&step.values, 0, 0.0) as i32;
            if index.clamp(0, 1) == 1 {
                second
                    .cloned()
                    .ok_or_else(|| "LOP Network Switch has no second input stage".to_string())
            } else {
                input(&step.name)
            }
        }
        LopKind::Subnet => {
            let nested = Graph::parse(&step.value)?;
            eval_graph(&nested, first)
        }
    }
}

/// The paths in the composed stage that a rule matches, in path order.
fn matching(stage: &Stage, rule: &str) -> Vec<String> {
    let composed = stage.compose();
    composed
        .keys()
        .filter(|path| **path != "/" && matches(rule, path))
        .cloned()
        .collect()
}

/// Cook a graph into a stage. `base` is the stage a node with no input starts
/// from, which is how a Subnet hands its input to the nodes inside it.
pub fn eval_graph(graph: &Graph, base: Option<&Stage>) -> Result<Stage, String> {
    let program = graph.compile()?;
    let mut results: Vec<Stage> = Vec::with_capacity(program.steps.len());
    for step in &program.steps {
        let mut inputs: Vec<Option<&Stage>> = Vec::with_capacity(step.inputs.len());
        for source in &step.inputs {
            inputs.push(match source {
                Some(source) if *source != usize::MAX => results.get(*source),
                _ => None,
            });
        }
        results.push(eval_step(step, &inputs, base)?);
    }
    results
        .get(program.output)
        .cloned()
        .ok_or_else(|| "LOP Network cooked no stage".to_string())
}

// ---- the cook and its report --------------------------------------------------

pub const P_GRAPH: usize = 1;

#[derive(Clone, Debug)]
pub struct PrimSummary {
    pub path: String,
    pub kind: String,
    pub attributes: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub nodes: usize,
    pub steps: usize,
    pub layers: usize,
    pub prims: usize,
    pub milliseconds: f32,
    pub flatten_milliseconds: f32,
    pub summaries: Vec<PrimSummary>,
    pub flat_text: String,
}

impl Report {
    /// The prim list as text, one line per prim.
    pub fn prim_list(&self) -> String {
        self.summaries
            .iter()
            .map(|prim| format!("{} ({})", prim.path, prim.kind))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Cook a graph and return the composed stage and its report.
pub fn run(graph: &Graph) -> Result<(Stage, Report), String> {
    let start = Instant::now();
    let stage = eval_graph(graph, None)?;
    let milliseconds = start.elapsed().as_secs_f32() * 1000.0;
    let flatten_start = Instant::now();
    let flat = stage.flatten();
    let flattened = to_usda(&flat);
    let flatten_milliseconds = flatten_start.elapsed().as_secs_f32() * 1000.0;
    let program = graph.compile()?;
    let mut summaries = Vec::with_capacity(flat.prims.len());
    for prim in flat.prims.values() {
        let mut attributes: Vec<(String, String)> = prim
            .attributes
            .iter()
            .map(|(name, value)| {
                (
                    name.clone(),
                    format!("{} {}", value.type_name(), value.short()),
                )
            })
            .collect();
        if prim.transform().is_some() {
            attributes.push((
                "xformOpOrder".to_string(),
                "uniform token[] [\"xformOp:transform\"]".to_string(),
            ));
        }
        summaries.push(PrimSummary {
            path: prim.path.clone(),
            kind: prim.kind.clone(),
            attributes,
        });
    }
    let report = Report {
        nodes: graph.nodes.len(),
        steps: program.steps(),
        layers: stage.layers.len(),
        prims: flat.prims.len(),
        milliseconds,
        flatten_milliseconds,
        summaries,
        flat_text: flattened,
    };
    Ok((stage, report))
}

/// The node entry point: cook the graph in the text parameter and keep the
/// report for the pane.
pub fn cook(values: &Values) -> Result<Report, String> {
    let result = (|| {
        let graph = Graph::parse(values.string(P_GRAPH))?;
        let (_, report) = run(&graph)?;
        Ok::<Report, String>(report)
    })();
    match result {
        Ok(report) => {
            LAST_REPORT.with(|slot| *slot.borrow_mut() = Some(report.clone()));
            clear_error();
            Ok(report)
        }
        Err(error) => {
            record_error(&error);
            Err(error)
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

/// Write a flattened stage to a `.usda` file.
pub fn write_flat(path: &str, graph: &Graph) -> Result<Report, String> {
    let (stage, report) = run(graph)?;
    let trimmed = path.trim();
    if std::path::Path::new(trimmed)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("usdc"))
    {
        let bytes = to_usdc(&stage.flatten())?;
        std::fs::write(trimmed, bytes).map_err(|error| format!("cannot write {path}: {error}"))?;
    } else {
        std::fs::write(trimmed, &report.flat_text)
            .map_err(|error| format!("cannot write {path}: {error}"))?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, kind: &str, name: &str, inputs: Vec<Option<u32>>) -> LopNode {
        LopNode {
            id,
            kind: kind.to_string(),
            name: name.to_string(),
            path: String::new(),
            attribute: String::new(),
            value: String::new(),
            inputs,
            values: LopKind::from_name(kind)
                .map(|kind| kind.defaults())
                .unwrap_or_default(),
        }
    }

    fn graph(nodes: Vec<LopNode>) -> Graph {
        let output = nodes.last().map(|node| node.id);
        Graph { nodes, output }
    }

    #[test]
    fn a_stage_root_box_transform_cooks() {
        let graph = Graph::default_graph();
        let (stage, report) = run(&graph).unwrap();
        assert_eq!(report.nodes, 3);
        assert_eq!(stage.layers.len(), 1);
        assert!(
            report
                .summaries
                .iter()
                .any(|prim| prim.path == "/root/geo/box")
        );
        assert!(report.flat_text.starts_with("#usda 1.0"));
        assert!(report.flat_text.contains("def Cube \"box\""));
        // The Xform moved the box up one, the Transform moved it up two.
        let composed = stage.compose();
        let matrix = composed["/root/geo/box"].transform().expect("transform");
        assert!((matrix.w_axis.y - 2.0).abs() < 1e-5);
    }

    #[test]
    fn the_stronger_layer_wins_an_attribute() {
        let mut weak = Layer::new("weak");
        weak.set_attribute("/root", "custom:value", AttrValue::Float(1.0));
        weak.set_attribute("/root/a", "custom:value", AttrValue::Float(1.0));
        let mut strong = Layer::new("strong");
        strong.set_attribute("/root", "custom:value", AttrValue::Float(2.0));
        let stage = Stage {
            layers: vec![strong, weak],
        };
        let composed = stage.compose();
        assert_eq!(
            composed["/root"].attributes["custom:value"],
            AttrValue::Float(2.0)
        );
        // The weaker layer still fills the prim the stronger one never touched.
        assert_eq!(
            composed["/root/a"].attributes["custom:value"],
            AttrValue::Float(1.0)
        );
        // The prim exists because a weaker layer made it.
        assert!(composed.contains_key("/root/a"));
    }

    #[test]
    fn a_reference_lands_on_its_target_and_loses_to_local_opinions() {
        let mut referenced = Layer::new("asset");
        referenced.set_prim(Prim::new("/root/geo/box", "Cube"));
        referenced.set_attribute("/root/geo/box", "size", AttrValue::Float(1.0));
        referenced.default_prim = Some("/root".to_string());
        let referenced = Stage::new(referenced);

        let mut local = Layer::new("root");
        local.set_prim(Prim::new("/root", "Xform"));
        local.default_prim = Some("/root".to_string());
        let mut stage = Stage::new(local);
        stage
            .layers
            .push(reference_layer(&referenced, "/root/props"));
        let composed = stage.compose();
        assert!(composed.contains_key("/root/props/geo/box"));
        assert_eq!(composed["/root/props/geo/box"].kind, "Cube");
        assert_eq!(
            composed["/root/props/geo/box"].attributes["size"],
            AttrValue::Float(1.0)
        );

        // A local opinion on the referenced prim wins.
        stage
            .root_mut()
            .set_attribute("/root/props/geo/box", "size", AttrValue::Float(4.0));
        let composed = stage.compose();
        assert_eq!(
            composed["/root/props/geo/box"].attributes["size"],
            AttrValue::Float(4.0)
        );
    }

    #[test]
    fn a_sublayer_is_weaker_and_round_trips_through_usda() {
        let mut strong = Layer::new("root");
        strong.set_prim(Prim::new("/root", "Xform"));
        strong.set_attribute("/root", "doc", AttrValue::Token("from root".to_string()));
        strong.default_prim = Some("/root".to_string());
        let mut weak = Layer::new("sub");
        weak.set_prim(Prim::new("/root/geo", "Scope"));
        weak.set_attribute("/root", "doc", AttrValue::Token("from sub".to_string()));
        weak.set_attribute("/root/geo", "count", AttrValue::Int(3));
        let stage = Stage {
            layers: vec![strong, weak],
        };
        let flat = stage.flatten();
        assert_eq!(
            flat.prims["/root"].attributes["doc"],
            AttrValue::Token("from root".to_string())
        );
        assert_eq!(
            flat.prims["/root/geo"].attributes["count"],
            AttrValue::Int(3)
        );

        let text = to_usda(&flat);
        let parsed = parse_usda(&text).expect("read our own output");
        assert_eq!(parsed.prims, flat.prims);
        assert_eq!(parsed.default_prim, flat.default_prim);
        assert_eq!(to_usda(&parsed), text, "the text round trips");
    }

    #[test]
    fn every_value_type_writes_and_reads_back() {
        let mut layer = Layer::new("root");
        layer.set_prim(Prim::new("/root", "Xform"));
        layer.default_prim = Some("/root".to_string());
        layer.set_attribute("/root", "f", AttrValue::Float(1.5));
        layer.set_attribute("/root", "d", AttrValue::Double(2.25));
        layer.set_attribute("/root", "i", AttrValue::Int(-7));
        layer.set_attribute("/root", "b", AttrValue::Bool(true));
        layer.set_attribute("/root", "t", AttrValue::Token("hello world".to_string()));
        layer.set_attribute(
            "/root",
            "s",
            AttrValue::Text("a \"quoted\" word".to_string()),
        );
        layer.set_attribute("/root", "f3", AttrValue::Float3(1.0, 2.0, 3.0));
        layer.set_attribute("/root", "c3", AttrValue::Color3f(0.1, 0.2, 0.3));
        layer.set_attribute(
            "/root",
            "mat",
            AttrValue::Matrix4(Mat4::from_scale(Vec3::splat(2.0))),
        );
        layer.set_attribute("/root", "rel", AttrValue::Rel(vec!["/root/a".to_string()]));
        layer.set_attribute(
            "/root",
            "many",
            AttrValue::Rel(vec!["/root/a".to_string(), "/root/b".to_string()]),
        );
        let text = to_usda(&layer);
        let parsed = parse_usda(&text).expect("read it back");
        for (name, value) in &layer.prims["/root"].attributes {
            assert_eq!(&parsed.prims["/root"].attributes[name], value, "{name}");
        }
    }

    #[test]
    fn every_value_type_round_trips_through_usdc() {
        let mut layer = Layer::new("root");
        layer.set_prim(Prim::new("/root", "Xform"));
        layer.default_prim = Some("/root".to_string());
        layer.set_attribute("/root", "f", AttrValue::Float(1.5));
        layer.set_attribute("/root", "d", AttrValue::Double(2.25));
        layer.set_attribute("/root", "i", AttrValue::Int(-7));
        layer.set_attribute("/root", "b", AttrValue::Bool(true));
        layer.set_attribute("/root", "t", AttrValue::Token("hello world".to_string()));
        layer.set_attribute(
            "/root",
            "s",
            AttrValue::Text("a \"quoted\" word".to_string()),
        );
        layer.set_attribute("/root", "f3", AttrValue::Float3(1.0, 2.0, 3.0));
        layer.set_attribute("/root", "c3", AttrValue::Color3f(0.1, 0.2, 0.3));
        layer.set_attribute(
            "/root",
            "mat",
            AttrValue::Matrix4(Mat4::from_scale(Vec3::splat(2.0))),
        );
        layer.set_attribute("/root", "rel", AttrValue::Rel(vec!["/root/a".to_string()]));
        layer.set_attribute(
            "/root",
            "many",
            AttrValue::Rel(vec!["/root/a".to_string(), "/root/b".to_string()]),
        );
        let bytes = to_usdc(&layer).expect("write usdc");
        let parsed = parse_usdc(&bytes).expect("read usdc");
        assert_eq!(parsed.default_prim, layer.default_prim);
        for (name, value) in &layer.prims["/root"].attributes {
            assert_eq!(&parsed.prims["/root"].attributes[name], value, "{name}");
        }
    }

    #[test]
    fn a_stage_with_two_sublayers_round_trips_through_usdc() {
        let mut strong = Layer::new("strong");
        strong.set_prim(Prim::new("/root", "Xform"));
        strong.set_attribute("/root", "doc", AttrValue::Token("from root".to_string()));
        strong.default_prim = Some("/root".to_string());
        let mut weak = Layer::new("sub");
        weak.set_prim(Prim::new("/root/geo", "Scope"));
        weak.set_attribute("/root", "doc", AttrValue::Token("from sub".to_string()));
        weak.set_attribute("/root/geo", "count", AttrValue::Int(3));
        let stage = Stage {
            layers: vec![strong, weak],
        };
        let flat = stage.flatten();
        let bytes = to_usdc(&flat).expect("write usdc");
        let parsed = parse_usdc(&bytes).expect("read usdc");
        assert_eq!(parsed.prims, flat.prims);
        assert_eq!(parsed.default_prim, flat.default_prim);
    }

    #[test]
    fn a_reference_round_trips_through_usdc() {
        let mut referenced = Layer::new("asset");
        referenced.set_prim(Prim::new("/root/geo/box", "Cube"));
        referenced.set_attribute("/root/geo/box", "size", AttrValue::Float(1.0));
        referenced.default_prim = Some("/root".to_string());
        let referenced_stage = Stage::new(referenced);
        let bytes = to_usdc(&referenced_stage.flatten()).expect("write usdc");
        let read_back = parse_usdc(&bytes).expect("read usdc");
        let referenced_stage = Stage::new(read_back);
        let mut local = Layer::new("root");
        local.set_prim(Prim::new("/root", "Xform"));
        local.default_prim = Some("/root".to_string());
        let mut stage = Stage::new(local);
        stage
            .layers
            .push(reference_layer(&referenced_stage, "/root/props"));
        let composed = stage.compose();
        assert!(composed.contains_key("/root/props/geo/box"));
    }

    #[test]
    fn a_truncated_usdc_fails_clearly() {
        let mut layer = Layer::new("root");
        layer.set_prim(Prim::new("/root", "Xform"));
        layer.default_prim = Some("/root".to_string());
        let bytes = to_usdc(&layer).expect("write usdc");
        let truncated = &bytes[..bytes.len() / 2];
        let error = parse_usdc(truncated).expect_err("truncated usdc must fail");
        assert!(!error.is_empty());
    }

    #[test]
    fn a_matrix_is_written_the_usd_way() {
        // Hand written: the translation belongs in the last row, because USD
        // multiplies a row vector by the matrix.
        let matrix = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0));
        let text = AttrValue::Matrix4(matrix).usda();
        assert_eq!(
            text,
            "((1.000000, 0.000000, 0.000000, 0.000000), (0.000000, 1.000000, 0.000000, 0.000000), (0.000000, 0.000000, 1.000000, 0.000000), (1.000000, 2.000000, 3.000000, 1.000000))"
        );
        // And it reads back as the same matrix.
        let parsed = parse_value("matrix4d", &text).expect("matrix");
        assert_eq!(parsed, AttrValue::Matrix4(matrix));
    }

    #[test]
    fn a_rule_matches_paths_names_and_globs() {
        assert!(matches("", "/root/geo/box"));
        assert!(matches("/root/geo", "/root/geo/box"));
        assert!(!matches("/root/geo", "/root/other/box"));
        assert!(matches("box*", "/root/geo/box"));
        assert!(matches("b?x", "/root/geo/box"));
        assert!(!matches("sphere", "/root/geo/box"));
        assert!(matches("/root/geo/box", "/root/geo/box"));
    }

    #[test]
    fn a_group_makes_a_collection_and_a_material_binds() {
        let mut stage_node = node(1, "Stage", "root", vec![]);
        stage_node.name = "root".to_string();
        let mut xform = node(2, "Xform", "/root/geo/box", vec![Some(1)]);
        xform.attribute = "Cube".to_string();
        let mut group = node(3, "Group", "boxes", vec![Some(2)]);
        group.path = "/root/geo".to_string();
        let mut bind = node(4, "Assign Material", "/root/mat", vec![Some(3)]);
        bind.path = "box*".to_string();
        let (stage, report) = run(&graph(vec![stage_node, xform, group, bind])).unwrap();
        let composed = stage.compose();
        assert!(matches!(
            composed["/root"].attributes["collection:boxes:includes"],
            AttrValue::Rel(_)
        ));
        assert_eq!(
            composed["/root/geo/box"].attributes["material:binding"],
            AttrValue::Rel(vec!["/root/mat".to_string()])
        );
        assert!(
            report
                .flat_text
                .contains("rel collection:boxes:includes = [<")
        );
        assert!(
            report
                .flat_text
                .contains("rel material:binding = </root/mat>")
        );
    }

    #[test]
    fn a_switch_picks_an_input_and_a_merge_keeps_the_first_stronger() {
        let mut a = node(1, "Stage", "left", vec![]);
        a.name = "left".to_string();
        let mut xa = node(2, "Xform", "/root/a", vec![Some(1)]);
        xa.attribute = "Xform".to_string();
        let mut other = node(3, "Stage", "right", vec![]);
        other.name = "right".to_string();
        let mut xb = node(4, "Xform", "/root/b", vec![Some(3)]);
        xb.attribute = "Xform".to_string();
        let left = run(&graph(vec![a, xa])).unwrap().0;
        let right = run(&graph(vec![other, xb])).unwrap().0;
        // Merge through the nodes instead of hand made stages.
        let mut merge = node(5, "Merge", "", vec![Some(1), Some(3)]);
        merge.name = String::new();
        let combined = graph(vec![
            node(1, "Stage", "left", vec![]),
            node(2, "Xform", "/root/a", vec![Some(1)]),
            node(3, "Stage", "right", vec![]).clone(),
            node(4, "Xform", "/root/b", vec![Some(3)]),
            node(5, "Merge", "", vec![Some(2), Some(4)]),
        ]);
        let stage = run(&combined).unwrap().0;
        let composed = stage.compose();
        assert!(composed.contains_key("/root/a"));
        assert!(composed.contains_key("/root/b"));
        assert_eq!(stage.layers.len(), 2, "two layers, the first stronger");
        assert_eq!(left.root().name, "left");
        assert_eq!(right.root().name, "right");

        let mut pick = node(6, "Switch", "", vec![Some(2), Some(4)]);
        pick.values = vec![1.0];
        let picked = run(&graph(vec![
            node(1, "Stage", "left", vec![]),
            node(2, "Xform", "/root/a", vec![Some(1)]),
            node(3, "Stage", "right", vec![]),
            node(4, "Xform", "/root/b", vec![Some(3)]),
            pick,
        ]))
        .unwrap()
        .0;
        assert!(!picked.compose().contains_key("/root/a"));
        assert!(picked.compose().contains_key("/root/b"));
    }

    #[test]
    fn a_loop_and_an_unknown_node_are_reported() {
        let mut cyclic = graph(vec![
            node(1, "Transform", "/root", vec![Some(2)]),
            node(2, "Modify", "/root", vec![Some(1)]),
        ]);
        cyclic.output = Some(2);
        let error = run(&cyclic).unwrap_err();
        assert!(error.contains("loop"), "{error}");

        // A known node kind, but the file does not exist.
        let mut sublayer = node(2, "Sublayer", "", vec![Some(1)]);
        sublayer.path = "no/such/file.usda".to_string();
        let broken = graph(vec![node(1, "Stage", "root", vec![]), sublayer]);
        let error = run(&broken).unwrap_err();
        assert!(error.contains("cannot read"), "{error}");

        let mut unknown = scenario_text("Stage");
        unknown = unknown.replace("\"Stage\"", "\"Nope\"");
        let error = Graph::parse(&unknown).unwrap_err();
        assert!(error.contains("Nope"), "{error}");
    }

    fn scenario_text(kind: &str) -> String {
        let node = LopNode {
            id: 1,
            kind: kind.to_string(),
            name: "root".to_string(),
            path: String::new(),
            attribute: String::new(),
            value: String::new(),
            inputs: vec![],
            values: vec![],
        };
        Graph {
            nodes: vec![node],
            output: Some(1),
        }
        .to_text()
    }

    #[test]
    fn a_subnet_runs_its_own_graph_on_the_input_stage() {
        let inner = graph(vec![
            node(1, "Xform", "/root/inner", vec![]),
            node(2, "Transform", "/root/inner", vec![Some(1)]),
        ])
        .to_text();
        let mut stage_node = node(1, "Stage", "root", vec![]);
        stage_node.name = "root".to_string();
        let mut subnet = node(2, "Subnet", "", vec![Some(1)]);
        subnet.value = inner;
        let (stage, report) = run(&graph(vec![stage_node, subnet])).unwrap();
        assert!(stage.compose().contains_key("/root/inner"));
        assert!(report.flat_text.contains("def Xform \"inner\""));
        assert!(report.flat_text.contains("def Xform \"root\""));
    }
}
