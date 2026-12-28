//! Operator definitions built from the readable sections of an add-on.
//!
//! The DialogScript section gives the operator type name, label, input and
//! output labels and the parameter templates (type, default, range, menu,
//! tabs and groups). The Contents section, when it is a readable cpio
//! archive, gives the child network: input and output counts and which
//! top-level parameters are promoted from child nodes. Anything that cannot
//! be read is reported in `AddonOperator::issues`; nothing is dropped
//! silently.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::nodes::Value;

use super::container::{Container, OperatorSections, Section, is_handler_name};
use super::dialog;

/// The parameter kinds Stream draws from a template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParamKind {
    Float,
    Int,
    Toggle,
    Menu,
    String,
    Ramp,
    Vector,
    Other,
}

impl ParamKind {
    /// Short machine name for listings.
    pub fn key(self) -> &'static str {
        match self {
            ParamKind::Float => "float",
            ParamKind::Int => "int",
            ParamKind::Toggle => "toggle",
            ParamKind::Menu => "menu",
            ParamKind::String => "string",
            ParamKind::Ramp => "ramp",
            ParamKind::Vector => "vector",
            ParamKind::Other => "other",
        }
    }
}

/// One menu item: the token stored on the node and the label shown to the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MenuEntry {
    pub value: String,
    pub label: String,
}

/// A Python callback attached to one parameter (`parmtag script_callback`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParamCallback {
    pub script: String,
    pub language: String,
}

/// One parameter template of an add-on operator.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddonParam {
    /// Machine name, for example `wheel_diameter_in`.
    pub name: String,
    /// Inspector label, for example `Bead-seat diameter (in)`.
    pub label: String,
    /// The kind of control Stream draws.
    pub kind: ParamKind,
    /// The raw DialogScript type, for example `float`, `ordinal` or `ramp_flt`.
    pub houdini_type: String,
    pub default: Value,
    pub min: Option<f64>,
    pub max: Option<f64>,
    #[serde(default)]
    pub hard_min: bool,
    #[serde(default)]
    pub hard_max: bool,
    #[serde(default)]
    pub menu: Vec<MenuEntry>,
    /// A dynamic menu script such as `opmenu -l attribpromote1 inname`; its
    /// items are not resolved.
    #[serde(default)]
    pub menu_script: Option<String>,
    /// True when the asset's Contents reference this parameter from a child
    /// node, for example `ch("../gain")`.
    #[serde(default)]
    pub promoted: bool,
    /// Top-level tab label (`""` for the main page).
    #[serde(default)]
    pub tab: String,
    /// Nested folder labels, from the outside in.
    #[serde(default)]
    pub group: Vec<String>,
    /// Vector component count (3 for a Houdini vector).
    #[serde(default)]
    pub components: usize,
    #[serde(default)]
    pub callback: Option<ParamCallback>,
    /// Notes about this parameter that could not be read.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// One row of a tab: a parameter or a folder of rows. Row order is the
/// DialogScript order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AddonRow {
    Param(usize),
    Folder {
        name: String,
        label: String,
        /// `groupcollapsible` folders start closed; other folders stay open.
        collapsible: bool,
        /// `groupradio` folders act as a radio group in Houdini.
        radio: bool,
        rows: Vec<AddonRow>,
        #[serde(default)]
        notes: Vec<String>,
    },
}

/// One top-level tab of the parameter dialog.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddonTab {
    pub name: String,
    pub label: String,
    pub rows: Vec<AddonRow>,
}

/// One event handler section found in the asset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandlerSection {
    /// Section name, for example `OnCreated` or `OnInputChanged`.
    pub name: String,
    pub source: String,
    /// `python` or `hscript`; HScript handlers are reported and not run.
    pub language: String,
}

/// What Stream could read of the asset's `Contents` section.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ContentsStatus {
    /// A cpio archive with the child network was read.
    Readable,
    /// Binary or unknown `Contents` payload, with its leading tag (`HouLC`).
    Binary(String),
    /// No `Contents` or `Contents.gz` section exists.
    Missing,
    /// The section exists but could not be read.
    Unreadable(String),
}

impl ContentsStatus {
    pub fn readable(&self) -> bool {
        matches!(self, ContentsStatus::Readable)
    }

    pub fn label(&self) -> String {
        match self {
            ContentsStatus::Readable => "readable cpio".to_string(),
            ContentsStatus::Binary(tag) => format!("binary ({tag}), not read"),
            ContentsStatus::Missing => "missing".to_string(),
            ContentsStatus::Unreadable(reason) => format!("unreadable ({reason})"),
        }
    }
}

/// One operator definition read from an add-on asset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddonOperator {
    /// Operator type name, for example `alaabelghith::wheel_builder::1.2`.
    pub type_name: String,
    /// DialogScript `script` name.
    #[serde(default)]
    pub script_name: String,
    /// Display label, for example `Wheel Builder`.
    pub label: String,
    /// Operator family from the asset path or Contents, for example `Sop`.
    #[serde(default)]
    pub category: String,
    /// Input connector labels in slot order.
    #[serde(default)]
    pub inputs: Vec<String>,
    /// Output connector labels in order.
    #[serde(default)]
    pub outputs: Vec<String>,
    /// Parameter templates in DialogScript order.
    #[serde(default)]
    pub params: Vec<AddonParam>,
    /// Tabs and groups that arrange the parameters.
    #[serde(default)]
    pub tabs: Vec<AddonTab>,
    pub contents: ContentsStatus,
    /// Child nodes found inside a readable Contents network.
    #[serde(default)]
    pub child_nodes: usize,
    /// Names of the promoted parameters.
    #[serde(default)]
    pub promoted: Vec<String>,
    /// Source of the `PythonModule` section, when present and readable.
    #[serde(default)]
    pub module: Option<String>,
    /// Every event handler section found, in section order.
    #[serde(default)]
    pub handlers: Vec<HandlerSection>,
    /// Everything that could not be read, with the section or parameter name.
    #[serde(default)]
    pub issues: Vec<String>,
}

/// Snapshot of an installed add-on operator stored on a scene node, so a
/// saved scene reloads and runs without the installed asset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddonNode {
    /// Id of the installed asset this node came from.
    pub asset_id: String,
    /// Original file name of the asset, for the parameter pane.
    pub asset_name: String,
    /// Operator definition snapshot.
    pub operator: AddonOperator,
}

impl AddonNode {
    pub fn type_name(&self) -> &str {
        &self.operator.type_name
    }

    pub fn label(&self) -> &str {
        &self.operator.label
    }

    pub fn params(&self) -> &[AddonParam] {
        &self.operator.params
    }

    pub fn tabs(&self) -> &[AddonTab] {
        &self.operator.tabs
    }

    /// How many input connectors the node shows.
    pub fn input_count(&self) -> usize {
        self.operator.inputs.len().max(1)
    }

    /// Names of the promoted parameters, in template order.
    pub fn promoted(&self) -> Vec<&str> {
        self.operator
            .params
            .iter()
            .filter(|param| param.promoted)
            .map(|param| param.name.as_str())
            .collect()
    }
}

impl AddonOperator {
    /// True when the operator has at least one parameter template.
    pub fn has_params(&self) -> bool {
        !self.params.is_empty()
    }

    /// The callback script of the first parameter with a Python callback.
    pub fn python_callback(&self, name: &str) -> Option<&ParamCallback> {
        self.params.iter().find_map(|param| {
            if param.name == name {
                param
                    .callback
                    .as_ref()
                    .filter(|callback| callback.language.eq_ignore_ascii_case("python"))
            } else {
                None
            }
        })
    }
}

/// Build operator definitions from a read container.
pub fn operators_from_container(container: &Container, fallback_name: &str) -> Vec<AddonOperator> {
    let mut operators: Vec<AddonOperator> = container
        .operators
        .iter()
        .map(|archive| build_operator(archive, &container.issues))
        .collect();
    if operators.is_empty() {
        // A plain container with section files at the top level: treat the
        // readable sections as one operator when they look like an operator.
        let sections: Vec<Section> = container
            .sections
            .iter()
            .filter(|section| {
                section.name != "INDEX_SECTION" && section.name != "houdini.hdalibrary"
            })
            .cloned()
            .collect();
        let looks_like_operator = sections.iter().any(|section| {
            matches!(
                section.name.as_str(),
                "DialogScript" | "Contents" | "Contents.gz" | "PythonModule"
            )
        });
        if looks_like_operator {
            let archive = OperatorSections {
                name: fallback_name.to_string(),
                format: container.format,
                sections,
                issues: Vec::new(),
            };
            operators.push(build_operator(&archive, &container.issues));
        }
    }
    operators
}

/// Build one operator from its sections.
pub fn build_operator(archive: &OperatorSections, _container_issues: &[String]) -> AddonOperator {
    let mut issues: Vec<String> = Vec::new();
    for section in &archive.sections {
        if let Some(issue) = section.issue()
            && !issues.contains(&issue)
        {
            issues.push(issue);
        }
    }

    let contents = read_contents(&archive.sections);
    for issue in &contents.issues {
        if !issues.contains(issue) {
            issues.push(issue.clone());
        }
    }

    let (dialog, dialog_issues) = dialog::parse(&archive.sections);
    for issue in dialog_issues {
        if !issues.contains(&issue) {
            issues.push(issue);
        }
    }

    let short_name = archive
        .name
        .rsplit('/')
        .next()
        .unwrap_or(&archive.name)
        .to_string();
    let mut params = dialog.params;
    let mut tabs = dialog.tabs;
    let promoted_set: BTreeSet<&str> = contents.promoted.iter().map(String::as_str).collect();
    let mut promoted = Vec::new();
    for param in &mut params {
        if promoted_set.contains(param.name.as_str()) {
            param.promoted = true;
            promoted.push(param.name.clone());
        }
        for note in &param.notes {
            let issue = format!("parameter '{}': {note}", param.name);
            if !issues.contains(&issue) {
                issues.push(issue);
            }
        }
    }
    ensure_tabs(&mut tabs, &params);
    for tab in &tabs {
        collect_folder_notes(tab, &mut issues);
    }

    let type_name = [
        dialog.type_name.as_str(),
        contents.type_name.as_deref().unwrap_or(""),
        short_name.as_str(),
    ]
    .into_iter()
    .find(|name| !name.trim().is_empty())
    .unwrap_or("operator")
    .to_string();
    let label = if dialog.label.trim().is_empty() {
        type_name.clone()
    } else {
        dialog.label.clone()
    };
    let category = contents
        .node_type
        .clone()
        .filter(|category| !category.trim().is_empty())
        .or_else(|| category_from_name(&archive.name))
        .unwrap_or_else(|| "Sop".to_string());

    let inputs = input_labels(&dialog.input_labels, contents.inputs);
    let outputs = output_labels(&dialog.output_labels, contents.outputs);

    // Python sections and handler language flags.
    let extra_options = archive
        .sections
        .iter()
        .find(|section| section.name == "ExtraFileOptions")
        .map(|section| section.data.clone())
        .unwrap_or_default();
    let mut module = None;
    let mut handlers = Vec::new();
    for section in &archive.sections {
        if section.name == "PythonModule" {
            match section.text() {
                Some(source) => module = Some(source),
                None if section.error.is_none() => issues.push(format!(
                    "section {:?}: PythonModule is not UTF-8 text and was not read",
                    section.path
                )),
                None => {}
            }
        } else if is_handler_name(&section.name) {
            let language = match extra_file_is_python(&extra_options, &section.name) {
                Some(false) => "hscript",
                _ => "python",
            };
            match section.text() {
                Some(source) => {
                    if language != "python" {
                        issues.push(format!(
                            "handler '{}' is not Python (ExtraFileOptions marks it as another language); it will not run",
                            section.name
                        ));
                    }
                    handlers.push(HandlerSection {
                        name: section.name.clone(),
                        source,
                        language: language.to_string(),
                    });
                }
                None if section.error.is_none() => issues.push(format!(
                    "section {:?}: handler is not UTF-8 text and was not read",
                    section.path
                )),
                None => {}
            }
        } else if !is_known_extra_section(&section.name)
            && section.error.is_none()
            && looks_like_python(&section.data)
        {
            issues.push(format!(
                "extra file '{}' looks like Python code but is not a known handler section; it was not read",
                section.name
            ));
        }
    }

    AddonOperator {
        type_name,
        script_name: dialog.script_name,
        label,
        category,
        inputs,
        outputs,
        params,
        tabs,
        contents: contents.status,
        child_nodes: contents.child_nodes,
        promoted,
        module,
        handlers,
        issues,
    }
}

fn is_known_extra_section(name: &str) -> bool {
    matches!(
        name,
        "DialogScript"
            | "Contents"
            | "Contents.gz"
            | "CreateScript"
            | "PythonModule"
            | "Help"
            | "Tools.shelf"
            | "IconSVG"
            | "IconImage"
            | "InternalFileOptions"
            | "ExtraFileOptions"
            | "TypePropertiesOptions"
            | "Version"
            | "Sections.list"
            | "INDEX_SECTION"
            | "houdini.hdalibrary"
    )
}

fn looks_like_python(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    text.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("def ") || line.starts_with("import ") || line.starts_with("from ")
    })
}

/// Make sure every parameter appears in exactly one tab row and every tab
/// exists, even when the DialogScript omitted its groups.
fn ensure_tabs(tabs: &mut Vec<AddonTab>, params: &[AddonParam]) {
    if tabs.is_empty() {
        tabs.push(AddonTab {
            name: String::new(),
            label: String::new(),
            rows: params
                .iter()
                .enumerate()
                .map(|(index, _)| AddonRow::Param(index))
                .collect(),
        });
    }
}

fn collect_folder_notes(tab: &AddonTab, issues: &mut Vec<String>) {
    fn walk(rows: &[AddonRow], issues: &mut Vec<String>) {
        for row in rows {
            if let AddonRow::Folder { notes, rows, .. } = row {
                for note in notes {
                    if !issues.contains(note) {
                        issues.push(note.clone());
                    }
                }
                walk(rows, issues);
            }
        }
    }
    walk(&tab.rows, issues);
}

/// `Sop/lgCarve` → `Sop`; `alaabelghith::Sop/wheel_builder::1.2` → `Sop`.
fn category_from_name(name: &str) -> Option<String> {
    let (prefix, _) = name.rsplit_once('/')?;
    let prefix = prefix.rsplit("::").next().unwrap_or(prefix);
    let prefix = prefix.trim();
    if prefix.is_empty() {
        None
    } else {
        Some(prefix.to_string())
    }
}

fn is_generic_input(label: &str) -> bool {
    label.starts_with("Sub-Network Input #")
}

fn input_labels(dialog: &[(usize, String)], count: Option<usize>) -> Vec<String> {
    let label_for = |slot: usize| -> String {
        dialog
            .iter()
            .find(|(index, _)| *index == slot)
            .map(|(_, label)| label.clone())
            .filter(|label| !is_generic_input(label))
            .unwrap_or_else(|| format!("Input {slot}"))
    };
    match count {
        Some(count) => (1..=count).map(label_for).collect(),
        None => {
            let named: Vec<String> = dialog
                .iter()
                .filter(|(_, label)| !is_generic_input(label))
                .map(|(_, label)| label.clone())
                .collect();
            if named.is_empty() {
                vec!["Input 1".to_string()]
            } else {
                named
            }
        }
    }
}

fn output_labels(dialog: &[(usize, String)], count: Option<usize>) -> Vec<String> {
    let label_for = |slot: usize| -> String {
        dialog
            .iter()
            .find(|(index, _)| *index == slot)
            .map(|(_, label)| label.clone())
            .filter(|label| !label.trim().is_empty())
            .unwrap_or_else(|| format!("Output {slot}"))
    };
    match count {
        Some(count) => (1..=count).map(label_for).collect(),
        None => {
            let named: Vec<String> = dialog
                .iter()
                .map(|(_, label)| label.trim().to_string())
                .filter(|label| !label.is_empty())
                .collect();
            if named.is_empty() {
                vec!["Output 1".to_string()]
            } else {
                named
            }
        }
    }
}

/// True when `ExtraFileOptions` holds `<section>/IsPython` with value 0.
fn extra_file_is_python(options: &[u8], section: &str) -> Option<bool> {
    let needle = format!("{section}/IsPython");
    let needle = needle.as_bytes();
    let position = options
        .windows(needle.len())
        .position(|window| window == needle)?;
    let after = position + needle.len();
    // key, u32 type, then the value. Type 1 is a bool stored as u32.
    let kind = options.get(after..after + 4)?;
    let value = options.get(after + 4..after + 8)?;
    let kind = u32::from_be_bytes(kind.try_into().ok()?);
    let value = u32::from_be_bytes(value.try_into().ok()?);
    if kind <= 0x20 && value <= 1 {
        Some(value != 0)
    } else {
        None
    }
}

// ---- Contents analysis ------------------------------------------------------

struct ContentsInfo {
    status: ContentsStatus,
    type_name: Option<String>,
    node_type: Option<String>,
    inputs: Option<usize>,
    outputs: Option<usize>,
    child_nodes: usize,
    promoted: Vec<String>,
    issues: Vec<String>,
}

fn binary_tag(bytes: &[u8]) -> String {
    let tag: String = bytes
        .iter()
        .take(5)
        .map(|&byte| {
            if byte.is_ascii_graphic() {
                byte as char
            } else {
                '.'
            }
        })
        .collect();
    if tag.chars().all(|ch| ch == '.') {
        "unknown bytes".to_string()
    } else {
        tag.trim_matches('.').to_string()
    }
}

fn read_contents(sections: &[Section]) -> ContentsInfo {
    let mut issues = Vec::new();
    let mut info = ContentsInfo {
        status: ContentsStatus::Missing,
        type_name: None,
        node_type: None,
        inputs: None,
        outputs: None,
        child_nodes: 0,
        promoted: Vec::new(),
        issues: Vec::new(),
    };
    let Some(section) = sections
        .iter()
        .find(|section| matches!(section.name.as_str(), "Contents" | "Contents.gz"))
    else {
        issues.push(
            "Contents section is missing; the child network, input/output wiring and promoted parameters were not read"
                .to_string(),
        );
        info.issues = issues;
        return info;
    };
    let unreadable = |reason: String, issues: &mut Vec<String>| {
        issues.push(format!(
            "Contents: {reason}; the child network, input/output wiring and promoted parameters were not read"
        ));
    };
    if let Some(reason) = &section.error {
        info.status = ContentsStatus::Unreadable(reason.clone());
        unreadable(reason.clone(), &mut issues);
        info.issues = issues;
        return info;
    }
    let data = &section.data;

    // `Contents.gz` inflates to a four-byte little-endian length followed by
    // a cpio archive. Some assets store the cpio archive directly.
    let mut body: Vec<u8> = if data.starts_with(b"070707")
        || data.starts_with(b"070701")
        || data.starts_with(b"070702")
    {
        data.clone()
    } else if data.len() > 4 {
        let declared = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
        let available = data.len() - 4;
        let length = if declared <= available {
            declared
        } else {
            available
        };
        data[4..4 + length].to_vec()
    } else {
        data.clone()
    };
    if body.len() >= 2 && body[0] == 0x1f && body[1] == 0x8b {
        match crate::bgeo::gzip_decompress(&body, 256 * 1024 * 1024) {
            Ok(inflated) => body = inflated,
            Err(error) => {
                let reason = format!("the inner gzip stream could not be decompressed: {error}");
                info.status = ContentsStatus::Unreadable(reason.clone());
                unreadable(reason, &mut issues);
                info.issues = issues;
                return info;
            }
        }
    }
    let is_cpio =
        body.starts_with(b"070707") || body.starts_with(b"070701") || body.starts_with(b"070702");
    if !is_cpio {
        let tag = binary_tag(&body);
        info.status = ContentsStatus::Binary(tag.clone());
        unreadable(format!("binary contents ({tag})"), &mut issues);
        info.issues = issues;
        return info;
    }
    let entries = match super::container::cpio_entries("Contents", &body) {
        Ok(entries) => entries,
        Err(error) => {
            let reason = error.message.clone();
            info.status = ContentsStatus::Unreadable(reason.clone());
            unreadable(reason, &mut issues);
            info.issues = issues;
            return info;
        }
    };

    info.status = ContentsStatus::Readable;
    // The root node prefix is usually `hdaroot` but some assets name it after
    // the node itself, for example `cache_corals.init` / `cache_corals.def`.
    let root = entries
        .iter()
        .find_map(|(name, _)| name.strip_suffix(".init"))
        .filter(|stem| !stem.is_empty() && !stem.contains('/'))
        .unwrap_or("hdaroot")
        .to_string();
    let root_init = format!("{root}.init");
    let root_def = format!("{root}.def");
    let child_prefix = format!("{root}/");
    let mut child_names: BTreeSet<String> = BTreeSet::new();
    let mut promoted: BTreeSet<String> = BTreeSet::new();
    let mut saw_def = false;
    for (name, payload) in &entries {
        if *name == root_init {
            let text = String::from_utf8_lossy(payload);
            for line in text.lines() {
                let line = line.trim();
                if let Some(value) = line.strip_prefix("type") {
                    let value = value.trim_start().strip_prefix('=').map(str::trim);
                    if let Some(value) = value.filter(|value| !value.is_empty()) {
                        info.type_name = Some(value.to_string());
                    }
                }
            }
        } else if name == "node_type" {
            let text = String::from_utf8_lossy(payload).trim().to_string();
            if !text.is_empty() {
                info.node_type = Some(text);
            }
        } else if *name == root_def {
            saw_def = true;
            let text = String::from_utf8_lossy(payload);
            info.inputs = count_named_block(&text, "inputsNamed3");
            info.outputs = count_named_block(&text, "outputsNamed3");
        } else if let Some(rest) = name.strip_prefix(&child_prefix) {
            if let Some((stem, suffix)) = rest.rsplit_once('.')
                && matches!(suffix, "parm" | "chn" | "init" | "def")
                && !stem.contains("postit")
            {
                child_names.insert(stem.to_string());
            }
            if name.ends_with(".chn") || name.ends_with(".parm") {
                let text = String::from_utf8_lossy(payload);
                promoted.extend(channel_references(&text));
            }
        }
    }
    if !saw_def {
        issues.push(format!(
            "Contents has no {root}.def; the input and output wiring was not read (one input and one output are assumed)"
        ));
    }
    info.child_nodes = child_names.len();
    info.promoted = promoted.into_iter().collect();
    info.issues = issues;
    info
}

/// Count the entries of an `inputsNamed3 { ... }` style block in `hdaroot.def`.
fn count_named_block(text: &str, key: &str) -> Option<usize> {
    let start = text.find(key)?;
    let rest = &text[start + key.len()..];
    let open = rest.find('{')?;
    let close = rest[open + 1..].find('}')?;
    let block = &rest[open + 1..open + 1 + close];
    let mut count = 0usize;
    for line in block.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(2, |ch: char| ch.is_whitespace());
        let first = parts.next().unwrap_or("");
        if first.chars().all(|ch| ch.is_ascii_digit()) && parts.next().is_some() {
            count += 1;
        }
    }
    Some(count)
}

/// Parameter names referenced from a child expression such as
/// `ch("../gain")` (the saved text often escapes the quotes as `ch(\"../gain\")`).
fn channel_references(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0usize;
    while index + 3 < bytes.len() {
        if &bytes[index..index + 2] == b"ch"
            && (index == 0
                || !(bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_'))
        {
            let mut cursor = index + 2;
            if cursor < bytes.len() && bytes[cursor].is_ascii_alphabetic() {
                cursor += 1;
            }
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if bytes.get(cursor) == Some(&b'(') {
                cursor += 1;
                while cursor < bytes.len()
                    && (bytes[cursor].is_ascii_whitespace() || bytes[cursor] == b'\\')
                {
                    cursor += 1;
                }
                if bytes.get(cursor) == Some(&b'"') {
                    cursor += 1;
                    let start = cursor;
                    while cursor < bytes.len() && bytes[cursor] != b'"' && bytes[cursor] != b'\\' {
                        cursor += 1;
                    }
                    let path = &text[start..cursor];
                    if path.starts_with("../") {
                        let name = path.rsplit('/').next().unwrap_or(path);
                        if !name.is_empty() {
                            out.push(name.to_string());
                        }
                    }
                }
            }
        }
        index += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::fixture;
    use glam::Vec3;

    fn fixture_sections() -> Vec<Section> {
        let contents = fixture::contents_gz(&[
            ("node_type", b"Sop\n"),
            ("hdaroot.init", b"type = fixture::sop::1.0\nmatchesdef = 0\n"),
            (
                "hdaroot.def",
                b"sopflags sopflags = \noutputsNamed3\n{\n0 \"output1\"\n}\ninputsNamed3\n{\n0 \tnull1 0 1 \"input1\"\n}\n",
            ),
            (
                "hdaroot/child.chn",
                b"channel width {\n  segment { length = 0 value = 1 2.5 expr = ch(\\\"../width\\\") }\n}\nchannel gain {\n  segment { length = 0 value = 1 1 expr = ch(\\\"../gain\\\") }\n}\n",
            ),
            ("hdaroot/child.parm", b"{\nversion 0.8\ngroup\t[ 0 locks=0 ]\t( \"\" )\n}\n"),
        ]);
        let dialog_script = fixture::sample_dialog();
        let inner = fixture::indx(&[
            ("DialogScript", dialog_script.as_bytes()),
            ("Contents.gz", &contents),
            ("PythonModule", b"def helper():\n    return 1\n"),
            (
                "OnCreated",
                b"kwargs['node'].setColor(hou.Color((0.2, 0.4, 0.6)))\n",
            ),
            ("OnInputChanged", b"pass\n"),
            ("Help", b"Fixture help.\n"),
        ]);
        let outer = fixture::indx(&[("Sop/fixture_op", &inner)]);
        let container = super::super::container::read(&outer).expect("fixture reads");
        container.operators[0].sections.clone()
    }

    #[test]
    fn a_fixture_hda_yields_operator_definition_and_parameter_templates() {
        let sections = fixture_sections();
        let archive = OperatorSections {
            name: "Sop/fixture_op".to_string(),
            format: super::super::container::ContainerFormat::Indx,
            sections,
            issues: Vec::new(),
        };
        let op = build_operator(&archive, &[]);
        assert_eq!(op.type_name, "fixture::sop::1.0");
        assert_eq!(op.label, "Fixture Operator");
        assert_eq!(op.category, "Sop");
        assert_eq!(op.inputs, vec!["Geometry Input"]);
        assert_eq!(op.outputs, vec!["Geometry Output"]);
        assert_eq!(op.child_nodes, 1);
        assert_eq!(op.contents, ContentsStatus::Readable);
        assert_eq!(op.module.as_deref(), Some("def helper():\n    return 1\n"));
        assert_eq!(op.handlers.len(), 2);
        assert_eq!(op.handlers[0].name, "OnCreated");

        let by_name = |name: &str| -> &AddonParam {
            op.params
                .iter()
                .find(|param| param.name == name)
                .unwrap_or_else(|| panic!("missing param {name}"))
        };

        // float with default and range
        let width = by_name("width");
        assert_eq!(width.label, "Width");
        assert_eq!(width.kind, ParamKind::Float);
        assert_eq!(width.default, Value::Float(2.5));
        assert_eq!((width.min, width.max), (Some(0.5), Some(10.0)));
        assert!(!width.hard_min && !width.hard_max);
        assert!(width.promoted, "width is referenced by ch(\"../width\")");

        // int with hard bounds and default
        let count = by_name("count");
        assert_eq!(count.kind, ParamKind::Int);
        assert_eq!(count.default, Value::Int(4));
        assert_eq!((count.min, count.max), (Some(0.0), Some(16.0)));
        assert!(count.hard_min && count.hard_max);

        // toggle with "on" default
        let enabled = by_name("enabled");
        assert_eq!(enabled.kind, ParamKind::Toggle);
        assert_eq!(enabled.default, Value::Bool(true));

        // menu with tokens, labels and default token index
        let mode = by_name("mode");
        assert_eq!(mode.kind, ParamKind::Menu);
        assert_eq!(mode.houdini_type, "ordinal");
        assert_eq!(mode.default, Value::Enum(1));
        assert_eq!(
            mode.menu,
            vec![
                MenuEntry {
                    value: "fast".to_string(),
                    label: "Fast".to_string()
                },
                MenuEntry {
                    value: "accurate".to_string(),
                    label: "Accurate".to_string()
                },
                MenuEntry {
                    value: "custom".to_string(),
                    label: "Custom".to_string()
                },
            ]
        );

        // integer with a menu is a menu too
        let quality = by_name("quality");
        assert_eq!(quality.kind, ParamKind::Menu);
        assert_eq!(quality.default, Value::Enum(0));
        assert_eq!(quality.menu.len(), 2);

        // string
        let prefix = by_name("prefix");
        assert_eq!(prefix.kind, ParamKind::String);
        assert_eq!(prefix.default, Value::Text("noise".to_string()));

        // vector
        let offset = by_name("offset");
        assert_eq!(offset.kind, ParamKind::Vector);
        assert_eq!(offset.components, 3);
        assert_eq!(offset.default, Value::Vec3(Vec3::new(0.0, 1.0, 0.5)));
        assert_eq!((offset.min, offset.max), (Some(-2.0), Some(2.0)));

        // ramp
        let ramp = by_name("profile");
        assert_eq!(ramp.kind, ParamKind::Ramp);
        assert_eq!(ramp.houdini_type, "ramp_flt");
        assert_eq!(ramp.default, Value::Text("0 0 1 1".to_string()));

        // parameter order follows the DialogScript and tabs and groups are kept
        let names: Vec<&str> = op.params.iter().map(|param| param.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "width",
                "count",
                "enabled",
                "mode",
                "quality",
                "prefix",
                "offset",
                "profile",
                "notes",
                "direction",
                "amount",
                "gain",
                "legacy"
            ]
        );
        assert_eq!(op.tabs.len(), 2);
        assert_eq!(op.tabs[0].label, "Main");
        assert_eq!(op.tabs[1].name, "shape_tab");
        assert_eq!(op.tabs[1].label, "Shape");
        // "amount" and "gain" are in a collapsible folder under Shape.
        let shape = &op.tabs[1];
        assert!(matches!(&shape.rows[0], AddonRow::Param(_)));
        match &shape.rows[1] {
            AddonRow::Folder {
                name,
                label,
                collapsible,
                radio,
                rows,
                ..
            } => {
                assert_eq!(name, "extra");
                assert_eq!(label, "Extra");
                assert!(*collapsible);
                assert!(!*radio);
                assert_eq!(rows.len(), 2);
            }
            other => panic!("expected folder, got {other:?}"),
        }
        assert_eq!(op.params[0].tab, "Main");
        assert_eq!(by_name("amount").tab, "Shape");
        assert_eq!(by_name("amount").group, vec!["Extra".to_string()]);

        // callbacks and dynamic menus
        let gain = by_name("gain");
        assert_eq!(
            gain.callback,
            Some(ParamCallback {
                script: "kwargs['node'].hdaModule().on_gain_changed(kwargs)".to_string(),
                language: "python".to_string(),
            })
        );
        let direction = by_name("direction");
        assert!(direction.menu.is_empty());
        assert_eq!(
            direction.menu_script.as_deref(),
            Some("opmenu -l direction")
        );
        assert!(
            direction
                .notes
                .iter()
                .any(|note| note.contains("dynamic menu"))
        );
        assert!(op.promoted.contains(&"width".to_string()));
        assert!(!op.promoted.contains(&"notes".to_string()));
        // unreadable / unsupported items are reported
        assert!(
            op.issues
                .iter()
                .any(|issue| issue.contains("direction") && issue.contains("dynamic menu")),
            "{:?}",
            op.issues
        );
        assert!(
            op.issues.iter().any(|issue| issue.contains("legacy")),
            "{:?}",
            op.issues
        );
    }

    #[test]
    fn binary_contents_is_reported_and_dialog_parameters_still_load() {
        let dialog_script = "{\n name bin_op\n label \"Binary Op\"\n parm {\n name \"size\"\n label \"Size\"\n type float\n default { \"3\" }\n range { 1 10 }\n }\n}\n";
        let inner = fixture::indx(&[
            ("DialogScript", dialog_script.as_bytes()),
            (
                "Contents.gz",
                &fixture::gzip(b"\x20\x00\x00\x00HouLC\x1a1033"),
            ),
        ]);
        let outer = fixture::indx(&[("Sop/bin_op", &inner)]);
        let container = super::super::container::read(&outer).expect("reads");
        let op = build_operator(&container.operators[0], &[]);
        assert_eq!(op.type_name, "bin_op");
        assert_eq!(op.params.len(), 1);
        assert_eq!(op.params[0].default, Value::Float(3.0));
        assert!(matches!(op.contents, ContentsStatus::Binary(ref tag) if tag == "HouLC"));
        assert!(
            op.issues
                .iter()
                .any(|issue| issue.contains("binary contents (HouLC)")),
            "{:?}",
            op.issues
        );
        // wiring was not read, so a single input is assumed and reported
        assert_eq!(op.inputs, vec!["Input 1"]);
        assert!(op.promoted.is_empty());
    }

    #[test]
    fn a_missing_or_unknown_dialog_item_is_reported_not_dropped() {
        let dialog_script = "{\n name odd_op\n label \"Odd\"\n widget \"mystery\"\n parm {\n name \"thing\"\n label \"Thing\"\n type slider\n default { \"1\" }\n }\n}\n";
        let inner = fixture::indx(&[("DialogScript", dialog_script.as_bytes())]);
        let outer = fixture::indx(&[("Sop/odd_op", &inner)]);
        let container = super::super::container::read(&outer).expect("reads");
        let op = build_operator(&container.operators[0], &[]);
        assert_eq!(op.params.len(), 1);
        assert_eq!(op.params[0].kind, ParamKind::Other);
        assert_eq!(op.params[0].houdini_type, "slider");
        assert!(op.contents == ContentsStatus::Missing);
        assert!(
            op.issues.iter().any(|issue| issue.contains("'widget'")),
            "{:?}",
            op.issues
        );
        assert!(
            op.issues
                .iter()
                .any(|issue| issue.contains("unknown parameter type 'slider'")),
            "{:?}",
            op.issues
        );
        assert!(
            op.issues
                .iter()
                .any(|issue| issue.contains("Contents section is missing")),
            "{:?}",
            op.issues
        );
    }

    #[test]
    fn contents_with_a_named_root_prefix_reads_wiring_and_promotion() {
        let contents = fixture::contents_gz(&[
            ("node_type", b"Sop\n"),
            ("cache.init", b"type = fd_cache\n"),
            (
                "cache.def",
                b"outputsNamed3\n{\n0 \"output1\"\n}\ninputsNamed3\n{\n0 \tnull1 0 1 \"input1\"\n}\n",
            ),
            (
                "cache/child.chn",
                b"channel f {\n  segment { length = 0 value = 1 2 expr = ch(\\\"../limit\\\") }\n}\n",
            ),
            ("cache/child.postitinit", b"postit"),
        ]);
        let dialog_script = "{\n name fd_cache\n label \"FD Cache\"\n parm {\n name \"limit\"\n label \"Limit\"\n type integer\n default { \"5\" }\n }\n}\n";
        let inner = fixture::indx(&[
            ("DialogScript", dialog_script.as_bytes()),
            ("Contents.gz", &contents),
        ]);
        let outer = fixture::indx(&[("Sop/fd_cache", &inner)]);
        let container = super::super::container::read(&outer).expect("reads");
        let op = build_operator(&container.operators[0], &[]);
        assert_eq!(op.child_nodes, 1, "postit entries are not child nodes");
        assert_eq!(op.inputs, vec!["Input 1"]);
        assert_eq!(op.outputs, vec!["Output 1"]);
        assert_eq!(op.promoted, vec!["limit".to_string()]);
        assert!(op.params[0].promoted);
        assert!(
            !op.issues.iter().any(|issue| issue.contains(".def")),
            "{:?}",
            op.issues
        );
    }

    #[test]
    fn channel_references_are_extracted_from_saved_expressions() {
        let refs = channel_references(
            "expr = ch(\\\"../gain\\\") expr2 = chf(\"../../depth\") local = ch(\"other\")",
        );
        assert_eq!(refs, vec!["gain".to_string(), "depth".to_string()]);
    }
}
