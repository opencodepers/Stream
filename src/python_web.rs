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
    pub params: Vec<(String, ParamValue)>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Context {
    pub pwd: String,
    pub nodes: Vec<NodeSnapshot>,
    pub frame: f32,
    pub start: f32,
    pub end: f32,
}

impl Context {
    pub fn empty() -> Self {
        Self {
            pwd: "/obj/python1".to_string(),
            nodes: Vec::new(),
            frame: 1.0,
            start: 1.0,
            end: 120.0,
        }
    }
}

pub fn init() {}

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

pub fn eval_expression(
    _source: &str,
    _frame: f32,
    _spare: &[(String, f32)],
) -> Result<f64, String> {
    Err(status_text())
}
