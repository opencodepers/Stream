//! Embedded CPython through pyo3.
//!
//! The interpreter is initialised once at start. `hou` is a real Python module
//! (`src/hou.py`) loaded into `sys.modules`; the Rust side only supplies the
//! current node, a node snapshot and the geometry, and converts geometry back.
//! If Python cannot start, the app keeps running and every Python node and
//! expression reports the reason instead of panicking.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use glam::Vec3;
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyBool, PyDict, PyList, PyModule};

use crate::attributes::Attributes;
use crate::geometry::{Geometry, Topology, TopologyPrim};

const HOM: &str = include_str!("hou.py");

#[derive(Clone, Debug)]
pub enum ParamValue {
    Float(f64),
    Int(i64),
    Bool(bool),
    Text(String),
    Vec3([f32; 3]),
}

#[derive(Clone, Debug)]
pub struct NodeSnapshot {
    pub name: String,
    pub path: String,
    pub kind: String,
    /// The type name accepted by `createNode(type)`.
    pub type_name: String,
    pub params: Vec<(String, ParamValue)>,
    pub inputs: Vec<String>,
    /// Input paths by connector index. A missing input is `None`.
    pub slots: Vec<Option<String>>,
    pub outputs: Vec<String>,
    pub display: bool,
    pub errors: Vec<String>,
}

/// One structural scene edit recorded by HOM and applied to the graph.
#[derive(Clone, Debug)]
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

/// A bundle passed to `hou` scripts as pattern plus explicit node titles.
#[derive(Clone, Debug, PartialEq)]
pub struct BundleSnapshot {
    pub name: String,
    pub pattern: String,
    pub nodes: Vec<String>,
}

/// One channel of a CHOP Network, as Python sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct ChopChannelSnapshot {
    pub name: String,
    pub samples: Vec<f32>,
}

/// One parameter export of a CHOP Network, as Python sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct ChopExportSnapshot {
    pub target: String,
    pub channel: String,
}

/// A cooked CHOP Network snapshot passed to `hou.ChopNet` helpers.
#[derive(Clone, Debug, PartialEq)]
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
        let root = NodeSnapshot {
            name: "/".to_string(),
            path: "/".to_string(),
            kind: "root".to_string(),
            type_name: "root".to_string(),
            params: Vec::new(),
            inputs: Vec::new(),
            slots: Vec::new(),
            outputs: vec!["/obj".to_string()],
            display: false,
            errors: Vec::new(),
        };
        let obj = NodeSnapshot {
            name: "obj".to_string(),
            path: "/obj".to_string(),
            kind: "obj".to_string(),
            type_name: "obj".to_string(),
            params: Vec::new(),
            inputs: Vec::new(),
            slots: Vec::new(),
            outputs: Vec::new(),
            display: false,
            errors: Vec::new(),
        };
        let pwd = NodeSnapshot {
            name: "python1".to_string(),
            path: "/obj/python1".to_string(),
            kind: "Python SOP".to_string(),
            type_name: "Python".to_string(),
            params: Vec::new(),
            inputs: Vec::new(),
            slots: Vec::new(),
            outputs: Vec::new(),
            display: true,
            errors: Vec::new(),
        };
        Self {
            pwd: "/obj/python1".to_string(),
            nodes: vec![root, obj, pwd],
            frame: 1.0,
            start: 1.0,
            end: 120.0,
            bundles: Vec::new(),
            chops: Vec::new(),
        }
    }
}

struct Status {
    version: Option<String>,
    error: Option<String>,
}

static STATUS: OnceLock<Status> = OnceLock::new();
static HOU: OnceLock<Py<PyModule>> = OnceLock::new();
static STARTUP_ENABLED: AtomicBool = AtomicBool::new(true);
static STARTUP_WARNINGS: Mutex<Vec<StartupWarning>> = Mutex::new(Vec::new());

/// Parameter writes and frame changes a script made through HOM. The app
/// writes them back into the graph; hython keeps them in its scene.
#[derive(Clone, Debug, Default)]
pub struct ScriptChanges {
    pub params: Vec<(String, String, ParamValue)>,
    pub frame: Option<f32>,
    pub ops: Vec<SceneOp>,
}

#[derive(Clone, Debug)]
pub struct ScriptRun {
    pub result: Result<(), String>,
    pub changes: ScriptChanges,
}

#[derive(Clone, Debug)]
pub struct StartupWarning {
    pub summary: String,
    pub traceback: String,
}

#[derive(Clone, Debug, Default)]
pub struct StartupOutcome {
    pub warnings: Vec<StartupWarning>,
    pub changes: ScriptChanges,
    pub ran: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// `hou` keeps the current geometry, node and frame in module globals, and
/// CPython can switch to another thread between bytecodes. Without this lock
/// two cooks that run at the same time swap that state and read the wrong
/// geometry. Every call that enters `hou` takes it.
static HOU_LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    static HOU_DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// Reentrant guard: evaluating a Python SOP from HOM re-enters `hou` on the
/// same thread, and must not try to lock the mutex again.
struct HouGuard(Option<MutexGuard<'static, ()>>);

impl Drop for HouGuard {
    fn drop(&mut self) {
        HOU_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// Run a closure with the embedded interpreter and the shared HOU lock.
/// Panel builds and callbacks use this so they cannot race a Python SOP cook.
pub fn with_python<R>(f: impl for<'py> FnOnce(Python<'py>) -> R) -> R {
    let _guard = lock_hou();
    Python::attach(|py| f(py))
}

fn lock_hou() -> HouGuard {
    let nested = HOU_DEPTH.with(|depth| {
        let value = depth.get();
        depth.set(value + 1);
        value > 0
    });
    if nested {
        HouGuard(None)
    } else {
        HouGuard(Some(
            HOU_LOCK.lock().unwrap_or_else(|poison| poison.into_inner()),
        ))
    }
}

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
    static GRAPH_BRIDGE: RefCell<Option<crate::graph::Graph>> = const { RefCell::new(None) };
}

/// The Python home for a packaged Windows build: the folder that holds the
/// embedded runtime next to the executable. `python312._pth` is the marker the
/// release package ships; `python312.zip` covers a runtime copied without it.
#[cfg(any(windows, test))]
fn bundled_python_home(exe_dir: &Path) -> Option<PathBuf> {
    if exe_dir.join("python312._pth").is_file() || exe_dir.join("python312.zip").is_file() {
        Some(exe_dir.to_path_buf())
    } else {
        None
    }
}

/// Point CPython at the runtime beside a packaged Stream.exe before PyO3 starts
/// it. System Python installs on Windows must not be picked up instead.
#[cfg(windows)]
fn prepare_bundled_python_home() {
    if std::env::var_os("PYTHONHOME").is_some() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else {
        return;
    };
    let Some(home) = bundled_python_home(dir) else {
        return;
    };
    // SAFETY: init runs on the main thread before any Python or worker threads.
    unsafe {
        std::env::set_var("PYTHONHOME", home);
    }
}

#[cfg(not(windows))]
fn prepare_bundled_python_home() {}

/// Initialise CPython once and print the version it found.
pub fn init() {
    let status = STATUS.get_or_init(|| {
        if std::env::var("STREAM_NO_PYTHON").ok().as_deref() == Some("1") {
            eprintln!("Python: unavailable (disabled by STREAM_NO_PYTHON)");
            return Status {
                version: None,
                error: Some("disabled by STREAM_NO_PYTHON".to_string()),
            };
        }
        prepare_bundled_python_home();
        Python::initialize();
        Python::attach(|py| match load_hou(py) {
            Ok(module) => {
                if let Ok(sys) = py.import("sys") {
                    if let Ok(modules) = sys.getattr("modules") {
                        let _ = modules.set_item("hou", &module);
                    }
                }
                let version = sys_version(py).unwrap_or_else(|error| format!("unknown ({error})"));
                if let Err(error) = crate::panels::init_python(py) {
                    eprintln!("Python panels: unavailable ({error})");
                }
                let _ = HOU.set(module.unbind());
                eprintln!("Python: {version}");
                Status {
                    version: Some(version),
                    error: None,
                }
            }
            Err(error) => {
                eprintln!("Python: unavailable ({error})");
                Status {
                    version: None,
                    error: Some(error.to_string()),
                }
            }
        })
    });
    if let Some(error) = &status.error {
        println!("Python is not available: {error}");
    }
}

fn sys_version(py: Python<'_>) -> PyResult<String> {
    let sys = py.import("sys")?;
    sys.getattr("version")?.extract()
}

fn load_hou(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let code = CString::new(HOM).map_err(|error| {
        pyo3::exceptions::PyValueError::new_err(format!("hou.py has a NUL byte: {error}"))
    })?;
    let file = CString::new("hou.py").expect("static file name");
    let name = CString::new("hou").expect("static module name");
    let module = PyModule::from_code(py, &code, &file, &name)?;
    module.add_function(pyo3::wrap_pyfunction!(_hom_defaults, py)?)?;
    module.add_function(pyo3::wrap_pyfunction!(_hom_flush, py)?)?;
    module.add_function(pyo3::wrap_pyfunction!(_hom_load_scene, py)?)?;
    module.add_function(pyo3::wrap_pyfunction!(_hom_geometry, py)?)?;
    module.add_function(pyo3::wrap_pyfunction!(_hom_vex, py)?)?;
    module.add_function(pyo3::wrap_pyfunction!(_hom_pc_query, py)?)?;
    Ok(module)
}

fn set_default_param(
    table: &Bound<'_, PyDict>,
    name: &str,
    value: &crate::nodes::Value,
) -> PyResult<()> {
    use crate::nodes::Value;
    match value {
        Value::Float(value) => table.set_item(name, *value as f64),
        Value::Int(value) => table.set_item(name, *value as i64),
        Value::Bool(value) => table.set_item(name, *value),
        Value::Text(value) => table.set_item(name, value.as_str()),
        Value::Vec3(value) | Value::Color(value) => {
            table.set_item(name, (value.x as f64, value.y as f64, value.z as f64))
        }
        Value::Enum(value) => table.set_item(name, *value as i64),
        Value::Ramp(stops) => table.set_item(
            name,
            stops
                .iter()
                .map(|(position, value)| format!("{position}:{value}"))
                .collect::<Vec<_>>()
                .join(" "),
        ),
    }
}

/// Default parameter values and connector count for a HOM `createNode(type)`.
#[pyfunction]
fn _hom_defaults(py: Python<'_>, type_name: &str) -> PyResult<Py<PyAny>> {
    let kind = crate::nodes::NodeKind::from_type_name(type_name).ok_or_else(|| {
        pyo3::exceptions::PyValueError::new_err(format!(
            "Unknown node type {:?}; use a type name from the Tab menu",
            type_name
        ))
    })?;
    let schema = crate::nodes::def(kind);
    let defaults = crate::nodes::defaults(kind);
    let result = PyDict::new(py);
    result.set_item("kind", schema.label)?;
    result.set_item("type", kind.type_name())?;
    result.set_item("max_inputs", crate::nodes::max_inputs(kind, &defaults))?;
    let params = PyDict::new(py);
    for (param, value) in schema.params.iter().zip(defaults.0.iter()) {
        set_default_param(&params, param.label, value)?;
    }
    result.set_item("params", params)?;
    Ok(result.into_any().unbind())
}

/// Apply pending HOM changes to the live hython scene and optionally write it.
#[pyfunction]
fn _hom_flush(payload: &Bound<'_, PyAny>, save_path: Option<&str>) -> PyResult<()> {
    let changes = parse_changes(payload).map_err(pyo3::exceptions::PyRuntimeError::new_err)?;
    let result: Result<(), String> = GRAPH_BRIDGE.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let graph = borrow
            .as_mut()
            .ok_or_else(|| "the scene bridge is not active".to_string())?;
        graph.apply_python_changes(&changes);
        if let Some(path) = save_path {
            let text = graph.to_scene_json(&graph.playback)?;
            std::fs::write(path, text)
                .map_err(|error| format!("could not write {path}: {error}"))?;
        }
        Ok(())
    });
    result.map_err(pyo3::exceptions::PyRuntimeError::new_err)
}

/// Evaluate one node in the live hython scene and return its geometry snapshot.
#[pyfunction]
fn _hom_geometry(py: Python<'_>, path: &str) -> PyResult<Option<Py<PyAny>>> {
    let geometry = GRAPH_BRIDGE.with(|slot| {
        slot.borrow_mut()
            .as_mut()
            .and_then(|graph| graph.hom_geometry(path))
    });
    match geometry {
        Some(geometry) => Ok(Some(geometry_to_py(py, &geometry)?.into_any().unbind())),
        None => Ok(None),
    }
}

/// Run a VEX snippet on a HOM geometry dictionary and return the result.
#[pyfunction]
fn _hom_vex(
    py: Python<'_>,
    snippet: &str,
    data: &Bound<'_, PyAny>,
    run_over: &str,
) -> PyResult<Py<PyAny>> {
    let base = Geometry::new();
    let geometry =
        geometry_from_py(py, data, &base).map_err(pyo3::exceptions::PyRuntimeError::new_err)?;
    let mode_name = run_over.trim().to_ascii_lowercase();
    let result = match mode_name.as_str() {
        "volumes" | "volume" => crate::vex::run_volumes(snippet, &geometry),
        _ => {
            let mode = match mode_name.as_str() {
                "primitives" | "primitive" | "prims" => crate::vex::RunMode::Primitives,
                "vertices" | "vertex" | "verts" => crate::vex::RunMode::Vertices,
                "detail" => crate::vex::RunMode::Detail,
                _ => crate::vex::RunMode::Points,
            };
            crate::vex::run_mode(snippet, &geometry, mode)
        }
    }
    .map_err(|error| pyo3::exceptions::PyRuntimeError::new_err(error.to_string()))?;
    Ok(geometry_to_py(py, &result)?.into_any().unbind())
}

/// Answer one point cloud query from the `hou.Geometry` helper methods
/// (`nearestPoint`, `nearestPoints`, `pointsInRadius`, `neighbourCount`,
/// `averagePosition`). Returns a list of point numbers, a list of three
/// coordinates, or None.
#[pyfunction]
#[pyo3(signature = (positions, kind, x, y, z, arg0=None, arg1=None))]
fn _hom_pc_query(
    positions: &Bound<'_, PyAny>,
    kind: &str,
    x: f64,
    y: f64,
    z: f64,
    arg0: Option<f64>,
    arg1: Option<f64>,
) -> PyResult<Py<PyAny>> {
    use pyo3::types::PyList;
    let py = positions.py();
    let items = positions.cast::<PyList>()?;
    let mut points: Vec<Vec3> = Vec::with_capacity(items.len());
    for item in items {
        let coords: Vec<f64> = item.extract()?;
        if coords.len() != 3 {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "each point needs three coordinates",
            ));
        }
        points.push(Vec3::new(
            coords[0] as f32,
            coords[1] as f32,
            coords[2] as f32,
        ));
    }
    let index = crate::pointcloud::SpatialIndex::build(&points);
    let target = Vec3::new(x as f32, y as f32, z as f32);
    let list = PyList::empty(py);
    match kind {
        "nearest" => {
            if let Some((point, _)) = index.nearest(&points, target) {
                list.append(point as i64)?;
            }
            Ok(list.into_any().unbind())
        }
        "knearest" => {
            let count = arg0.unwrap_or(1.0).max(0.0) as usize;
            let radius = arg1.unwrap_or(-1.0);
            let hits: Vec<(usize, f32)> = if radius > 0.0 {
                index
                    .radius(&points, target, radius as f32)
                    .into_iter()
                    .take(count)
                    .collect()
            } else {
                index.k_nearest(&points, target, count)
            };
            for (point, _) in hits {
                list.append(point as i64)?;
            }
            Ok(list.into_any().unbind())
        }
        "radius" => {
            let radius = arg0.unwrap_or(0.0) as f32;
            for (point, _) in index.radius(&points, target, radius) {
                list.append(point as i64)?;
            }
            Ok(list.into_any().unbind())
        }
        "count" => {
            let radius = arg0.unwrap_or(0.0) as f32;
            let count = index.radius(&points, target, radius).len();
            list.append(count as i64)?;
            Ok(list.into_any().unbind())
        }
        "average" => {
            let radius = arg0.unwrap_or(0.0) as f32;
            match index.average_position(&points, target, radius) {
                Some(position) => {
                    list.append(position.x as f64)?;
                    list.append(position.y as f64)?;
                    list.append(position.z as f64)?;
                    Ok(list.into_any().unbind())
                }
                None => Ok(py.None()),
            }
        }
        other => Err(pyo3::exceptions::PyValueError::new_err(format!(
            "unknown point cloud query {other:?}"
        ))),
    }
}

/// Replace the live hython scene from a scene JSON file and return its HOM state.
#[pyfunction]
fn _hom_load_scene(py: Python<'_>, path: &str) -> PyResult<Py<PyAny>> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        pyo3::exceptions::PyRuntimeError::new_err(format!("could not read {path}: {error}"))
    })?;
    let (graph, _) = crate::graph::Graph::from_scene_json(&text)
        .map_err(pyo3::exceptions::PyRuntimeError::new_err)?;
    let context = graph.hom_context();
    let state = script_state(py, &context)?;
    GRAPH_BRIDGE.with(|slot| *slot.borrow_mut() = Some(graph));
    Ok(state.into_any().unbind())
}

fn module(py: Python<'_>) -> Result<Bound<'_, PyModule>, String> {
    if let Some(module) = HOU.get() {
        return Ok(module.bind(py).clone());
    }
    load_hou(py).map_err(|error| format!("the hou module did not load: {error}"))
}

pub fn available() -> bool {
    STATUS.get().is_some_and(|status| status.error.is_none())
}

/// A short line for the parameter pane and the start-up message.
pub fn short_status() -> String {
    match STATUS.get() {
        Some(Status {
            version: Some(version),
            ..
        }) => {
            let short = version.split_whitespace().next().unwrap_or(version);
            format!("Python {short}")
        }
        Some(Status { error: Some(_), .. }) => "Python unavailable".to_string(),
        _ => "Python not started".to_string(),
    }
}

pub fn status_text() -> String {
    match STATUS.get() {
        Some(Status {
            version: Some(version),
            ..
        }) => format!("CPython {version}"),
        Some(Status {
            error: Some(error), ..
        }) => {
            format!("Python is not available: {error}")
        }
        _ => "Python has not started".to_string(),
    }
}

pub fn record_last_error(message: &str) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
}

pub fn clear_last_error() {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = None);
}

pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|slot| slot.borrow().clone())
}

pub fn set_context(context: Context) {
    CONTEXT.with(|slot| *slot.borrow_mut() = Some(context));
}

#[cfg(test)]
pub fn clear_context() {
    CONTEXT.with(|slot| *slot.borrow_mut() = None);
}

fn current_context() -> Context {
    CONTEXT
        .with(|slot| slot.borrow().clone())
        .unwrap_or_else(Context::empty)
}

fn python_error(error: impl std::fmt::Display) -> String {
    format!("Python is not available: {error}")
}

/// Run a Python SOP script once in detail mode. The returned geometry replaces
/// the input.
pub fn run_sop(script: &str, geometry: &Geometry) -> Result<Geometry, String> {
    run_sop_mode(script, geometry, "detail", 1, true)
}

/// Run a Python SOP script with a Run over mode, iteration count and Merge
/// toggle. Detail mode with one iteration is the original behaviour.
pub fn run_sop_mode(
    script: &str,
    geometry: &Geometry,
    mode: &str,
    iterations: u32,
    merge: bool,
) -> Result<Geometry, String> {
    if !available() {
        return Err(status_text());
    }
    let context = current_context();
    let _guard = lock_hou();
    Python::attach(|py| {
        let module = module(py).map_err(python_error)?;
        let state = PyDict::new(py);
        state
            .set_item("run_over", mode)
            .map_err(|error| error.to_string())?;
        state
            .set_item("iterations", iterations.max(1))
            .map_err(|error| error.to_string())?;
        state
            .set_item("merge", merge)
            .map_err(|error| error.to_string())?;
        state
            .set_item("pwd", context.pwd.as_str())
            .map_err(|error| error.to_string())?;
        state
            .set_item("frame", context.frame as f64)
            .map_err(|error| error.to_string())?;
        state
            .set_item("start", context.start as f64)
            .map_err(|error| error.to_string())?;
        state
            .set_item("end", context.end as f64)
            .map_err(|error| error.to_string())?;
        let nodes = PyDict::new(py);
        for node in &context.nodes {
            nodes
                .set_item(
                    node.path.as_str(),
                    node_to_py(py, node).map_err(|e| e.to_string())?,
                )
                .map_err(|error| error.to_string())?;
        }
        state
            .set_item("nodes", nodes)
            .map_err(|error| error.to_string())?;
        state
            .set_item(
                "geometry",
                geometry_to_py(py, geometry).map_err(|e| e.to_string())?,
            )
            .map_err(|error| error.to_string())?;
        let result = module
            .call_method1("_run_sop", (script, state))
            .map_err(|error| format!("{error}"))?;
        let status: String = result
            .get_item(0)
            .and_then(|value| value.extract())
            .map_err(|error| format!("{error}"))?;
        let payload = result.get_item(1).map_err(|error| format!("{error}"))?;
        if status != "ok" {
            let message: String = payload.extract().map_err(|error| format!("{error}"))?;
            let message = if message.contains(context.pwd.as_str()) {
                message
            } else {
                format!("{}: {}", context.pwd, message)
            };
            return Err(message);
        }
        geometry_from_py(py, &payload, geometry)
    })
}

fn node_to_py<'py>(py: Python<'py>, node: &NodeSnapshot) -> PyResult<Bound<'py, PyDict>> {
    let value = PyDict::new(py);
    value.set_item("name", node.name.as_str())?;
    value.set_item("path", node.path.as_str())?;
    value.set_item("kind", node.kind.as_str())?;
    value.set_item("type", node.type_name.as_str())?;
    let params = PyDict::new(py);
    for (name, param) in &node.params {
        match param {
            ParamValue::Float(value) => params.set_item(name.as_str(), *value)?,
            ParamValue::Int(value) => params.set_item(name.as_str(), *value)?,
            ParamValue::Bool(value) => params.set_item(name.as_str(), *value)?,
            ParamValue::Text(value) => params.set_item(name.as_str(), value.as_str())?,
            ParamValue::Vec3(value) => {
                params.set_item(name.as_str(), (value[0], value[1], value[2]))?
            }
        }
    }
    value.set_item("params", params)?;
    value.set_item("inputs", node.inputs.clone())?;
    value.set_item("slots", node.slots.clone())?;
    value.set_item("outputs", node.outputs.clone())?;
    value.set_item("displayFlag", node.display)?;
    value.set_item("errors", node.errors.clone())?;
    Ok(value)
}

fn push_vector_list<'py>(
    py: Python<'py>,
    table: &Bound<'py, PyDict>,
    name: &str,
    values: &[Vec3],
) -> PyResult<()> {
    let column = PyDict::new(py);
    column.set_item("kind", "vector")?;
    let items = PyList::empty(py);
    for value in values {
        items.append((value.x, value.y, value.z))?;
    }
    column.set_item("values", items)?;
    table.set_item(name, column)
}

fn push_float_list<'py>(
    py: Python<'py>,
    table: &Bound<'py, PyDict>,
    name: &str,
    values: &[f32],
) -> PyResult<()> {
    let column = PyDict::new(py);
    column.set_item("kind", "float")?;
    column.set_item("values", values)?;
    table.set_item(name, column)
}

fn push_int_list<'py>(
    py: Python<'py>,
    table: &Bound<'py, PyDict>,
    name: &str,
    values: &[i32],
) -> PyResult<()> {
    let column = PyDict::new(py);
    column.set_item("kind", "int")?;
    column.set_item("values", values)?;
    table.set_item(name, column)
}

fn push_array_list<'py>(
    py: Python<'py>,
    table: &Bound<'py, PyDict>,
    name: &str,
    values: &[Vec<f32>],
) -> PyResult<()> {
    let column = PyDict::new(py);
    column.set_item("kind", "array")?;
    let items = PyList::empty(py);
    for value in values {
        items.append(value)?;
    }
    column.set_item("values", items)?;
    table.set_item(name, column)
}

fn push_vector_array_list<'py>(
    py: Python<'py>,
    table: &Bound<'py, PyDict>,
    name: &str,
    values: &[Vec<Vec3>],
) -> PyResult<()> {
    let column = PyDict::new(py);
    column.set_item("kind", "array")?;
    let items = PyList::empty(py);
    for value in values {
        let row = PyList::empty(py);
        for vector in value {
            row.append((vector.x, vector.y, vector.z))?;
        }
        items.append(row)?;
    }
    column.set_item("values", items)?;
    table.set_item(name, column)
}

fn push_string_list<'py>(
    py: Python<'py>,
    table: &Bound<'py, PyDict>,
    name: &str,
    values: &[String],
) -> PyResult<()> {
    let column = PyDict::new(py);
    column.set_item("kind", "string")?;
    column.set_item("values", values)?;
    table.set_item(name, column)
}

fn push_string_array_list<'py>(
    py: Python<'py>,
    table: &Bound<'py, PyDict>,
    name: &str,
    values: &[Vec<String>],
) -> PyResult<()> {
    let column = PyDict::new(py);
    column.set_item("kind", "string_array")?;
    let items = PyList::empty(py);
    for value in values {
        items.append(value)?;
    }
    column.set_item("values", items)?;
    table.set_item(name, column)
}

fn push_dict_list<'py>(
    py: Python<'py>,
    table: &Bound<'py, PyDict>,
    name: &str,
    values: &[BTreeMap<String, serde_json::Value>],
) -> PyResult<()> {
    let column = PyDict::new(py);
    column.set_item("kind", "dict")?;
    let items = PyList::empty(py);
    let json = py.import("json")?;
    for value in values {
        let object: serde_json::Map<String, serde_json::Value> =
            value.clone().into_iter().collect();
        let text = serde_json::Value::Object(object).to_string();
        items.append(json.call_method1("loads", (text,))?)?;
    }
    column.set_item("values", items)?;
    table.set_item(name, column)
}

/// The Python topology is valid only when its polygon fan matches the render
/// triangles exactly.
fn valid_topology(geometry: &Geometry) -> Option<Topology> {
    let topology = geometry.topology.as_ref()?;
    let mut expected = Vec::new();
    for prim in &topology.prims {
        if !prim.triangles.is_empty() {
            for tri in &prim.triangles {
                expected.extend_from_slice(tri);
            }
            continue;
        }
        match prim.kind.as_str() {
            "polygon" | "poly" if prim.points.len() >= 3 => {
                for index in 1..prim.points.len() - 1 {
                    expected.extend_from_slice(&[
                        prim.points[0],
                        prim.points[index],
                        prim.points[index + 1],
                    ]);
                }
            }
            "polyline" | "line" | "point" => {}
            _ => return None,
        }
    }
    (expected == geometry.indices).then(|| topology.clone())
}

/// Map logical primitive and vertex rows to their first triangle row or corner.
fn topology_rows(
    topo: &Topology,
    vertices: &mut usize,
) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
    let total_triangles: usize = topo
        .prims
        .iter()
        .map(crate::geometry::TopologyPrim::triangle_count)
        .sum();
    let mut prim_rows = Vec::with_capacity(topo.prims.len());
    let mut vertex_rows = Vec::new();
    let mut triangle = 0;
    let mut corner = 0;
    let mut placeholder = total_triangles;
    for prim in &topo.prims {
        let base_vertex = *vertices;
        let count = prim.points.len();
        vertex_rows.resize(base_vertex + count, None);
        let mut first = None;
        if !prim.triangles.is_empty() {
            first = Some(triangle);
            for tri in &prim.triangles {
                for point in tri {
                    let local = prim
                        .points
                        .iter()
                        .position(|index| index == point)
                        .unwrap_or(0);
                    let logical = base_vertex + local;
                    if vertex_rows[logical].is_none() {
                        vertex_rows[logical] = Some(corner);
                    }
                    corner += 1;
                }
                triangle += 1;
            }
        } else if matches!(prim.kind.as_str(), "polygon" | "poly") && count >= 3 {
            for index in 1..count - 1 {
                if first.is_none() {
                    first = Some(triangle);
                }
                let corners = [0, index, index + 1];
                for local in corners {
                    let logical = base_vertex + local;
                    if vertex_rows[logical].is_none() {
                        vertex_rows[logical] = Some(corner);
                    }
                    corner += 1;
                }
                triangle += 1;
            }
        }
        if first.is_none() {
            first = Some(placeholder);
            placeholder += 1;
        }
        prim_rows.push(first);
        *vertices = base_vertex + count;
    }
    (prim_rows, vertex_rows)
}

fn collapse_attributes(source: &Attributes, rows: &[Option<usize>]) -> Attributes {
    let mut out = Attributes::default();
    for (name, column) in &source.floats {
        out.floats.insert(
            name.clone(),
            rows.iter()
                .map(|row| {
                    row.and_then(|index| column.get(index).copied())
                        .unwrap_or(0.0)
                })
                .collect(),
        );
    }
    for (name, column) in &source.ints {
        out.ints.insert(
            name.clone(),
            rows.iter()
                .map(|row| {
                    row.and_then(|index| column.get(index).copied())
                        .unwrap_or(0)
                })
                .collect(),
        );
    }
    for (name, column) in &source.vectors {
        out.vectors.insert(
            name.clone(),
            rows.iter()
                .map(|row| {
                    row.and_then(|index| column.get(index).copied())
                        .unwrap_or(Vec3::ZERO)
                })
                .collect(),
        );
    }
    for (name, column) in &source.arrays {
        out.arrays.insert(
            name.clone(),
            rows.iter()
                .map(|row| {
                    row.and_then(|index| column.get(index).cloned())
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    for (name, column) in &source.vector_arrays {
        out.vector_arrays.insert(
            name.clone(),
            rows.iter()
                .map(|row| {
                    row.and_then(|index| column.get(index).cloned())
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    for (name, column) in &source.strings {
        out.strings.insert(
            name.clone(),
            rows.iter()
                .map(|row| {
                    row.and_then(|index| column.get(index).cloned())
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    for (name, column) in &source.dicts {
        out.dicts.insert(
            name.clone(),
            rows.iter()
                .map(|row| {
                    row.and_then(|index| column.get(index).cloned())
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    for (name, column) in &source.string_arrays {
        out.string_arrays.insert(
            name.clone(),
            rows.iter()
                .map(|row| {
                    row.and_then(|index| column.get(index).cloned())
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    out
}

fn geometry_to_py<'py>(py: Python<'py>, geometry: &Geometry) -> PyResult<Bound<'py, PyDict>> {
    let data = PyDict::new(py);
    let positions = PyList::empty(py);
    for position in &geometry.positions {
        positions.append((position.x, position.y, position.z))?;
    }
    data.set_item("positions", positions)?;
    data.set_item("indices", geometry.indices.clone())?;

    let topology = valid_topology(geometry);
    let mut logical_prims = None;
    let mut logical_vertices = None;
    if let Some(topo) = &topology {
        let mut vertices = 0;
        let (prim_rows, vertex_rows) = topology_rows(topo, &mut vertices);
        logical_prims = Some(collapse_attributes(&geometry.prim_attributes, &prim_rows));
        logical_vertices = Some(collapse_attributes(
            &geometry.vertex_attributes,
            &vertex_rows,
        ));
        let prims = PyList::empty(py);
        for prim in &topo.prims {
            let row = PyDict::new(py);
            row.set_item("kind", prim.kind.as_str())?;
            row.set_item("points", prim.points.clone())?;
            if !prim.triangles.is_empty() {
                row.set_item("triangles", prim.triangles.clone())?;
            }
            prims.append(row)?;
        }
        data.set_item("prims", prims)?;
    }

    let attrs = PyDict::new(py);
    let point = PyDict::new(py);
    let mut colors = geometry.colors.clone();
    colors.resize(geometry.positions.len(), Vec3::ONE);
    push_vector_list(py, &point, "Cd", &colors)?;
    let mut normals = geometry.normals.clone();
    normals.resize(geometry.positions.len(), Vec3::Y);
    push_vector_list(py, &point, "N", &normals)?;
    let mut pscale = geometry.pscale.clone();
    pscale.resize(geometry.positions.len(), 1.0);
    push_float_list(py, &point, "pscale", &pscale)?;
    for (name, values) in &geometry.attributes.floats {
        push_float_list(py, &point, name, values)?;
    }
    for (name, values) in &geometry.attributes.vectors {
        if name != "Cd" && name != "N" {
            push_vector_list(py, &point, name, values)?;
        }
    }
    for (name, values) in &geometry.attributes.ints {
        push_int_list(py, &point, name, values)?;
    }
    for (name, values) in &geometry.attributes.arrays {
        push_array_list(py, &point, name, values)?;
    }
    for (name, values) in &geometry.attributes.vector_arrays {
        push_vector_array_list(py, &point, name, values)?;
    }
    for (name, values) in &geometry.attributes.strings {
        push_string_list(py, &point, name, values)?;
    }
    for (name, values) in &geometry.attributes.dicts {
        push_dict_list(py, &point, name, values)?;
    }
    for (name, values) in &geometry.attributes.string_arrays {
        push_string_array_list(py, &point, name, values)?;
    }
    attrs.set_item("point", point)?;

    let prim_source = logical_prims.as_ref().unwrap_or(&geometry.prim_attributes);
    let vertex_source = logical_vertices
        .as_ref()
        .unwrap_or(&geometry.vertex_attributes);
    for (owner, attributes) in [
        ("prim", prim_source),
        ("vertex", vertex_source),
        ("detail", &geometry.detail_attributes),
    ] {
        let table = PyDict::new(py);
        for (name, values) in &attributes.floats {
            push_float_list(py, &table, name, values)?;
        }
        for (name, values) in &attributes.vectors {
            push_vector_list(py, &table, name, values)?;
        }
        for (name, values) in &attributes.ints {
            push_int_list(py, &table, name, values)?;
        }
        for (name, values) in &attributes.arrays {
            push_array_list(py, &table, name, values)?;
        }
        for (name, values) in &attributes.vector_arrays {
            push_vector_array_list(py, &table, name, values)?;
        }
        for (name, values) in &attributes.strings {
            push_string_list(py, &table, name, values)?;
        }
        for (name, values) in &attributes.dicts {
            push_dict_list(py, &table, name, values)?;
        }
        for (name, values) in &attributes.string_arrays {
            push_string_array_list(py, &table, name, values)?;
        }
        attrs.set_item(owner, table)?;
    }
    data.set_item("attrs", attrs)?;
    let groups = PyDict::new(py);
    let point_groups = PyDict::new(py);
    for (name, members) in &geometry.groups.points {
        point_groups.set_item(name.as_str(), members.clone())?;
    }
    groups.set_item("point", point_groups)?;
    let prim_groups = PyDict::new(py);
    if topology.is_some() {
        for (name, members) in &geometry.prim_groups {
            prim_groups.set_item(name.as_str(), members.clone())?;
        }
    } else {
        for (name, members) in &geometry.prim_groups {
            prim_groups.set_item(name.as_str(), members.clone())?;
        }
    }
    groups.set_item("prim", prim_groups)?;
    let vertex_groups = PyDict::new(py);
    if let Some(topo) = &geometry.topology {
        let mut base = 0usize;
        for (name, members) in &geometry.vertex_groups.corners {
            let mut logical = Vec::new();
            for member in members {
                if let Some((prim, corner)) = geometry.render_corner_location(*member as usize) {
                    let start: usize = topo.prims[..prim]
                        .iter()
                        .map(|record| record.points.len())
                        .sum();
                    logical.push((start + corner) as u32);
                }
            }
            let _ = &mut base;
            vertex_groups.set_item(name.as_str(), logical)?;
        }
    }
    groups.set_item("vertex", vertex_groups)?;
    let edge_groups = PyDict::new(py);
    for (name, members) in &geometry.edge_groups.edges {
        edge_groups.set_item(name.as_str(), members.clone())?;
    }
    groups.set_item("edge", edge_groups)?;
    data.set_item("groups", groups)?;
    let volumes = PyList::empty(py);
    for volume in &geometry.volumes {
        let row = PyDict::new(py);
        row.set_item("name", volume.name.as_str())?;
        row.set_item("shape", volume.shape.as_str())?;
        row.set_item(
            "origin",
            (volume.origin.x, volume.origin.y, volume.origin.z),
        )?;
        row.set_item(
            "voxel_size",
            (
                volume.voxel_size.x,
                volume.voxel_size.y,
                volume.voxel_size.z,
            ),
        )?;
        row.set_item("resolution", volume.resolution)?;
        row.set_item("values", volume.values.clone())?;
        row.set_item("display", volume.display.as_str())?;
        volumes.append(row)?;
    }
    data.set_item("volumes", volumes)?;
    Ok(data)
}

enum Column {
    Float(Vec<f32>),
    Int(Vec<i32>),
    Vector(Vec<Vec3>),
    Array(Vec<Vec<f32>>),
    VectorArray(Vec<Vec<Vec3>>),
    String(Vec<String>),
    Dict(Vec<BTreeMap<String, serde_json::Value>>),
    StringArray(Vec<Vec<String>>),
}

fn extract_vec3(value: &Bound<'_, PyAny>) -> PyResult<Vec3> {
    let values: Vec<f64> = value.extract()?;
    if values.len() < 3 {
        return Err(pyo3::exceptions::PyValueError::new_err(
            "a vector needs three numbers",
        ));
    }
    Ok(Vec3::new(
        values[0] as f32,
        values[1] as f32,
        values[2] as f32,
    ))
}

fn read_column(value: &Bound<'_, PyAny>) -> PyResult<Column> {
    let table = value.cast::<PyDict>()?;
    let kind: String = table
        .get_item("kind")?
        .ok_or_else(|| pyo3::exceptions::PyValueError::new_err("attribute has no kind"))?
        .extract()?;
    let values = table
        .get_item("values")?
        .ok_or_else(|| pyo3::exceptions::PyValueError::new_err("attribute has no values"))?;
    let items = values.cast::<PyList>()?;
    match kind.as_str() {
        "vector" => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(extract_vec3(&item)?);
            }
            Ok(Column::Vector(out))
        }
        "array" => {
            let first = items.get_item(0)?;
            let first_row = first.cast::<PyList>()?;
            let is_vector = first_row.len() > 0
                && (first_row.get_item(0)?.cast::<PyList>().is_ok()
                    || first_row
                        .get_item(0)?
                        .cast::<pyo3::types::PyTuple>()
                        .is_ok());
            if is_vector {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    let row = item.cast::<PyList>()?;
                    let mut vectors = Vec::with_capacity(row.len());
                    for value in row {
                        vectors.push(extract_vec3(&value)?);
                    }
                    out.push(vectors);
                }
                Ok(Column::VectorArray(out))
            } else {
                Ok(Column::Array(read_float_rows(items)?))
            }
        }
        "int" => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(item.extract::<i32>()?);
            }
            Ok(Column::Int(out))
        }
        "string" => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(item.extract::<String>()?);
            }
            Ok(Column::String(out))
        }
        "string_array" => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(item.extract::<Vec<String>>()?);
            }
            Ok(Column::StringArray(out))
        }
        "dict" => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let table = item.cast::<PyDict>()?;
                let mut map = BTreeMap::new();
                for (key, entry) in table.iter() {
                    map.insert(key.extract::<String>()?, py_to_json(&entry)?);
                }
                out.push(map);
            }
            Ok(Column::Dict(out))
        }
        _ => Ok(Column::Float(read_floats(items)?)),
    }
}

fn py_to_json(value: &Bound<'_, PyAny>) -> PyResult<serde_json::Value> {
    if value.is_none() {
        return Ok(serde_json::Value::Null);
    }
    if value.is_instance_of::<PyBool>() {
        return Ok(serde_json::Value::Bool(value.extract()?));
    }
    if let Ok(number) = value.extract::<i64>() {
        return Ok(serde_json::Value::from(number));
    }
    if let Ok(number) = value.extract::<f64>() {
        return Ok(serde_json::Value::from(number));
    }
    if let Ok(text) = value.extract::<String>() {
        return Ok(serde_json::Value::String(text));
    }
    if let Ok(list) = value.cast::<PyList>() {
        let mut out = Vec::with_capacity(list.len());
        for item in list {
            out.push(py_to_json(&item)?);
        }
        return Ok(serde_json::Value::Array(out));
    }
    if let Ok(tuple) = value.cast::<pyo3::types::PyTuple>() {
        let mut out = Vec::with_capacity(tuple.len());
        for item in tuple {
            out.push(py_to_json(&item)?);
        }
        return Ok(serde_json::Value::Array(out));
    }
    if let Ok(table) = value.cast::<PyDict>() {
        let mut out = serde_json::Map::new();
        for (key, entry) in table.iter() {
            out.insert(key.extract::<String>()?, py_to_json(&entry)?);
        }
        return Ok(serde_json::Value::Object(out));
    }
    Ok(serde_json::Value::Null)
}

fn read_floats(items: &Bound<'_, PyList>) -> PyResult<Vec<f32>> {
    items
        .iter()
        .map(|item| item.extract::<f64>().map(|value| value as f32))
        .collect()
}

fn read_float_rows(items: &Bound<'_, PyList>) -> PyResult<Vec<Vec<f32>>> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let row: Vec<f64> = item.extract()?;
        out.push(row.into_iter().map(|value| value as f32).collect());
    }
    Ok(out)
}

fn geometry_from_py(
    _py: Python<'_>,
    data: &Bound<'_, PyAny>,
    input: &Geometry,
) -> Result<Geometry, String> {
    let data = data.cast::<PyDict>().map_err(|e| e.to_string())?;
    let mut out = input.clone();
    if let Some(positions) = data.get_item("positions").map_err(|e| e.to_string())? {
        let items = positions.cast::<PyList>().map_err(|e| e.to_string())?;
        let mut values = Vec::with_capacity(items.len());
        for item in items {
            values.push(extract_vec3(&item).map_err(|e| e.to_string())?);
        }
        out.positions = values;
    }
    if let Some(indices) = data.get_item("indices").map_err(|e| e.to_string())? {
        out.indices = indices.extract::<Vec<u32>>().map_err(|e| e.to_string())?;
    }
    if let Some(prims) = data.get_item("prims").map_err(|e| e.to_string())? {
        let items = prims.cast::<PyList>().map_err(|e| e.to_string())?;
        let mut records = Vec::with_capacity(items.len());
        for item in items {
            let row = item.cast::<PyDict>().map_err(|e| e.to_string())?;
            let kind: String = row
                .get_item("kind")
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "primitive record has no kind".to_string())?
                .extract::<String>()
                .map_err(|e| e.to_string())?;
            let points: Vec<u32> = row
                .get_item("points")
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "primitive record has no points".to_string())?
                .extract::<Vec<u32>>()
                .map_err(|e| e.to_string())?;
            let triangles: Vec<[u32; 3]> =
                match row.get_item("triangles").map_err(|e| e.to_string())? {
                    Some(value) => value
                        .extract::<Vec<[u32; 3]>>()
                        .map_err(|e| e.to_string())?,
                    None => Vec::new(),
                };
            records.push(TopologyPrim {
                kind,
                points,
                triangles,
            });
        }
        out.topology = Some(Topology { prims: records });
    } else {
        out.topology = None;
    }
    let normals_missing = out.normals.len() != out.positions.len();
    let mut normals_from_python = false;
    out.colors.resize(out.positions.len(), Vec3::ONE);
    out.normals.resize(out.positions.len(), Vec3::Y);
    out.pscale.resize(out.positions.len(), 1.0);
    out.attributes = crate::attributes::Attributes::default();
    out.prim_attributes = crate::attributes::Attributes::default();
    out.vertex_attributes = crate::attributes::Attributes::default();
    out.detail_attributes = crate::attributes::Attributes::default();
    let attrs = data
        .get_item("attrs")
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Python returned no attributes".to_string())?;
    let attrs = attrs.cast::<PyDict>().map_err(|e| e.to_string())?;
    for (owner, table) in attrs.iter() {
        let owner = owner.extract::<String>().map_err(|e| e.to_string())?;
        let table = table.cast::<PyDict>().map_err(|e| e.to_string())?;
        for (name, value) in table.iter() {
            let name = name.extract::<String>().map_err(|e| e.to_string())?;
            let column = read_column(&value).map_err(|e| e.to_string())?;
            match owner.as_str() {
                "point" => match column {
                    Column::Float(values) if name == "pscale" => out.pscale = values,
                    Column::Vector(values) if name == "Cd" => out.colors = values,
                    Column::Vector(values) if name == "N" => {
                        out.normals = values;
                        normals_from_python = true;
                    }
                    Column::Float(values) => {
                        out.attributes.floats.insert(name, values);
                    }
                    Column::Int(values) => {
                        out.attributes.ints.insert(name, values);
                    }
                    Column::Vector(values) => {
                        out.attributes.vectors.insert(name, values);
                    }
                    Column::Array(values) => {
                        out.attributes.arrays.insert(name, values);
                    }
                    Column::VectorArray(values) => {
                        out.attributes.vector_arrays.insert(name, values);
                    }
                    Column::String(values) => {
                        out.attributes.strings.insert(name, values);
                    }
                    Column::Dict(values) => {
                        out.attributes.dicts.insert(name, values);
                    }
                    Column::StringArray(values) => {
                        out.attributes.string_arrays.insert(name, values);
                    }
                },
                "prim" => match column {
                    Column::Float(values) => {
                        out.prim_attributes.floats.insert(name, values);
                    }
                    Column::Int(values) => {
                        out.prim_attributes.ints.insert(name, values);
                    }
                    Column::Vector(values) => {
                        out.prim_attributes.vectors.insert(name, values);
                    }
                    Column::Array(values) => {
                        out.prim_attributes.arrays.insert(name, values);
                    }
                    Column::VectorArray(values) => {
                        out.prim_attributes.vector_arrays.insert(name, values);
                    }
                    Column::String(values) => {
                        out.prim_attributes.strings.insert(name, values);
                    }
                    Column::Dict(values) => {
                        out.prim_attributes.dicts.insert(name, values);
                    }
                    Column::StringArray(values) => {
                        out.prim_attributes.string_arrays.insert(name, values);
                    }
                },
                "vertex" => match column {
                    Column::Float(values) => {
                        out.vertex_attributes.floats.insert(name, values);
                    }
                    Column::Int(values) => {
                        out.vertex_attributes.ints.insert(name, values);
                    }
                    Column::Vector(values) => {
                        out.vertex_attributes.vectors.insert(name, values);
                    }
                    Column::Array(values) => {
                        out.vertex_attributes.arrays.insert(name, values);
                    }
                    Column::VectorArray(values) => {
                        out.vertex_attributes.vector_arrays.insert(name, values);
                    }
                    Column::String(values) => {
                        out.vertex_attributes.strings.insert(name, values);
                    }
                    Column::Dict(values) => {
                        out.vertex_attributes.dicts.insert(name, values);
                    }
                    Column::StringArray(values) => {
                        out.vertex_attributes.string_arrays.insert(name, values);
                    }
                },
                "detail" => match column {
                    Column::Float(values) => {
                        out.detail_attributes.floats.insert(name, values);
                    }
                    Column::Int(values) => {
                        out.detail_attributes.ints.insert(name, values);
                    }
                    Column::Vector(values) => {
                        out.detail_attributes.vectors.insert(name, values);
                    }
                    Column::Array(values) => {
                        out.detail_attributes.arrays.insert(name, values);
                    }
                    Column::VectorArray(values) => {
                        out.detail_attributes.vector_arrays.insert(name, values);
                    }
                    Column::String(values) => {
                        out.detail_attributes.strings.insert(name, values);
                    }
                    Column::Dict(values) => {
                        out.detail_attributes.dicts.insert(name, values);
                    }
                    Column::StringArray(values) => {
                        out.detail_attributes.string_arrays.insert(name, values);
                    }
                },
                _ => {}
            }
        }
    }
    out.groups = crate::attributes::Groups::default();
    out.prim_groups.clear();
    out.vertex_groups = crate::attributes::VertexGroups::default();
    out.edge_groups = crate::attributes::EdgeGroups::default();
    if let Some(groups) = data.get_item("groups").map_err(|e| e.to_string())? {
        let groups = groups.cast::<PyDict>().map_err(|e| e.to_string())?;
        if let Some(table) = groups.get_item("point").map_err(|e| e.to_string())? {
            let table = table.cast::<PyDict>().map_err(|e| e.to_string())?;
            for (name, value) in table.iter() {
                let name = name.extract::<String>().map_err(|e| e.to_string())?;
                let members = value.extract::<Vec<u32>>().map_err(|e| e.to_string())?;
                out.groups.points.insert(name, members);
            }
        }
        if let Some(table) = groups.get_item("prim").map_err(|e| e.to_string())? {
            let table = table.cast::<PyDict>().map_err(|e| e.to_string())?;
            for (name, value) in table.iter() {
                let name = name.extract::<String>().map_err(|e| e.to_string())?;
                let members = value.extract::<Vec<u32>>().map_err(|e| e.to_string())?;
                out.prim_groups.insert(name, members);
            }
        }
        if let Some(table) = groups.get_item("vertex").map_err(|e| e.to_string())? {
            let table = table.cast::<PyDict>().map_err(|e| e.to_string())?;
            for (name, value) in table.iter() {
                let name = name.extract::<String>().map_err(|e| e.to_string())?;
                let logical = value.extract::<Vec<u32>>().map_err(|e| e.to_string())?;
                let corners: Vec<u32> = logical
                    .iter()
                    .filter_map(|vertex| out.logical_vertex_corner(*vertex as usize))
                    .map(|corner| corner as u32)
                    .collect();
                out.vertex_groups.corners.insert(name, corners);
            }
        }
        if let Some(table) = groups.get_item("edge").map_err(|e| e.to_string())? {
            let table = table.cast::<PyDict>().map_err(|e| e.to_string())?;
            for (name, value) in table.iter() {
                let name = name.extract::<String>().map_err(|e| e.to_string())?;
                let members = value
                    .extract::<Vec<[u32; 2]>>()
                    .map_err(|e| e.to_string())?;
                out.edge_groups.edges.insert(name, members);
            }
        }
    }
    if let Some(volumes) = data.get_item("volumes").map_err(|e| e.to_string())? {
        let items = volumes.cast::<PyList>().map_err(|e| e.to_string())?;
        let mut parsed = Vec::with_capacity(items.len());
        for item in items {
            let row = item.cast::<PyDict>().map_err(|e| e.to_string())?;
            let string = |key: &str| -> Result<String, String> {
                row.get_item(key)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("volume record has no {key}"))?
                    .extract::<String>()
                    .map_err(|e| e.to_string())
            };
            let origin: Vec<f32> = row
                .get_item("origin")
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "volume record has no origin".to_string())?
                .extract::<Vec<f32>>()
                .map_err(|e| e.to_string())?;
            let voxel: Vec<f32> = row
                .get_item("voxel_size")
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "volume record has no voxel_size".to_string())?
                .extract::<Vec<f32>>()
                .map_err(|e| e.to_string())?;
            let resolution: Vec<u32> = row
                .get_item("resolution")
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "volume record has no resolution".to_string())?
                .extract::<Vec<u32>>()
                .map_err(|e| e.to_string())?;
            let values: Vec<f32> = row
                .get_item("values")
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "volume record has no values".to_string())?
                .extract::<Vec<f32>>()
                .map_err(|e| e.to_string())?;
            parsed.push(crate::geometry_types::VolumeData {
                name: string("name")?,
                shape: row
                    .get_item("shape")
                    .map_err(|e| e.to_string())?
                    .and_then(|value| value.extract::<String>().ok())
                    .unwrap_or_else(|| "Box".to_string()),
                origin: Vec3::new(
                    origin.first().copied().unwrap_or(0.0),
                    origin.get(1).copied().unwrap_or(0.0),
                    origin.get(2).copied().unwrap_or(0.0),
                ),
                voxel_size: Vec3::new(
                    voxel.first().copied().unwrap_or(1.0),
                    voxel.get(1).copied().unwrap_or(1.0),
                    voxel.get(2).copied().unwrap_or(1.0),
                ),
                resolution: [
                    resolution.first().copied().unwrap_or(2),
                    resolution.get(1).copied().unwrap_or(2),
                    resolution.get(2).copied().unwrap_or(2),
                ],
                values,
                display: row
                    .get_item("display")
                    .map_err(|e| e.to_string())?
                    .and_then(|value| value.extract::<String>().ok())
                    .unwrap_or_else(|| "Slice".to_string()),
            });
        }
        out.volumes = parsed;
    }
    if !out.positions.is_empty()
        && (normals_missing
            || !normals_from_python
            || out.normals.len() != out.positions.len()
            || out
                .normals
                .iter()
                .all(|normal| normal.length_squared() <= 1e-12))
    {
        out.compute_normals();
    }
    Ok(out)
}

/// Evaluate a parameter expression that uses `hou.`, `ch()` or `chs()`.
pub fn eval_expression(source: &str, frame: f32, spare: &[(String, f32)]) -> Result<f64, String> {
    if !available() {
        return Err(status_text());
    }
    let _guard = lock_hou();
    Python::attach(|py| {
        let module = module(py).map_err(python_error)?;
        let values = PyDict::new(py);
        for (name, value) in spare {
            values
                .set_item(name.as_str(), *value as f64)
                .map_err(|error| error.to_string())?;
        }
        let result = module
            .call_method1("_eval_expression", (source, frame as f64, values))
            .map_err(|error| format!("{error}"))?;
        result
            .extract::<f64>()
            .map_err(|error| format!("the expression is not a number: {error}"))
    })
}

/// Run a free-standing Python script (hython, pythonrc, ready, uiready).
/// Parameter sets and frame changes are returned even when the script raised.
pub fn run_script(
    script: &str,
    filename: &str,
    context: &Context,
    shared_key: Option<&str>,
) -> ScriptRun {
    if !available() {
        return ScriptRun {
            result: Err(status_text()),
            changes: ScriptChanges::default(),
        };
    }
    let _guard = lock_hou();
    Python::attach(|py| {
        let module = match module(py) {
            Ok(module) => module,
            Err(error) => {
                return ScriptRun {
                    result: Err(python_error(error)),
                    changes: ScriptChanges::default(),
                };
            }
        };
        let state = match script_state(py, context) {
            Ok(state) => state,
            Err(error) => {
                return ScriptRun {
                    result: Err(format!("{error}")),
                    changes: ScriptChanges::default(),
                };
            }
        };
        let key = shared_key.map(str::to_string);
        let result = match module.call_method1("_run_script", (script, filename, state, key)) {
            Ok(result) => result,
            Err(error) => {
                return ScriptRun {
                    result: Err(format!("{error}")),
                    changes: ScriptChanges::default(),
                };
            }
        };
        let status: String = match result.get_item(0).and_then(|value| value.extract()) {
            Ok(status) => status,
            Err(error) => {
                return ScriptRun {
                    result: Err(format!("{error}")),
                    changes: ScriptChanges::default(),
                };
            }
        };
        let payload: String = result
            .get_item(1)
            .and_then(|value| value.extract())
            .unwrap_or_else(|error| format!("{error}"));
        let changes = result
            .get_item(2)
            .ok()
            .and_then(|value| parse_changes(&value).ok())
            .unwrap_or_default();
        ScriptRun {
            result: if status == "ok" { Ok(()) } else { Err(payload) },
            changes,
        }
    })
}

fn script_run_from_result(result: PyResult<Bound<'_, PyAny>>) -> ScriptRun {
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            return ScriptRun {
                result: Err(format!("{error}")),
                changes: ScriptChanges::default(),
            };
        }
    };
    let status: String = match result.get_item(0).and_then(|value| value.extract()) {
        Ok(status) => status,
        Err(error) => {
            return ScriptRun {
                result: Err(format!("{error}")),
                changes: ScriptChanges::default(),
            };
        }
    };
    let payload: String = result
        .get_item(1)
        .and_then(|value| value.extract())
        .unwrap_or_else(|error| format!("{error}"));
    let changes = result
        .get_item(2)
        .ok()
        .and_then(|value| parse_changes(&value).ok())
        .unwrap_or_default();
    ScriptRun {
        result: if status == "ok" { Ok(()) } else { Err(payload) },
        changes,
    }
}

/// Run an add-on asset's `PythonModule` section in the shared embedded HOM
/// interpreter. The module namespace stays loaded under `type_name` so a
/// node's `hdaModule()` can call its functions.
pub fn run_addon_module(
    script: &str,
    filename: &str,
    context: &Context,
    type_name: &str,
) -> ScriptRun {
    if !available() {
        return ScriptRun {
            result: Err(status_text()),
            changes: ScriptChanges::default(),
        };
    }
    let _guard = lock_hou();
    Python::attach(|py| {
        let module = match module(py) {
            Ok(module) => module,
            Err(error) => {
                return ScriptRun {
                    result: Err(python_error(error)),
                    changes: ScriptChanges::default(),
                };
            }
        };
        let state = match script_state(py, context) {
            Ok(state) => state,
            Err(error) => {
                return ScriptRun {
                    result: Err(format!("{error}")),
                    changes: ScriptChanges::default(),
                };
            }
        };
        let result = module.call_method1("_run_addon_module", (script, filename, state, type_name));
        script_run_from_result(result)
    })
}

/// Run one add-on event handler (`OnCreated`, `OnParmChanged` or a parameter
/// callback) in the shared embedded HOM interpreter with `kwargs['node']`
/// bound to `node_path`. `parm` adds `kwargs['parm']`, `kwargs['parm_name']`
/// and `kwargs['parm_value']` for parameter handlers and callbacks.
pub fn run_addon_handler(
    script: &str,
    filename: &str,
    context: &Context,
    node_path: &str,
    parm: Option<&str>,
) -> ScriptRun {
    if !available() {
        return ScriptRun {
            result: Err(status_text()),
            changes: ScriptChanges::default(),
        };
    }
    let _guard = lock_hou();
    Python::attach(|py| {
        let module = match module(py) {
            Ok(module) => module,
            Err(error) => {
                return ScriptRun {
                    result: Err(python_error(error)),
                    changes: ScriptChanges::default(),
                };
            }
        };
        let state = match script_state(py, context) {
            Ok(state) => state,
            Err(error) => {
                return ScriptRun {
                    result: Err(format!("{error}")),
                    changes: ScriptChanges::default(),
                };
            }
        };
        let result = module.call_method1(
            "_run_addon_handler",
            (script, filename, state, node_path, parm.map(str::to_string)),
        );
        script_run_from_result(result)
    })
}

/// Run a free-standing hython script against a live scene. Structural HOM
/// edits (`createNode`, `destroy`, `setInput`, `moveTo`, display flags) are
/// applied to `graph`, and `hou.hipFile.save/load` act on it immediately.
pub fn run_hython_script(
    graph: &mut crate::graph::Graph,
    script: &str,
    filename: &str,
) -> ScriptRun {
    if !available() {
        return ScriptRun {
            result: Err(status_text()),
            changes: ScriptChanges::default(),
        };
    }
    let _guard = lock_hou();
    Python::attach(|py| {
        let module = match module(py) {
            Ok(module) => module,
            Err(error) => {
                return ScriptRun {
                    result: Err(python_error(error)),
                    changes: ScriptChanges::default(),
                };
            }
        };
        let context = graph.hom_context();
        let state = match script_state(py, &context) {
            Ok(state) => state,
            Err(error) => {
                return ScriptRun {
                    result: Err(format!("{error}")),
                    changes: ScriptChanges::default(),
                };
            }
        };
        let owned = std::mem::replace(graph, crate::graph::Graph::new());
        GRAPH_BRIDGE.with(|slot| *slot.borrow_mut() = Some(owned));
        let result = module.call_method1(
            "_run_script",
            (script, filename, state, Option::<String>::None),
        );
        let run = match result {
            Ok(result) => {
                let status = result
                    .get_item(0)
                    .and_then(|value| value.extract::<String>())
                    .unwrap_or_else(|error| error.to_string());
                let payload = result
                    .get_item(1)
                    .and_then(|value| value.extract::<String>())
                    .unwrap_or_else(|error| error.to_string());
                let changes = result
                    .get_item(2)
                    .ok()
                    .and_then(|value| parse_changes(&value).ok())
                    .unwrap_or_default();
                ScriptRun {
                    result: if status == "ok" { Ok(()) } else { Err(payload) },
                    changes,
                }
            }
            Err(error) => ScriptRun {
                result: Err(format!("{error}")),
                changes: ScriptChanges::default(),
            },
        };
        let mut restored = GRAPH_BRIDGE.with(|slot| slot.borrow_mut().take());
        if let Some(bridged) = restored.as_mut() {
            bridged.apply_python_changes(&run.changes);
        }
        if let Some(bridged) = restored {
            *graph = bridged;
        }
        run
    })
}

pub struct ReplLine {
    pub ok: bool,
    pub error: Option<String>,
}

/// Start an interactive HOM session from a scene snapshot.
pub fn repl_begin(context: &Context) {
    if !available() {
        return;
    }
    let _guard = lock_hou();
    Python::attach(|py| {
        let Ok(module) = module(py) else {
            return;
        };
        let Ok(state) = script_state(py, context) else {
            return;
        };
        let _ = module.call_method1("_repl_begin", (state,));
    });
}

/// True when the REPL buffer needs more lines (a definition, loop or open
/// bracket). Syntax errors return false so the line runs and reports them.
pub fn repl_incomplete(source: &str) -> bool {
    if !available() {
        return false;
    }
    let _guard = lock_hou();
    Python::attach(|py| {
        let Ok(module) = module(py) else {
            return false;
        };
        module
            .call_method1("_repl_incomplete", (source,))
            .and_then(|value| value.extract::<bool>())
            .unwrap_or(false)
    })
}

/// Run one REPL block against the live hython scene. Results and tracebacks
/// are printed by Python; pending scene edits are applied to `graph`.
pub fn run_repl_line(graph: &mut crate::graph::Graph, source: &str) -> ReplLine {
    if !available() {
        return ReplLine {
            ok: false,
            error: Some(status_text()),
        };
    }
    let _guard = lock_hou();
    Python::attach(|py| {
        let module = match module(py) {
            Ok(module) => module,
            Err(error) => {
                return ReplLine {
                    ok: false,
                    error: Some(python_error(error)),
                };
            }
        };
        let owned = std::mem::replace(graph, crate::graph::Graph::new());
        GRAPH_BRIDGE.with(|slot| *slot.borrow_mut() = Some(owned));
        let result = module.call_method1("_repl_line", (source,));
        let (line, changes) = match result {
            Ok(result) => {
                let status = result
                    .get_item(0)
                    .and_then(|value| value.extract::<String>())
                    .unwrap_or_else(|error| error.to_string());
                let payload = result
                    .get_item(1)
                    .and_then(|value| value.extract::<String>())
                    .unwrap_or_else(|error| error.to_string());
                let changes = result
                    .get_item(2)
                    .ok()
                    .and_then(|value| parse_changes(&value).ok())
                    .unwrap_or_default();
                (
                    ReplLine {
                        ok: status == "ok",
                        error: if status == "ok" { None } else { Some(payload) },
                    },
                    changes,
                )
            }
            Err(error) => (
                ReplLine {
                    ok: false,
                    error: Some(format!("{error}")),
                },
                ScriptChanges::default(),
            ),
        };
        let mut restored = GRAPH_BRIDGE.with(|slot| slot.borrow_mut().take());
        if let Some(bridged) = restored.as_mut() {
            bridged.apply_python_changes(&changes);
        }
        if let Some(bridged) = restored {
            *graph = bridged;
        }
        line
    })
}

fn script_state<'py>(py: Python<'py>, context: &Context) -> PyResult<Bound<'py, PyDict>> {
    let state = PyDict::new(py);
    state.set_item("pwd", context.pwd.as_str())?;
    state.set_item("frame", context.frame as f64)?;
    state.set_item("start", context.start as f64)?;
    state.set_item("end", context.end as f64)?;
    let nodes = PyDict::new(py);
    for node in &context.nodes {
        nodes.set_item(node.path.as_str(), node_to_py(py, node)?)?;
    }
    state.set_item("nodes", nodes)?;
    let bundles = PyDict::new(py);
    for bundle in &context.bundles {
        let record = PyDict::new(py);
        record.set_item("name", bundle.name.as_str())?;
        record.set_item("pattern", bundle.pattern.as_str())?;
        record.set_item("nodes", bundle.nodes.clone())?;
        bundles.set_item(bundle.name.as_str(), record)?;
    }
    state.set_item("bundles", bundles)?;
    let chops = PyDict::new(py);
    for chop in &context.chops {
        let record = PyDict::new(py);
        record.set_item("path", chop.path.as_str())?;
        record.set_item("name", chop.name.as_str())?;
        record.set_item("settings_name", chop.settings_name.as_str())?;
        record.set_item("rate", chop.rate as f64)?;
        record.set_item("fps", chop.fps as f64)?;
        record.set_item("start", chop.start as f64)?;
        record.set_item("end", chop.end as f64)?;
        let channels = PyDict::new(py);
        for channel in &chop.channels {
            let entry = PyDict::new(py);
            entry.set_item("name", channel.name.as_str())?;
            entry.set_item("samples", channel.samples.clone())?;
            channels.set_item(channel.name.as_str(), entry)?;
        }
        record.set_item("channels", channels)?;
        let exports = PyList::empty(py);
        for export in &chop.exports {
            let entry = PyDict::new(py);
            entry.set_item("target", export.target.as_str())?;
            entry.set_item("channel", export.channel.as_str())?;
            exports.append(entry)?;
        }
        record.set_item("exports", exports)?;
        chops.set_item(chop.path.as_str(), record)?;
    }
    state.set_item("chops", chops)?;
    Ok(state)
}

fn parse_changes(value: &Bound<'_, PyAny>) -> Result<ScriptChanges, String> {
    let mut changes = ScriptChanges::default();
    let table = value.cast::<PyDict>().map_err(|error| error.to_string())?;
    for (key, item) in table.iter() {
        let key: String = key.extract::<String>().map_err(|error| error.to_string())?;
        if key == "frame" {
            changes.frame = Some(item.extract::<f32>().map_err(|error| error.to_string())?);
        } else if key == "ops" {
            let ops = item.cast::<PyList>().map_err(|error| error.to_string())?;
            for raw in ops.iter() {
                let op = raw.cast::<PyDict>().map_err(|error| error.to_string())?;
                let kind_value = op
                    .get_item("op")
                    .map_err(|error: pyo3::PyErr| error.to_string())?;
                let kind: String = kind_value
                    .ok_or_else(|| "scene operation has no op name".to_string())?
                    .extract()
                    .map_err(|error: pyo3::PyErr| error.to_string())?;
                let field = |name: &str| -> Result<String, String> {
                    let value = op
                        .get_item(name)
                        .map_err(|error: pyo3::PyErr| error.to_string())?;
                    value
                        .ok_or_else(|| format!("scene operation {kind} has no {name}"))?
                        .extract::<String>()
                        .map_err(|error: pyo3::PyErr| error.to_string())
                };
                let parsed = match kind.as_str() {
                    "create" => {
                        let pos = match op.get_item("pos") {
                            Ok(Some(value)) => {
                                value.extract::<Vec<f32>>().map_err(|e| e.to_string())?
                            }
                            _ => vec![0.0, 0.0],
                        };
                        let pos = [*pos.first().unwrap_or(&0.0), *pos.get(1).unwrap_or(&0.0)];
                        SceneOp::Create {
                            parent: field("parent")?,
                            kind: field("type")?,
                            name: field("name")?,
                            pos,
                        }
                    }
                    "destroy" => SceneOp::Destroy {
                        path: field("path")?,
                    },
                    "set_input" => {
                        let index = op
                            .get_item("index")
                            .map_err(|error| error.to_string())?
                            .ok_or_else(|| "set_input has no index".to_string())?
                            .extract::<usize>()
                            .map_err(|error| error.to_string())?;
                        let source = op
                            .get_item("source")
                            .map_err(|error: pyo3::PyErr| error.to_string())?
                            .filter(|value| !value.is_none())
                            .map(|value| value.extract::<String>())
                            .transpose()
                            .map_err(|error: pyo3::PyErr| error.to_string())?;
                        SceneOp::SetInput {
                            dest: field("dest")?,
                            index,
                            source,
                        }
                    }
                    "move" => SceneOp::Move {
                        path: field("path")?,
                        parent: field("parent")?,
                        name: field("name")?,
                    },
                    "display" => {
                        let value = op
                            .get_item("value")
                            .ok()
                            .flatten()
                            .and_then(|value| value.extract::<bool>().ok())
                            .unwrap_or(true);
                        SceneOp::Display {
                            path: field("path")?,
                            value,
                        }
                    }
                    "set_color" => {
                        let color = op
                            .get_item("color")
                            .map_err(|error| error.to_string())?
                            .ok_or_else(|| "set_color has no color".to_string())?
                            .extract::<Vec<f32>>()
                            .map_err(|error| error.to_string())?;
                        if color.len() < 3 {
                            return Err("set_color needs three numbers".to_string());
                        }
                        SceneOp::SetColor {
                            path: field("path")?,
                            color: [color[0], color[1], color[2]],
                        }
                    }
                    "setBundle" | "createBundle" => {
                        let pattern = op
                            .get_item("pattern")
                            .ok()
                            .flatten()
                            .and_then(|value| value.extract::<String>().ok())
                            .unwrap_or_default();
                        let nodes = op
                            .get_item("nodes")
                            .ok()
                            .flatten()
                            .and_then(|value| value.extract::<Vec<String>>().ok())
                            .unwrap_or_default();
                        SceneOp::SetBundle {
                            name: field("name")?,
                            pattern,
                            nodes,
                        }
                    }
                    "destroyBundle" => SceneOp::DestroyBundle {
                        name: field("name")?,
                    },
                    other => return Err(format!("unknown scene operation {other}")),
                };
                changes.ops.push(parsed);
            }
        } else if key == "params" {
            let params = item.cast::<PyDict>().map_err(|error| error.to_string())?;
            for (path, values) in params.iter() {
                let path: String = path
                    .extract::<String>()
                    .map_err(|error| error.to_string())?;
                let values = values.cast::<PyDict>().map_err(|error| error.to_string())?;
                for (name, raw) in values.iter() {
                    let name: String = name
                        .extract::<String>()
                        .map_err(|error| error.to_string())?;
                    changes
                        .params
                        .push((path.clone(), name, param_from_py(&raw)?));
                }
            }
        }
    }
    Ok(changes)
}

fn param_from_py(value: &Bound<'_, PyAny>) -> Result<ParamValue, String> {
    if let Ok(value) = value.extract::<bool>() {
        return Ok(ParamValue::Bool(value));
    }
    if let Ok(value) = value.extract::<i64>() {
        return Ok(ParamValue::Int(value));
    }
    if let Ok(value) = value.extract::<f64>() {
        return Ok(ParamValue::Float(value));
    }
    if let Ok(value) = value.extract::<String>() {
        return Ok(ParamValue::Text(value));
    }
    if let Ok(values) = value.extract::<Vec<f64>>() {
        if values.len() == 3 {
            return Ok(ParamValue::Vec3([
                values[0] as f32,
                values[1] as f32,
                values[2] as f32,
            ]));
        }
        if values.len() == 2 {
            return Ok(ParamValue::Vec3([values[0] as f32, 0.0, values[1] as f32]));
        }
    }
    Err(format!(
        "unsupported parameter value type: {}",
        value.get_type()
    ))
}

pub fn startup_scripts_enabled() -> bool {
    STARTUP_ENABLED.load(Ordering::Relaxed)
}

pub fn set_startup_scripts_enabled(enabled: bool) {
    STARTUP_ENABLED.store(enabled, Ordering::Relaxed);
}

fn home_dir() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return Some(PathBuf::from(home));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE")
        && !profile.is_empty()
    {
        return Some(PathBuf::from(profile));
    }
    let drive = std::env::var_os("HOMEDRIVE")?;
    let path = std::env::var_os("HOMEPATH")?;
    Some(PathBuf::from(drive).join(path))
}

/// Look up startup scripts in the user's home `.stream` folder, then in and
/// next to the executable's folder.
pub fn startup_script_paths(kind: StartupKind) -> Vec<PathBuf> {
    let name = kind.script_name();
    let mut folders = Vec::new();
    if let Some(home) = home_dir() {
        folders.push(home.join(".stream"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(folder) = exe.parent()
    {
        folders.push(folder.join(".stream"));
        folders.push(folder.to_path_buf());
    }
    folders
        .into_iter()
        .map(|folder| folder.join(name))
        .collect()
}

pub fn find_startup_script(kind: StartupKind) -> Option<PathBuf> {
    startup_script_paths(kind)
        .into_iter()
        .find(|path| path.is_file())
}

pub fn take_startup_warnings() -> Vec<StartupWarning> {
    let mut guard = STARTUP_WARNINGS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    std::mem::take(&mut *guard)
}

fn record_startup_warning(name: &str, traceback: String) -> StartupWarning {
    let last = traceback
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("script failed")
        .trim()
        .to_string();
    let summary = format!("{name}: {last}");
    let warning = StartupWarning { summary, traceback };
    STARTUP_WARNINGS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push(warning.clone());
    warning
}

/// Run one startup script from a specific path.
pub fn run_startup_file(kind: StartupKind, path: &Path, context: &Context) -> StartupOutcome {
    let name = kind.script_name();
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) => {
            let warning =
                record_startup_warning(name, format!("could not read {}: {error}", path.display()));
            eprintln!("warning: {}", warning.summary);
            return StartupOutcome {
                warnings: vec![warning],
                changes: ScriptChanges::default(),
                ran: true,
            };
        }
    };
    let filename = path.display().to_string();
    let run = run_script(&source, &filename, context, Some("startup"));
    let mut warnings = Vec::new();
    if let Err(traceback) = run.result {
        let warning = record_startup_warning(name, traceback);
        eprintln!("warning: {}", warning.summary);
        warnings.push(warning);
    }
    StartupOutcome {
        warnings,
        changes: run.changes,
        ran: true,
    }
}

/// Find and run the startup script for `kind`. Missing scripts are not errors.
pub fn run_startup(kind: StartupKind, context: &Context) -> StartupOutcome {
    if !startup_scripts_enabled() {
        return StartupOutcome::default();
    }
    let Some(path) = find_startup_script(kind) else {
        return StartupOutcome::default();
    };
    run_startup_file(kind, &path, context)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attributes::Attributes;
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn bundled_python_home_needs_the_runtime_marker() {
        let dir = std::env::temp_dir().join(format!("stream-python-home-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(bundled_python_home(&dir), None);
        fs::write(dir.join("python312._pth"), "python312.zip\n.\n").unwrap();
        assert_eq!(bundled_python_home(&dir), Some(dir.clone()));
        fs::remove_file(dir.join("python312._pth")).unwrap();
        fs::write(dir.join("python312.zip"), b"zip").unwrap();
        assert_eq!(bundled_python_home(&dir), Some(dir.clone()));
        let _ = fs::remove_dir_all(&dir);
    }

    fn fixture() -> Geometry {
        let mut geometry = Geometry::new();
        geometry.positions = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        geometry.normals = vec![Vec3::Z, Vec3::Z, Vec3::Z];
        geometry.colors = vec![Vec3::X, Vec3::Y, Vec3::Z];
        geometry.pscale = vec![1.0, 2.0, 3.0];
        geometry.indices = vec![0, 1, 2];
        let mut attributes = Attributes::default();
        attributes
            .floats
            .insert("id".to_string(), vec![10.0, 20.0, 30.0]);
        geometry.attributes = attributes;
        geometry
            .prim_attributes
            .vectors
            .insert("Cd".to_string(), vec![Vec3::ONE]);
        geometry
    }

    fn test_context() -> Context {
        let mut context = Context::empty();
        context.pwd = "/obj/python1".to_string();
        context.frame = 25.0;
        context.nodes = vec![
            NodeSnapshot {
                name: "/".to_string(),
                path: "/".to_string(),
                kind: "root".to_string(),
                type_name: "root".to_string(),
                params: Vec::new(),
                inputs: Vec::new(),
                slots: Vec::new(),
                outputs: vec!["/obj".to_string()],
                display: false,
                errors: Vec::new(),
            },
            NodeSnapshot {
                name: "obj".to_string(),
                path: "/obj".to_string(),
                kind: "obj".to_string(),
                type_name: "obj".to_string(),
                params: Vec::new(),
                inputs: Vec::new(),
                slots: Vec::new(),
                outputs: Vec::new(),
                display: false,
                errors: Vec::new(),
            },
            NodeSnapshot {
                name: "grid".to_string(),
                path: "/obj/grid".to_string(),
                kind: "Grid".to_string(),
                type_name: "Grid".to_string(),
                params: vec![
                    ("Rows".to_string(), ParamValue::Int(2)),
                    ("Size".to_string(), ParamValue::Vec3([1.0, 0.0, 1.0])),
                ],
                inputs: Vec::new(),
                slots: vec![None],
                outputs: vec!["/obj/python1".to_string()],
                display: false,
                errors: Vec::new(),
            },
            NodeSnapshot {
                name: "xform".to_string(),
                path: "/obj/xform".to_string(),
                kind: "Transform".to_string(),
                type_name: "Transform".to_string(),
                params: vec![("Translate".to_string(), ParamValue::Vec3([4.0, 5.0, 6.0]))],
                inputs: vec!["/obj/python1".to_string()],
                slots: vec![Some("/obj/python1".to_string())],
                outputs: Vec::new(),
                display: false,
                errors: Vec::new(),
            },
            NodeSnapshot {
                name: "python1".to_string(),
                path: "/obj/python1".to_string(),
                kind: "Python".to_string(),
                type_name: "Python".to_string(),
                params: vec![
                    ("Amount".to_string(), ParamValue::Float(1.5)),
                    ("Label".to_string(), ParamValue::Text("hello".to_string())),
                    ("Translate".to_string(), ParamValue::Vec3([1.0, 2.0, 3.0])),
                ],
                inputs: vec!["/obj/grid".to_string()],
                slots: vec![Some("/obj/grid".to_string())],
                outputs: vec!["/obj/xform".to_string()],
                display: true,
                errors: Vec::new(),
            },
        ];
        context
    }

    #[test]
    fn scripts_run_with_known_answers() {
        init();
        assert!(available(), "{}", status_text());
        let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/python");
        let mut files: Vec<PathBuf> = fs::read_dir(&folder)
            .unwrap_or_else(|error| panic!("could not read {}: {error}", folder.display()))
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("py"))
            .collect();
        files.sort();
        assert!(files.len() >= 30, "expected at least 30 Python scripts");
        for path in files {
            let source = fs::read_to_string(&path).unwrap();
            let expected_error = source
                .lines()
                .find_map(|line| line.trim().strip_prefix("# @error "))
                .map(str::to_string);
            set_context(test_context());
            let result = run_sop(&source, &fixture());
            clear_context();
            match expected_error {
                Some(expected) => {
                    let message = match result {
                        Ok(_) => panic!("{}: expected an error, got success", path.display()),
                        Err(error) => error,
                    };
                    assert!(
                        message.to_lowercase().contains(&expected.to_lowercase()),
                        "{}: error {message:?} does not contain {expected:?}",
                        path.display()
                    );
                }
                None => {
                    if let Err(error) = result {
                        panic!("{} failed:\n{error}", path.display());
                    }
                }
            }
        }
    }

    #[test]
    fn vex_runs_from_hom_and_updates_geometry() {
        init();
        assert!(available(), "{}", status_text());
        set_context(test_context());
        let script = "import hou\ngeo = hou.pwd().geometry()\ngeo.addAttrib(hou.attribType.Point, 'height', 0.0)\nfor point in geo.points():\n    point.setAttribValue('height', point.position()[0] * 2.0 + 1.0)\nresult = hou.vex('@height += 2.0; @P.y += @height * 0.05;', geo, 'points')\nassert result is not geo\nfor source, target in zip(result.points(), geo.points()):\n    assert abs(source.attribValue('height') - (target.attribValue('height') + 2.0)) < 1e-4\n    target.setAttribValue('height', source.attribValue('height'))\n    target.setPosition(source.position())\ntry:\n    hou.vex('missing_function();', geo, 'points')\nexcept hou.OperationError:\n    pass\nelse:\n    raise AssertionError('a bad VEX snippet must raise OperationError')\n";
        let out = run_sop(script, &fixture()).expect("python run");
        clear_context();
        assert_eq!(
            out.attributes.floats.get("height"),
            Some(&vec![3.0, 5.0, 3.0])
        );
        assert!((out.positions[0].y - 0.15).abs() < 1e-4);
        assert!((out.positions[1].y - 0.25).abs() < 1e-4);
        assert!((out.positions[2].y - 1.15).abs() < 1e-4);

        set_context(test_context());
        let volume_script = "import hou\ngeo = hou.pwd().geometry()\ndata = geo._data()\ndata['volumes'] = [{'name': 'density', 'shape': 'Box', 'origin': [0.0, 0.0, 0.0], 'voxel_size': [1.0, 1.0, 1.0], 'resolution': [2, 2, 2], 'values': [0.25] * 27, 'display': 'Slice'}]\nresult = hou.vex('@density *= 2.0; @heat = @density + 1.0;', data, 'volumes')\nvalues = result._data()['volumes'][0]['values']\nassert len(result._data()['volumes']) == 2\nassert all(abs(value - 0.5) < 1e-5 for value in values)\nassert all(abs(value - 1.5) < 1e-5 for value in result._data()['volumes'][1]['values'])\n";
        run_sop(volume_script, &fixture()).expect("volume vex run");
        clear_context();
    }

    #[test]
    fn two_threads_keep_their_own_geometry() {
        init();
        let handles: Vec<_> = (0..2u32)
            .map(|index| {
                std::thread::spawn(move || {
                    let mut geometry = Geometry::new();
                    geometry.add_point(
                        Vec3::new(index as f32, 0.0, 0.0),
                        Vec3::Y,
                        Vec3::ONE,
                        1.0,
                    );
                    set_context(Context::empty());
                    let script = "geo = hou.pwd().geometry()\nfor point in geo.points():\n    p = point.position()\n    point.setPosition((p[0] + 1.0, p[1], p[2]))\n";
                    let out = run_sop(script, &geometry).expect("python run");
                    out.positions[0].x
                })
            })
            .collect();
        let mut results: Vec<f32> = handles
            .into_iter()
            .map(|handle| handle.join().expect("thread result"))
            .collect();
        results.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
        assert_eq!(
            results,
            vec![1.0, 2.0],
            "each cook must read the geometry it was given"
        );
    }

    #[test]
    fn a_python_sop_moves_points() {
        init();
        set_context(test_context());
        let script = "geo = hou.pwd().geometry()\nfor point in geo.points():\n    p = point.position()\n    point.setPosition((p[0], p[1] + 0.5, p[2]))\n";
        let out = run_sop(script, &fixture()).unwrap();
        clear_context();
        assert_eq!(out.positions[0], Vec3::new(0.0, 0.5, 0.0));
        assert_eq!(out.positions[1], Vec3::new(1.0, 0.5, 0.0));
    }

    #[test]
    fn hom_point_cloud_queries_find_points() {
        init();
        assert!(available(), "{}", status_text());
        set_context(test_context());
        let mut geometry = Geometry::new();
        geometry.positions = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(2.0, 0.0, 0.0),
        ];
        let script = r#"
import hou
geo = hou.pwd().geometry()
assert geo.nearestPoint((1.1, 0.0, 0.0)) == 1
assert geo.nearestPoint((-3.0, 0.0, 0.0)) == 0
assert geo.nearestPoints((0.0, 0.0, 0.0), 3) == [0, 1, 2]
assert geo.nearestPoints((0.0, 0.0, 0.0), 10, 1.01) == [0, 1, 2, 3]
assert geo.nearestPoints((0.0, 0.0, 0.0), 0) == []
assert geo.pointsInRadius((0.0, 0.0, 0.0), 1.01) == [0, 1, 2, 3]
assert geo.neighbourCount((0.0, 0.0, 0.0), 1.01) == 4
assert geo.neighborCount((0.0, 0.0, 0.0), 0.5) == 1
avg = geo.averagePosition((0.0, 0.0, 0.0), 1.01)
assert abs(avg[0] - 0.25) < 1e-5 and abs(avg[1] - 0.25) < 1e-5 and abs(avg[2] - 0.25) < 1e-5
assert geo.averagePosition((10.0, 0.0, 0.0), 0.5) is None
try:
    geo.nearestPoint((1.0, 2.0))
except hou.OperationError:
    pass
else:
    raise AssertionError("a two-number position must raise OperationError")
"#;
        run_sop(script, &geometry).expect("hom point cloud queries");
        clear_context();
    }

    #[test]
    fn python_expressions_evaluate() {
        init();
        let spare = vec![("height".to_string(), 2.5)];
        assert_eq!(eval_expression("hou.frame() * 2", 25.0, &[]), Ok(50.0));
        assert_eq!(eval_expression("hou.time() + 1", 48.0, &[]), Ok(3.0));
        assert_eq!(eval_expression("ch(\"height\") + 1", 1.0, &spare), Ok(3.5));
        assert_eq!(eval_expression("$F / 5", 25.0, &[]), Ok(5.0));
        assert!(eval_expression("chs(\"height\")", 1.0, &spare).is_err());
        assert!(eval_expression("hou.nope()", 1.0, &[]).is_err());
    }

    #[test]
    fn python_expression_re_evaluates_across_frames() {
        init();
        assert_eq!(
            crate::expr::evaluate("python:hou.frame()*2", 1.0, &[]),
            Ok(2.0)
        );
        assert_eq!(
            crate::expr::evaluate("python:hou.frame()*2", 2.0, &[]),
            Ok(4.0)
        );
    }
}
