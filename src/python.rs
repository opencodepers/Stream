//! Embedded CPython through pyo3.
//!
//! The interpreter is initialised once at start. `hou` is a real Python module
//! (`src/hou.py`) loaded into `sys.modules`; the Rust side only supplies the
//! current node, a node snapshot and the geometry, and converts geometry back.
//! If Python cannot start, the app keeps running and every Python node and
//! expression reports the reason instead of panicking.

use std::cell::RefCell;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, OnceLock};

use glam::Vec3;
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyDict, PyList, PyModule};

use crate::geometry::Geometry;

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
    pub params: Vec<(String, ParamValue)>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Context {
    pub pwd: String,
    pub nodes: Vec<NodeSnapshot>,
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
            params: Vec::new(),
            inputs: Vec::new(),
            outputs: vec!["/obj".to_string()],
            errors: Vec::new(),
        };
        let obj = NodeSnapshot {
            name: "obj".to_string(),
            path: "/obj".to_string(),
            kind: "obj".to_string(),
            params: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            errors: Vec::new(),
        };
        let pwd = NodeSnapshot {
            name: "python1".to_string(),
            path: "/obj/python1".to_string(),
            kind: "Python SOP".to_string(),
            params: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            errors: Vec::new(),
        };
        Self {
            pwd: "/obj/python1".to_string(),
            nodes: vec![root, obj, pwd],
            frame: 1.0,
            start: 1.0,
            end: 120.0,
        }
    }
}

struct Status {
    version: Option<String>,
    error: Option<String>,
}

static STATUS: OnceLock<Status> = OnceLock::new();
static HOU: OnceLock<Py<PyModule>> = OnceLock::new();

/// `hou` keeps the current geometry, node and frame in module globals, and
/// CPython can switch to another thread between bytecodes. Without this lock
/// two cooks that run at the same time swap that state and read the wrong
/// geometry. Every call that enters `hou` takes it.
static HOU_LOCK: Mutex<()> = Mutex::new(());

fn lock_hou() -> MutexGuard<'static, ()> {
    HOU_LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
}

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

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
        pyo3::prepare_freethreaded_python();
        Python::with_gil(|py| match load_hou(py) {
            Ok(module) => {
                if let Ok(sys) = py.import("sys") {
                    if let Ok(modules) = sys.getattr("modules") {
                        let _ = modules.set_item("hou", &module);
                    }
                }
                let version = sys_version(py).unwrap_or_else(|error| format!("unknown ({error})"));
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
    PyModule::from_code(py, &code, &file, &name)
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

/// Run a Python SOP script once. The returned geometry replaces the input.
pub fn run_sop(script: &str, geometry: &Geometry) -> Result<Geometry, String> {
    if !available() {
        return Err(status_text());
    }
    let context = current_context();
    let _guard = lock_hou();
    Python::with_gil(|py| {
        let module = module(py).map_err(python_error)?;
        let state = PyDict::new(py);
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
    value.set_item("outputs", node.outputs.clone())?;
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

fn geometry_to_py<'py>(py: Python<'py>, geometry: &Geometry) -> PyResult<Bound<'py, PyDict>> {
    let data = PyDict::new(py);
    let positions = PyList::empty(py);
    for position in &geometry.positions {
        positions.append((position.x, position.y, position.z))?;
    }
    data.set_item("positions", positions)?;
    data.set_item("indices", geometry.indices.clone())?;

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
    for (name, values) in &geometry.attributes.arrays {
        push_array_list(py, &point, name, values)?;
    }
    for (name, values) in &geometry.attributes.vector_arrays {
        push_vector_array_list(py, &point, name, values)?;
    }
    attrs.set_item("point", point)?;

    for (owner, attributes) in [
        ("prim", &geometry.prim_attributes),
        ("vertex", &geometry.vertex_attributes),
        ("detail", &geometry.detail_attributes),
    ] {
        let table = PyDict::new(py);
        for (name, values) in &attributes.floats {
            push_float_list(py, &table, name, values)?;
        }
        for (name, values) in &attributes.vectors {
            push_vector_list(py, &table, name, values)?;
        }
        for (name, values) in &attributes.arrays {
            push_array_list(py, &table, name, values)?;
        }
        for (name, values) in &attributes.vector_arrays {
            push_vector_array_list(py, &table, name, values)?;
        }
        attrs.set_item(owner, table)?;
    }
    data.set_item("attrs", attrs)?;
    Ok(data)
}

enum Column {
    Float(Vec<f32>),
    Vector(Vec<Vec3>),
    Array(Vec<Vec<f32>>),
    VectorArray(Vec<Vec<Vec3>>),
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
    let table = value.downcast::<PyDict>()?;
    let kind: String = table
        .get_item("kind")?
        .ok_or_else(|| pyo3::exceptions::PyValueError::new_err("attribute has no kind"))?
        .extract()?;
    let values = table
        .get_item("values")?
        .ok_or_else(|| pyo3::exceptions::PyValueError::new_err("attribute has no values"))?;
    let items = values.downcast::<PyList>()?;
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
            let first_row = first.downcast::<PyList>()?;
            let is_vector = first_row.len() > 0
                && (first_row.get_item(0)?.downcast::<PyList>().is_ok()
                    || first_row
                        .get_item(0)?
                        .downcast::<pyo3::types::PyTuple>()
                        .is_ok());
            if is_vector {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    let row = item.downcast::<PyList>()?;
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
        _ => Ok(Column::Float(read_floats(items)?)),
    }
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
    let data = data.downcast::<PyDict>().map_err(|e| e.to_string())?;
    let mut out = input.clone();
    if let Some(positions) = data.get_item("positions").map_err(|e| e.to_string())? {
        let items = positions.downcast::<PyList>().map_err(|e| e.to_string())?;
        let mut values = Vec::with_capacity(items.len());
        for item in items {
            values.push(extract_vec3(&item).map_err(|e| e.to_string())?);
        }
        out.positions = values;
    }
    if let Some(indices) = data.get_item("indices").map_err(|e| e.to_string())? {
        out.indices = indices.extract().map_err(|e| e.to_string())?;
    }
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
    let attrs = attrs.downcast::<PyDict>().map_err(|e| e.to_string())?;
    for (owner, table) in attrs.iter() {
        let owner: String = owner.extract().map_err(|e| e.to_string())?;
        let table = table.downcast::<PyDict>().map_err(|e| e.to_string())?;
        for (name, value) in table.iter() {
            let name: String = name.extract().map_err(|e| e.to_string())?;
            let column = read_column(&value).map_err(|e| e.to_string())?;
            match owner.as_str() {
                "point" => match column {
                    Column::Float(values) if name == "pscale" => out.pscale = values,
                    Column::Vector(values) if name == "Cd" => out.colors = values,
                    Column::Vector(values) if name == "N" => out.normals = values,
                    Column::Float(values) => {
                        out.attributes.floats.insert(name, values);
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
                },
                "prim" => match column {
                    Column::Float(values) => {
                        out.prim_attributes.floats.insert(name, values);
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
                },
                "vertex" => match column {
                    Column::Float(values) => {
                        out.vertex_attributes.floats.insert(name, values);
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
                },
                "detail" => match column {
                    Column::Float(values) => {
                        out.detail_attributes.floats.insert(name, values);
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
                },
                _ => {}
            }
        }
    }
    Ok(out)
}

/// Evaluate a parameter expression that uses `hou.`, `ch()` or `chs()`.
pub fn eval_expression(source: &str, frame: f32, spare: &[(String, f32)]) -> Result<f64, String> {
    if !available() {
        return Err(status_text());
    }
    let _guard = lock_hou();
    Python::with_gil(|py| {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attributes::Attributes;
    use std::fs;
    use std::path::PathBuf;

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
                params: Vec::new(),
                inputs: Vec::new(),
                outputs: vec!["/obj".to_string()],
                errors: Vec::new(),
            },
            NodeSnapshot {
                name: "obj".to_string(),
                path: "/obj".to_string(),
                kind: "obj".to_string(),
                params: Vec::new(),
                inputs: Vec::new(),
                outputs: Vec::new(),
                errors: Vec::new(),
            },
            NodeSnapshot {
                name: "grid".to_string(),
                path: "/obj/grid".to_string(),
                kind: "Grid".to_string(),
                params: vec![
                    ("Rows".to_string(), ParamValue::Int(2)),
                    ("Size".to_string(), ParamValue::Vec3([1.0, 0.0, 1.0])),
                ],
                inputs: Vec::new(),
                outputs: vec!["/obj/python1".to_string()],
                errors: Vec::new(),
            },
            NodeSnapshot {
                name: "xform".to_string(),
                path: "/obj/xform".to_string(),
                kind: "Transform".to_string(),
                params: vec![("Translate".to_string(), ParamValue::Vec3([4.0, 5.0, 6.0]))],
                inputs: vec!["/obj/python1".to_string()],
                outputs: Vec::new(),
                errors: Vec::new(),
            },
            NodeSnapshot {
                name: "python1".to_string(),
                path: "/obj/python1".to_string(),
                kind: "Python".to_string(),
                params: vec![
                    ("Amount".to_string(), ParamValue::Float(1.5)),
                    ("Label".to_string(), ParamValue::Text("hello".to_string())),
                    ("Translate".to_string(), ParamValue::Vec3([1.0, 2.0, 3.0])),
                ],
                inputs: vec!["/obj/grid".to_string()],
                outputs: vec!["/obj/xform".to_string()],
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
