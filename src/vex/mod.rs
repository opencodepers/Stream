//! A VEX implementation: types, control flow, functions, a standard library
//! and geometry access for the Attribute Wrangle SOP.
//!
//! The language is parsed into an AST once, then interpreted for every point,
//! primitive, vertex or detail element. Attribute names are interned at parse
//! time, so the hot loop resolves `@P`, `@Cd` and custom attributes by a small
//! integer rather than a string hash. User snippets are compiled before any
//! element runs, so a syntax error never touches the geometry.

mod ast;
mod eval;
mod lexer;
mod stdlib;
mod tests;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;

use glam::{Vec2, Vec3, Vec4};

pub use ast::compile;

/// Which elements a snippet runs over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunMode {
    Points,
    Primitives,
    Vertices,
    Detail,
}

impl RunMode {
    pub fn label(self) -> &'static str {
        match self {
            RunMode::Points => "Points",
            RunMode::Primitives => "Primitives",
            RunMode::Vertices => "Vertices",
            RunMode::Detail => "Detail",
        }
    }

    pub fn from_index(index: usize) -> Self {
        match index {
            1 => RunMode::Primitives,
            2 => RunMode::Vertices,
            3 => RunMode::Detail,
            _ => RunMode::Points,
        }
    }
}

/// Values supplied to one run: the playhead and named channels for `ch()`.
#[derive(Clone, Debug, Default)]
pub struct RunContext {
    pub frame: f32,
    pub time: f32,
    pub channels: Vec<(String, f64)>,
}

/// A declared VEX type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    Int,
    Float,
    Vec2,
    Vec3,
    Vec4,
    Mat2,
    Mat3,
    Str,
    Dict,
    Array(Box<Type>),
    Auto,
    Void,
}

impl Type {
    pub fn name(&self) -> String {
        match self {
            Type::Int => "int".to_string(),
            Type::Float => "float".to_string(),
            Type::Vec2 => "vector2".to_string(),
            Type::Vec3 => "vector".to_string(),
            Type::Vec4 => "vector4".to_string(),
            Type::Mat2 => "matrix2".to_string(),
            Type::Mat3 => "matrix3".to_string(),
            Type::Str => "string".to_string(),
            Type::Dict => "dict".to_string(),
            Type::Array(inner) => format!("{}[]", inner.name()),
            Type::Auto => "auto".to_string(),
            Type::Void => "void".to_string(),
        }
    }

    pub fn is_numeric(&self) -> bool {
        matches!(
            self,
            Type::Int
                | Type::Float
                | Type::Vec2
                | Type::Vec3
                | Type::Vec4
                | Type::Mat2
                | Type::Mat3
        )
    }
}

/// A runtime VEX value. Numbers use f64 so accumulations do not drift; the
/// geometry boundary converts to f32.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f64),
    Vec2(Vec2),
    Vec3(Vec3),
    Vec4(Vec4),
    Mat2([f64; 4]),
    Mat3([f64; 9]),
    Str(String),
    Dict(BTreeMap<String, Value>),
    Array(Vec<Value>),
}

impl Value {
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Vec2(_) => "vector2",
            Value::Vec3(_) => "vector",
            Value::Vec4(_) => "vector4",
            Value::Mat2(_) => "matrix2",
            Value::Mat3(_) => "matrix3",
            Value::Str(_) => "string",
            Value::Dict(_) => "dict",
            Value::Array(_) => "array",
        }
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Value::Int(_) | Value::Float(_))
    }

    pub fn truthy(&self) -> bool {
        match self {
            Value::Int(value) => *value != 0,
            Value::Float(value) => *value != 0.0 && value.is_finite(),
            Value::Vec2(value) => value.length_squared() > 0.0,
            Value::Vec3(value) => value.length_squared() > 0.0,
            Value::Vec4(value) => value.length_squared() > 0.0,
            Value::Mat2(value) => value.iter().any(|v| *v != 0.0),
            Value::Mat3(value) => value.iter().any(|v| *v != 0.0),
            Value::Str(value) => !value.is_empty(),
            Value::Dict(value) => !value.is_empty(),
            Value::Array(value) => !value.is_empty(),
        }
    }

    pub fn as_f64(&self) -> Result<f64, String> {
        match self {
            Value::Int(value) => Ok(*value as f64),
            Value::Float(value) => Ok(*value),
            other => Err(format!("expected a number, found {}", other.type_name())),
        }
    }

    pub fn as_i64(&self) -> Result<i64, String> {
        match self {
            Value::Int(value) => Ok(*value),
            Value::Float(value) => Ok(*value as i64),
            other => Err(format!("expected an int, found {}", other.type_name())),
        }
    }

    pub fn as_vec3(&self) -> Result<Vec3, String> {
        match self {
            Value::Vec3(value) => Ok(*value),
            Value::Vec2(value) => Ok(Vec3::new(value.x, value.y, 0.0)),
            Value::Vec4(value) => Ok(Vec3::new(value.x, value.y, value.z)),
            Value::Int(value) => Ok(Vec3::splat(*value as f32)),
            Value::Float(value) => Ok(Vec3::splat(*value as f32)),
            Value::Array(items) => match items.len() {
                2 => Ok(Vec3::new(
                    items[0].as_f64()? as f32,
                    items[1].as_f64()? as f32,
                    0.0,
                )),
                3 | 4 => Ok(Vec3::new(
                    items[0].as_f64()? as f32,
                    items[1].as_f64()? as f32,
                    items[2].as_f64()? as f32,
                )),
                _ => Err("a vector needs 2, 3 or 4 numbers".to_string()),
            },
            other => Err(format!("expected a vector, found {}", other.type_name())),
        }
    }

    pub fn as_vec2(&self) -> Result<Vec2, String> {
        match self {
            Value::Vec2(value) => Ok(*value),
            Value::Vec3(value) => Ok(Vec2::new(value.x, value.y)),
            Value::Vec4(value) => Ok(Vec2::new(value.x, value.y)),
            Value::Int(value) => Ok(Vec2::splat(*value as f32)),
            Value::Float(value) => Ok(Vec2::splat(*value as f32)),
            Value::Array(items) if items.len() >= 2 => Ok(Vec2::new(
                items[0].as_f64()? as f32,
                items[1].as_f64()? as f32,
            )),
            other => Err(format!("expected a vector2, found {}", other.type_name())),
        }
    }

    pub fn as_vec4(&self) -> Result<Vec4, String> {
        match self {
            Value::Vec4(value) => Ok(*value),
            Value::Vec3(value) => Ok(Vec4::new(value.x, value.y, value.z, 0.0)),
            Value::Vec2(value) => Ok(Vec4::new(value.x, value.y, 0.0, 0.0)),
            Value::Int(value) => Ok(Vec4::splat(*value as f32)),
            Value::Float(value) => Ok(Vec4::splat(*value as f32)),
            Value::Array(items) => {
                let mut out = Vec4::ZERO;
                if let Some(value) = items.first() {
                    out.x = value.as_f64()? as f32;
                }
                if let Some(value) = items.get(1) {
                    out.y = value.as_f64()? as f32;
                }
                if let Some(value) = items.get(2) {
                    out.z = value.as_f64()? as f32;
                }
                if let Some(value) = items.get(3) {
                    out.w = value.as_f64()? as f32;
                }
                Ok(out)
            }
            other => Err(format!("expected a vector4, found {}", other.type_name())),
        }
    }

    pub fn as_str(&self) -> Result<&str, String> {
        match self {
            Value::Str(value) => Ok(value),
            other => Err(format!("expected a string, found {}", other.type_name())),
        }
    }

    pub fn as_array(&self) -> Result<&[Value], String> {
        match self {
            Value::Array(values) => Ok(values),
            other => Err(format!("expected an array, found {}", other.type_name())),
        }
    }

    /// Implicit conversion used by declarations, assignments and arguments
    /// that request a type. Returns a readable error when Houdini would not
    /// cast either.
    pub fn coerce(self, ty: &Type) -> Result<Value, String> {
        match ty {
            Type::Auto | Type::Void => Ok(self),
            Type::Int => match self {
                Value::Int(value) => Ok(Value::Int(value)),
                Value::Float(value) => Ok(Value::Int(value.trunc() as i64)),
                Value::Str(value) => value
                    .trim()
                    .parse::<i64>()
                    .map(Value::Int)
                    .map_err(|_| format!("cannot cast string {value:?} to int")),
                other => Err(format!("cannot cast {} to int", other.type_name())),
            },
            Type::Float => match self {
                Value::Int(value) => Ok(Value::Float(value as f64)),
                Value::Float(value) => Ok(Value::Float(value)),
                Value::Str(value) => value
                    .trim()
                    .parse::<f64>()
                    .map(Value::Float)
                    .map_err(|_| format!("cannot cast string {value:?} to float")),
                other => Err(format!("cannot cast {} to float", other.type_name())),
            },
            Type::Vec2 => self.as_vec2().map(Value::Vec2),
            Type::Vec3 => self.as_vec3().map(Value::Vec3),
            Type::Vec4 => self.as_vec4().map(Value::Vec4),
            Type::Mat2 => match self {
                Value::Mat2(value) => Ok(Value::Mat2(value)),
                Value::Array(items) if items.len() == 4 => {
                    let mut out = [0.0; 4];
                    for (slot, item) in out.iter_mut().zip(items) {
                        *slot = item.as_f64()?;
                    }
                    Ok(Value::Mat2(out))
                }
                other => Err(format!("cannot cast {} to matrix2", other.type_name())),
            },
            Type::Mat3 => match self {
                Value::Mat3(value) => Ok(Value::Mat3(value)),
                Value::Array(items) if items.len() == 9 => {
                    let mut out = [0.0; 9];
                    for (slot, item) in out.iter_mut().zip(items) {
                        *slot = item.as_f64()?;
                    }
                    Ok(Value::Mat3(out))
                }
                other => Err(format!("cannot cast {} to matrix3", other.type_name())),
            },
            Type::Str => match self {
                Value::Str(value) => Ok(Value::Str(value)),
                Value::Int(value) => Ok(Value::Str(value.to_string())),
                Value::Float(value) => Ok(Value::Str(format!("{value}"))),
                other => Err(format!("cannot cast {} to string", other.type_name())),
            },
            Type::Dict => match self {
                Value::Dict(value) => Ok(Value::Dict(value)),
                other => Err(format!("cannot cast {} to dict", other.type_name())),
            },
            Type::Array(inner) => match self {
                Value::Array(items) => Ok(Value::Array(
                    items
                        .into_iter()
                        .map(|item| item.coerce(inner))
                        .collect::<Result<Vec<_>, _>>()?,
                )),
                other => Err(format!("cannot cast {} to array", other.type_name())),
            },
        }
    }
}

/// A VEX error. Compile errors carry a line and column; runtime errors carry
/// the node title and the element index.
#[derive(Clone, Debug, PartialEq)]
pub enum VexError {
    Compile {
        message: String,
        line: usize,
        column: usize,
    },
    Runtime {
        message: String,
        node: String,
        element: Option<usize>,
    },
}

impl VexError {
    pub fn compile(message: impl Into<String>, line: usize, column: usize) -> Self {
        VexError::Compile {
            message: message.into(),
            line,
            column,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            VexError::Compile { message, .. } | VexError::Runtime { message, .. } => message,
        }
    }
}

impl fmt::Display for VexError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VexError::Compile {
                message,
                line,
                column,
            } => write!(formatter, "line {line}, column {column}: {message}"),
            VexError::Runtime {
                message,
                node,
                element,
            } => match element {
                Some(element) => write!(formatter, "{node}, element {element}: {message}"),
                None => write!(formatter, "{node}: {message}"),
            },
        }
    }
}

thread_local! {
    static FRAME: Cell<f32> = Cell::new(1.0);
    static CHANNELS: RefCell<Vec<(String, f64)>> = const { RefCell::new(Vec::new()) };
    static NODE_NAME: RefCell<String> = const { RefCell::new(String::new()) };
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Set the frame used by `@Frame`, `@Time` and `ch()` on the next run.
pub fn set_frame(frame: f32) {
    FRAME.with(|slot| slot.set(frame));
}

/// Set the named channels read by `ch()`, `chf()`, `chv()`, `chi()` and
/// `chiramp()`. The app fills this with the node's spare parameters.
pub fn set_channels(channels: &[(String, f32)]) {
    CHANNELS.with(|slot| {
        *slot.borrow_mut() = channels
            .iter()
            .map(|(name, value)| (name.clone(), *value as f64))
            .collect();
    });
}

/// Name the node in runtime errors.
pub fn set_node_name(name: &str) {
    NODE_NAME.with(|slot| *slot.borrow_mut() = name.to_string());
}

/// The last runtime error from a wrangle, for the parameter pane.
pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|slot| slot.borrow().clone())
}

pub(crate) fn clear_last_error() {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = None);
}

pub(crate) fn record_error(error: &VexError) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(error.to_string()));
}

fn node_name() -> String {
    NODE_NAME.with(|slot| {
        let name = slot.borrow();
        if name.is_empty() {
            "vex".to_string()
        } else {
            name.clone()
        }
    })
}

fn current_frame() -> f32 {
    FRAME.with(|slot| slot.get())
}

fn current_channels() -> Vec<(String, f64)> {
    CHANNELS.with(|slot| slot.borrow().clone())
}

/// Compile and run a snippet over points with default context.
pub fn run(
    source: &str,
    geometry: &crate::geometry::Geometry,
) -> (crate::geometry::Geometry, Option<String>) {
    let context = RunContext {
        frame: current_frame(),
        time: current_frame() / 24.0,
        channels: current_channels(),
    };
    match run_with(source, geometry, RunMode::Points, &context) {
        Ok(geometry) => {
            clear_last_error();
            (geometry, None)
        }
        Err(error) => {
            record_error(&error);
            (geometry.clone(), Some(error.to_string()))
        }
    }
}

/// Compile and run a snippet over the chosen elements with the current frame
/// and spare channels. The app calls this from the wrangle node.
pub fn run_mode(
    source: &str,
    geometry: &crate::geometry::Geometry,
    mode: RunMode,
) -> Result<crate::geometry::Geometry, VexError> {
    let frame = current_frame();
    let context = RunContext {
        frame,
        time: frame / 24.0,
        channels: current_channels(),
    };
    let result = run_with(source, geometry, mode, &context);
    match &result {
        Ok(_) => clear_last_error(),
        Err(error) => record_error(error),
    }
    result
}

/// Compile and run a snippet over the chosen elements.
pub fn run_with(
    source: &str,
    geometry: &crate::geometry::Geometry,
    mode: RunMode,
    context: &RunContext,
) -> Result<crate::geometry::Geometry, VexError> {
    let program = compile(source)?;
    eval::run_program(&program, geometry, mode, context, &node_name())
}
