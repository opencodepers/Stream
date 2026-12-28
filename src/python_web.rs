//! Browser stand-in for the embedded CPython module.
//!
//! The browser build has no CPython. The API matches `python.rs` so the graph
//! and UI code stay the same, and every Python call reports the same
//! "not available" error that a desktop build gives when Python cannot start.

use crate::geometry::Geometry;

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum ParamValue {
    Float(f64),
    Int(i64),
    Bool(bool),
    Text(String),
    Vec3([f32; 3]),
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct NodeSnapshot {
    pub name: String,
    pub path: String,
    pub kind: String,
    pub type_name: String,
    pub params: Vec<(String, ParamValue)>,
    pub inputs: Vec<String>,
    pub slots: Vec<Option<String>>,
    pub outputs: Vec<String>,
    pub display: bool,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum SceneOp {
    Create {
        parent: String,
        kind: String,
        name: String,
        pos: [f32; 2],
    },
    Destroy {
        path: String,
    },
    SetInput {
        dest: String,
        index: usize,
        source: Option<String>,
    },
    Move {
        path: String,
        parent: String,
        name: String,
    },
    Display {
        path: String,
        value: bool,
    },
    SetColor {
        path: String,
        color: [f32; 3],
    },
    SetBundle {
        name: String,
        pattern: String,
        nodes: Vec<String>,
    },
    DestroyBundle {
        name: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code)]
pub struct BundleSnapshot {
    pub name: String,
    pub pattern: String,
    pub nodes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code)]
pub struct ChopChannelSnapshot {
    pub name: String,
    pub samples: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code)]
pub struct ChopExportSnapshot {
    pub target: String,
    pub channel: String,
}

#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code)]
pub struct ChopSnapshot {
    pub path: String,
    pub name: String,
    pub settings_name: String,
    pub rate: f32,
    pub fps: f32,
    pub start: f32,
    pub end: f32,
    pub channels: Vec<ChopChannelSnapshot>,
    pub exports: Vec<ChopExportSnapshot>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Context {
    pub pwd: String,
    pub nodes: Vec<NodeSnapshot>,
    pub bundles: Vec<BundleSnapshot>,
    pub chops: Vec<ChopSnapshot>,
    pub frame: f32,
    pub start: f32,
    pub end: f32,
}

impl Context {
    pub fn empty() -> Self {
        Self {
            pwd: "/obj/python1".to_string(),
            nodes: Vec::new(),
            bundles: Vec::new(),
            chops: Vec::new(),
            frame: 1.0,
            start: 1.0,
            end: 120.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct ScriptChanges {
    pub params: Vec<(String, String, ParamValue)>,
    pub frame: Option<f32>,
    pub ops: Vec<SceneOp>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ScriptRun {
    pub result: Result<(), String>,
    pub changes: ScriptChanges,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct StartupWarning {
    pub summary: String,
    pub traceback: String,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct StartupOutcome {
    pub warnings: Vec<StartupWarning>,
    pub changes: ScriptChanges,
    pub ran: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum StartupKind {
    PythonRc,
    Ready,
    UiReady,
}

impl StartupKind {
    pub fn script_name(self) -> &'static str {
        match self {
            StartupKind::PythonRc => "pythonrc.py",
            StartupKind::Ready => "ready.py",
            StartupKind::UiReady => "uiready.py",
        }
    }
}

pub fn init() {}

pub fn startup_scripts_enabled() -> bool {
    false
}

pub fn set_startup_scripts_enabled(_enabled: bool) {}

pub fn take_startup_warnings() -> Vec<StartupWarning> {
    Vec::new()
}

pub fn find_startup_script(_kind: StartupKind) -> Option<std::path::PathBuf> {
    None
}

pub fn run_startup(_kind: StartupKind, _context: &Context) -> StartupOutcome {
    StartupOutcome::default()
}

pub fn run_startup_file(
    _kind: StartupKind,
    _path: &std::path::Path,
    _context: &Context,
) -> StartupOutcome {
    StartupOutcome::default()
}

pub fn run_script(
    _script: &str,
    _filename: &str,
    _context: &Context,
    _shared_key: Option<&str>,
) -> ScriptRun {
    ScriptRun {
        result: Err(status_text()),
        changes: ScriptChanges::default(),
    }
}

pub fn run_addon_module(
    _script: &str,
    _filename: &str,
    _context: &Context,
    _type_name: &str,
) -> ScriptRun {
    ScriptRun {
        result: Err(status_text()),
        changes: ScriptChanges::default(),
    }
}

pub fn run_addon_handler(
    _script: &str,
    _filename: &str,
    _context: &Context,
    _node_path: &str,
    _parm: Option<&str>,
) -> ScriptRun {
    ScriptRun {
        result: Err(status_text()),
        changes: ScriptChanges::default(),
    }
}

pub fn available() -> bool {
    false
}

pub fn short_status() -> String {
    "Python unavailable".to_string()
}

pub fn status_text() -> String {
    "Python is not available in the browser build".to_string()
}

pub fn record_last_error(_message: &str) {}

pub fn clear_last_error() {}

pub fn last_error() -> Option<String> {
    None
}

pub fn set_context(_context: Context) {}

pub fn run_sop(_script: &str, _geometry: &Geometry) -> Result<Geometry, String> {
    Err(status_text())
}

pub fn run_sop_mode(
    _script: &str,
    _geometry: &Geometry,
    _mode: &str,
    _iterations: u32,
    _merge: bool,
) -> Result<Geometry, String> {
    Err(status_text())
}

pub fn eval_expression(
    _source: &str,
    _frame: f32,
    _spare: &[(String, f32)],
) -> Result<f64, String> {
    Err(status_text())
}
