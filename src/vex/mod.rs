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
mod pointcloud;
mod stdlib;
#[cfg(test)]
mod tests;
mod vm;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::rc::Rc;

use glam::{Vec2, Vec3, Vec4};

use ast::Stmt;
pub use ast::compile;

/// Take the latest missing or bad texture error recorded by a VEX texture call.
pub fn take_texture_error() -> Option<String> {
    stdlib::take_texture_error()
}

/// Which elements a snippet runs over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunMode {
    Points,
    Primitives,
    Vertices,
    Detail,
}

impl RunMode {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => RunMode::Primitives,
            2 => RunMode::Vertices,
            3 => RunMode::Detail,
            _ => RunMode::Points,
        }
    }
}

/// The sample position inside a CHOP cook, used by `$C`, `$NC`, `$V` and by
/// runtime errors that name the failing sample.
#[derive(Clone, Copy, Debug)]
pub struct ChopSample {
    pub index: usize,
    pub count: usize,
    pub rate: f32,
}

/// The pixel position inside a COP cook, used by `$X`, `$Y`, `$W`, `$H`,
/// `$U` and `$V`, and by `@input` in a VEX Filter COP.
#[derive(Clone, Copy, Debug)]
pub struct CopSample {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// The original input pixel, when the node is a VEX Filter.
    pub input: Option<[f32; 4]>,
}

/// Values supplied to one run: the playhead and named channels for `ch()`.
#[derive(Clone, Debug, Default)]
pub struct RunContext {
    pub frame: f32,
    pub time: f32,
    pub channels: Vec<(String, f64)>,
    /// Present only in a CHOP cook.
    pub chop: Option<ChopSample>,
    /// Present only in a COP cook.
    pub cop: Option<CopSample>,
    /// Scalar ramp stops sorted by position, sampled by `chramp(t)`.
    pub ramp: Vec<(f32, f32)>,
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
    /// A user-defined struct, by name.
    Struct(String),
    Array(Box<Type>),
    Auto,
    Void,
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
    /// A struct value: the type name and its fields in declaration order.
    Struct(String, BTreeMap<String, Value>),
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
            Value::Struct(_, _) => "struct",
            Value::Array(_) => "array",
        }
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
            Value::Struct(_, fields) => !fields.is_empty(),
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
            Type::Struct(name) => match self {
                Value::Struct(found, fields) if &found == name => Ok(Value::Struct(found, fields)),
                other => Err(format!("cannot cast {} to {name}", other.type_name())),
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

    #[cfg(test)]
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
    static RAMP: RefCell<Vec<(f32, f32)>> = const { RefCell::new(Vec::new()) };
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

thread_local! {
    static BYTECODE_OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Force the bytecode engine on or off for this thread. Clear the override to
/// follow the `STREAM_VEX_BYTECODE` / `STREAM_VEX_VM` environment variable.
pub fn set_bytecode_enabled(enabled: bool) {
    BYTECODE_OVERRIDE.with(|slot| slot.set(Some(enabled)));
}

/// Follow the environment variable again after a thread override.
pub fn clear_bytecode_override() {
    BYTECODE_OVERRIDE.with(|slot| slot.set(None));
}

fn env_flag(name: &str) -> bool {
    match std::env::var(name) {
        Ok(value) => {
            let value = value.trim().to_ascii_lowercase();
            !value.is_empty() && !matches!(value.as_str(), "0" | "false" | "off" | "no")
        }
        Err(_) => false,
    }
}

/// Whether VEX runs should use the bytecode machine. The interpreter is the
/// default. Set `STREAM_VEX_BYTECODE=1` or `STREAM_VEX_VM=1`, or call
/// [`set_bytecode_enabled`].
pub fn bytecode_enabled() -> bool {
    BYTECODE_OVERRIDE
        .with(|slot| slot.get())
        .unwrap_or_else(|| env_flag("STREAM_VEX_BYTECODE") || env_flag("STREAM_VEX_VM"))
}

/// Print the register bytecode for a VEX snippet as readable disassembly.
pub fn disassemble(source: &str) -> Result<String, VexError> {
    let program = compile_cached(source)?;
    Ok(program
        .bytecode
        .as_ref()
        .map(|bytecode| bytecode.disassemble())
        .unwrap_or_default())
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

/// The time in seconds at the current frame, used by `$T` in a COP cook.
pub fn current_time() -> f32 {
    current_frame() / 24.0
}

fn current_channels() -> Vec<(String, f64)> {
    CHANNELS.with(|slot| slot.borrow().clone())
}

/// Set the scalar ramp sampled by `chramp(t)` on the next run. The nodes that
/// carry a ramp parameter call this before they cook their VEX snippet.
pub fn set_ramp(stops: &[(f32, f32)]) {
    RAMP.with(|slot| *slot.borrow_mut() = stops.to_vec());
}

fn current_ramp() -> Vec<(f32, f32)> {
    RAMP.with(|slot| slot.borrow().clone())
}

/// Sample a scalar ramp at `t`: linear between stops, constant before the first
/// and after the last. An empty ramp returns `t` unchanged.
pub fn sample_ramp(stops: &[(f32, f32)], t: f32) -> f32 {
    if stops.is_empty() {
        return t;
    }
    let mut sorted: Vec<(f32, f32)> = stops.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    if t <= sorted[0].0 {
        return sorted[0].1;
    }
    for pair in sorted.windows(2) {
        let (p0, v0) = pair[0];
        let (p1, v1) = pair[1];
        if t <= p1 {
            let span = p1 - p0;
            let blend = if span.abs() < 1e-6 {
                0.0
            } else {
                (t - p0) / span
            };
            return v0 + (v1 - v0) * blend;
        }
    }
    sorted[sorted.len() - 1].1
}

/// The result of one CVEX run: the geometry after every point ran, plus the
/// first runtime error, written as `run N: <message>`. A failed point keeps its
/// original values; the other points still run.
#[derive(Clone, Debug)]
pub struct CvexRun {
    pub geometry: crate::geometry::Geometry,
    pub error: Option<String>,
}

/// A compiled CVEX snippet. Compile it once, then call [`CvexProgram::run`]
/// many times; a run only interprets the cached tree.
pub struct CvexProgram {
    program: Rc<ast::Program>,
    node: String,
}

impl CvexProgram {
    pub fn compile(source: &str) -> Result<CvexProgram, VexError> {
        Ok(CvexProgram {
            program: compile_cached(source)?,
            node: "CVEX".to_string(),
        })
    }

    /// Run over the points of `geometry`. With `surface` set, the geometry is
    /// the surface input: `@uv` is made from the bounds when it is missing.
    pub fn run(&self, geometry: &crate::geometry::Geometry, surface: bool) -> CvexRun {
        let frame = current_frame();
        let context = RunContext {
            frame,
            time: frame / 24.0,
            channels: current_channels(),
            chop: None,
            cop: None,
            ramp: current_ramp(),
        };
        eval::run_cvex_program(&self.program, geometry, surface, &context, &self.node)
    }

    /// Run the compiled program at chosen point indices on a prepared output
    /// geometry, calling `entry` when it names a user function. The fur runner
    /// in `src/cvex.rs` builds the fur attributes and calls this once per cook.
    pub fn run_fur_prepared(
        &self,
        input: &crate::geometry::Geometry,
        out: crate::geometry::Geometry,
        elements: &[usize],
        entry: &str,
    ) -> CvexRun {
        let frame = current_frame();
        let context = RunContext {
            frame,
            time: frame / 24.0,
            channels: current_channels(),
            chop: None,
            cop: None,
            ramp: current_ramp(),
        };
        eval::run_cvex_fur_program(
            &self.program,
            input,
            out,
            elements,
            entry,
            &context,
            &self.node,
        )
    }
}

/// One shading point fed to a VEX surface or displacement shader.
#[derive(Clone, Debug)]
pub struct SurfaceInput {
    pub position: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
    pub uv2: Vec2,
    pub tangent: Vec3,
    pub bitangent: Vec3,
    pub view: Vec3,
    pub light: Vec3,
    pub color: Vec3,
}

impl Default for SurfaceInput {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            normal: Vec3::Y,
            uv: Vec2::ZERO,
            uv2: Vec2::ZERO,
            tangent: Vec3::X,
            bitangent: Vec3::Z,
            view: Vec3::Z,
            light: Vec3::Y,
            color: Vec3::splat(0.8),
        }
    }
}

/// The point values after a surface or displacement snippet ran. Missing
/// outputs keep the plain diffuse defaults: `refl = 0`, `rough = 1`,
/// `emit = 0`, `alpha = 1`.
#[derive(Clone, Debug)]
pub struct SurfaceSample {
    pub position: Vec3,
    pub normal: Vec3,
    pub color: Vec3,
    pub refl: f32,
    pub rough: f32,
    pub emit: Vec3,
    pub alpha: f32,
}

/// A compiled VEX surface or displacement shader. The snippet uses the same
/// parser, cache and interpreter as every other VEX node; one point is set up
/// per shading sample with `@P`, `@N`, `@uv`, `@I`, `@L` and `@Cd`.
#[derive(Clone)]
pub struct SurfaceProgram {
    program: Rc<ast::Program>,
    node: String,
}

impl fmt::Debug for SurfaceProgram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SurfaceProgram")
            .field("node", &self.node)
            .finish()
    }
}

impl SurfaceProgram {
    pub fn compile(source: &str, node: &str) -> Result<SurfaceProgram, VexError> {
        Ok(SurfaceProgram {
            program: compile_cached(source)?,
            node: node.to_string(),
        })
    }

    pub fn run(&self, input: &SurfaceInput) -> Result<SurfaceSample, VexError> {
        let frame = current_frame();
        let context = RunContext {
            frame,
            time: frame / 24.0,
            channels: current_channels(),
            chop: None,
            cop: None,
            ramp: current_ramp(),
        };
        eval::run_surface_program(&self.program, input, &context, &self.node)
    }
}

/// One shading point fed to a VEX light or shadow snippet.
#[derive(Clone, Debug)]
pub struct LightInput {
    pub point: Vec3,
    pub normal: Vec3,
    pub to_light: Vec3,
    pub distance: f32,
    pub light_position: Vec3,
    pub color: Vec3,
    pub intensity: f32,
    /// Default shadow test result: 0 lit, 1 blocked. Starts `@shadow` and
    /// `@alpha` so a snippet that changes nothing keeps the default shadows.
    pub shadow: f32,
    /// Default spot cone falloff: 1 inside, 0 outside.
    pub cone: f32,
    pub ray_depth: f32,
}

impl Default for LightInput {
    fn default() -> Self {
        Self {
            point: Vec3::ZERO,
            normal: Vec3::Y,
            to_light: Vec3::Y,
            distance: 1.0,
            light_position: Vec3::ZERO,
            color: Vec3::ONE,
            intensity: 1.0,
            shadow: 0.0,
            cone: 1.0,
            ray_depth: 0.0,
        }
    }
}

/// The values after a VEX light or shadow snippet ran.
#[derive(Clone, Debug)]
pub struct LightSample {
    pub color: Vec3,
    pub intensity: f32,
    /// Shadow strength output: 0 no shadow, 1 full shadow.
    pub alpha: f32,
    /// Spot cone falloff output: 0 none, 1 full.
    pub cone: f32,
    /// Shadow shader output: 0 fully lit, 1 fully dark.
    pub shadow: f32,
}

/// A compiled VEX light or shadow snippet. It uses the same parser, cache and
/// interpreter as every other VEX node; one point is set up per light sample.
#[derive(Clone)]
pub struct LightProgram {
    program: Rc<ast::Program>,
    node: String,
}

impl fmt::Debug for LightProgram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LightProgram")
            .field("node", &self.node)
            .finish()
    }
}

impl LightProgram {
    pub fn compile(source: &str, node: &str) -> Result<LightProgram, VexError> {
        Ok(LightProgram {
            program: compile_cached(source)?,
            node: node.to_string(),
        })
    }

    pub fn run(&self, input: &LightInput) -> Result<LightSample, VexError> {
        let frame = current_frame();
        let context = RunContext {
            frame,
            time: frame / 24.0,
            channels: current_channels(),
            chop: None,
            cop: None,
            ramp: current_ramp(),
        };
        eval::run_light_program(&self.program, input, &context, &self.node)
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
        chop: None,
        cop: None,
        ramp: current_ramp(),
    };
    let result = run_with(source, geometry, mode, &context);
    match &result {
        Ok(_) => clear_last_error(),
        Err(error) => record_error(error),
    }
    result
}

/// Settings for one VEX CHOP cook.
#[derive(Clone, Debug)]
pub struct ChopRun<'a> {
    pub rate: f32,
    pub fps: f32,
    pub start: f32,
    pub count: usize,
    pub node: &'a str,
}

// `node` names the snippet in errors; the CHOP runner sets it to VEX CHOP.

/// Run a VEX COP snippet over every pixel. With no input pixels this is a VEX
/// Generator; with input pixels it is a VEX Filter. Each pixel starts with its
/// input colour and alpha in `@Cd` and `@A`, and the filter also exposes the
/// original input pixel in `@input`. The result is one RGBA pixel per input,
/// row major, and a failed snippet returns no pixels so the input is unchanged.
pub fn run_cop(
    source: &str,
    width: u32,
    height: u32,
    input: Option<&[[f32; 4]]>,
    time: f32,
    node: &str,
) -> Result<Vec<[f32; 4]>, VexError> {
    let width = width.max(1);
    let height = height.max(1);
    let program = compile_cached(source)?;
    eval::run_cop_program(&program, width, height, input, time, node)
}

fn chop_compile_error(error: VexError, offset: usize) -> VexError {
    match error {
        VexError::Compile {
            message,
            line,
            column,
        } if offset > 0 && line > offset => VexError::Compile {
            message,
            line: line - offset,
            column,
        },
        other => other,
    }
}

/// Run a VEX CHOP over every sample of its range. The channel declaration line
/// declares the output channels; the VEXpression runs once per sample and can
/// read the input channels by name (or with `$name` / `ch("name")`) and assign
/// declared or input channels. Input channels stay in the output, and a
/// declared channel with the same name replaces it. An error returns no
/// channels, so upstream channels are never changed by a failed snippet.
pub fn run_chop(
    declarations: &str,
    expression: &str,
    inputs: &[(String, Vec<f32>)],
    settings: &ChopRun,
) -> Result<Vec<(String, Vec<f32>)>, VexError> {
    let declaration_program = compile(declarations)?;
    let mut declared: Vec<String> = Vec::new();
    for statement in &declaration_program.statements {
        match statement {
            Stmt::VarDecl { ty, name, .. } => {
                if !matches!(ty, Type::Float | Type::Int) {
                    return Err(VexError::compile(
                        format!("channel {name} must be float or int"),
                        1,
                        1,
                    ));
                }
                if declared.contains(name) {
                    return Err(VexError::compile(
                        format!("channel {name} is declared twice"),
                        1,
                        1,
                    ));
                }
                declared.push(name.clone());
            }
            _ => {
                return Err(VexError::compile(
                    "the channel declaration line may contain only channel declarations",
                    1,
                    1,
                ));
            }
        }
    }
    let mut source = declarations.to_string();
    if !source.is_empty() && !source.ends_with('\n') {
        source.push('\n');
    }
    let offset = source.matches('\n').count();
    source.push_str(expression);
    let program = compile_cached(&source).map_err(|error| chop_compile_error(error, offset))?;
    let mut outputs: Vec<String> = inputs.iter().map(|(name, _)| name.clone()).collect();
    for name in &declared {
        if !outputs.contains(name) {
            outputs.push(name.clone());
        }
    }
    if outputs.is_empty() {
        return Err(VexError::compile(
            "VEX CHOP declares no channels; add a channel line such as float out1 = sin($T * 6.2832);",
            1,
            1,
        ));
    }
    eval::run_chop_program(&program, inputs, &outputs, settings)
}

/// Compile and run a snippet over the voxels of every volume in `geometry`.
/// Each volume field is bound as `@<field>` and writes go back to the grid.
pub fn run_volumes(
    source: &str,
    geometry: &crate::geometry::Geometry,
) -> Result<crate::geometry::Geometry, VexError> {
    let frame = current_frame();
    let context = RunContext {
        frame,
        time: frame / 24.0,
        channels: current_channels(),
        chop: None,
        cop: None,
        ramp: current_ramp(),
    };
    let program = compile_cached(source)?;
    let result = eval::run_volume_program(&program, geometry, &context, &node_name());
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
    let program = compile_cached(source)?;
    eval::run_program(&program, geometry, mode, context, &node_name())
}

/// Compile and run a snippet over the elements selected by `group` (a group
/// name, wildcard pattern, index range or empty for every element). Elements
/// outside the group keep their input values.
pub fn run_mode_in_group(
    source: &str,
    geometry: &crate::geometry::Geometry,
    mode: RunMode,
    group: &str,
) -> Result<crate::geometry::Geometry, VexError> {
    let frame = current_frame();
    let context = RunContext {
        frame,
        time: frame / 24.0,
        channels: current_channels(),
        chop: None,
        cop: None,
        ramp: current_ramp(),
    };
    let program = compile_cached(source)?;
    let result = eval::run_program_group(&program, geometry, mode, group, &context, &node_name());
    match &result {
        Ok(_) => clear_last_error(),
        Err(error) => record_error(error),
    }
    result
}

/// Compile and run a group predicate over the chosen elements. Each element is
/// true when the snippet assigns a non-zero `@group` or leaves a truthy
/// expression statement (such as `@height > 0.5`).
pub fn group_expression(
    source: &str,
    geometry: &crate::geometry::Geometry,
    mode: RunMode,
) -> Result<Vec<bool>, VexError> {
    let frame = current_frame();
    let context = RunContext {
        frame,
        time: frame / 24.0,
        channels: current_channels(),
        chop: None,
        cop: None,
        ramp: current_ramp(),
    };
    let program = compile_cached(source)?;
    let result = eval::run_group_predicate(&program, geometry, mode, &context, &node_name());
    match &result {
        Ok(_) => clear_last_error(),
        Err(error) => record_error(error),
    }
    result
}

thread_local! {
    static COMPILED: RefCell<HashMap<String, Rc<ast::Program>>> = RefCell::new(HashMap::new());
}

const COMPILED_LIMIT: usize = 128;

#[cfg(test)]
thread_local! {
    static PARSES: Cell<usize> = const { Cell::new(0) };
}

/// Parsed programs, kept by source text. A wrangle parses its snippet once and
/// every later cook reuses the tree. The cache is per thread because `Program`
/// is not `Send`, and it clears when it reaches the limit.
fn compile_cached(source: &str) -> Result<Rc<ast::Program>, VexError> {
    if let Some(program) = COMPILED.with(|cache| cache.borrow().get(source).cloned()) {
        return Ok(program);
    }
    #[cfg(test)]
    PARSES.with(|count| count.set(count.get() + 1));
    let program = Rc::new(compile(source)?);
    COMPILED.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= COMPILED_LIMIT {
            cache.clear();
        }
        cache.insert(source.to_string(), Rc::clone(&program));
    });
    Ok(program)
}

/// How many times this thread parsed a snippet, for the cache test.
#[cfg(test)]
pub(crate) fn parse_count() -> usize {
    PARSES.with(|count| count.get())
}

/// Empty the per-thread program cache and its parse counter.
#[cfg(test)]
pub(crate) fn clear_compiled() {
    COMPILED.with(|cache| cache.borrow_mut().clear());
    PARSES.with(|count| count.set(0));
}
