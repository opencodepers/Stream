//! The SOP node library: data driven definitions, parameters, keyframed
//! parameters and the pure geometry operator behind every node type.
//!
//! Each node type publishes a static `NodeDef`: a category, an input list, a
//! parameter schema (label, range, default) and an evaluation function. The
//! inspector builds itself from the schema, which means a new operator only
//! needs its parameters and its operator written once.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use glam::{Mat4, Vec2, Vec3};
use noise::NoiseFn;
use serde::{Deserialize, Serialize};

use crate::anim::{self, Anim, Channel};
use crate::attributes;
use crate::geometry::{self, Geometry, MAX_POINTS};
use crate::text;
use crate::theme;

// ---- node kinds ---------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NodeKind {
    File,
    Box,
    Sphere,
    Grid,
    Torus,
    Tube,
    Cone,
    Circle,
    Line,
    Path,
    Font,
    Platonic,
    Camera,
    Light,
    Transform,
    Mountain,
    Noise,
    Twist,
    Bend,
    Taper,
    Color,
    Normal,
    Subdivide,
    Smooth,
    Mirror,
    Attribute,
    AttributeAdjust,
    GroupCreate,
    Resample,
    Carve,
    Reverse,
    Delete,
    Fuse,
    Peak,
    CopyAndTransform,
    UvProject,
    AttributeDelete,
    AttributeRename,
    AttributeNoise,
    AttributeWrangle,
    AttributeCopy,
    Measure,
    Sort,
    GroupCombine,
    AttributeTransfer,
    Clip,
    GroupExpand,
    Divide,
    PolyReduce,
    PolyCap,
    PolyExtrude,
    Capsule,
    Add,
    Clean,
    AttributeBlur,
    GroupRename,
    GroupDelete,
    GroupCopy,
    Enumerate,
    Boolean,
    Merge,
    CopyToPoints,
    Scatter,
    Switch,
    Null,
    Blast,
    Sweep,
    Extrude,
    /// Voxel remesh: rebuild the surface from an occupancy grid.
    Remesh,
    /// Chamfer every edge with an inset ring.
    PolyBevel,
    /// Collapse short selected edges to simplify the mesh.
    Dissolve,
    /// Harmonic UV unwrap into a vector attribute.
    UvUnwrap,
    /// Houdini's For-Each: run a child network once per point, primitive or
    /// connected piece and merge the results.
    ForEach,
    /// A node that owns a child SOP network, Houdini's Subnet.
    Subnet,
    /// The parent Subnet's input inside the child network.
    SubnetInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Generator,
    Modifier,
    Combiner,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Generator => "generator",
            Category::Modifier => "modifier",
            Category::Combiner => "combiner",
        }
    }
}

impl NodeKind {
    pub const ALL: [NodeKind; 74] = [
        NodeKind::File,
        NodeKind::Box,
        NodeKind::Sphere,
        NodeKind::Grid,
        NodeKind::Torus,
        NodeKind::Tube,
        NodeKind::Cone,
        NodeKind::Circle,
        NodeKind::Line,
        NodeKind::Path,
        NodeKind::Font,
        NodeKind::Platonic,
        NodeKind::Camera,
        NodeKind::Light,
        NodeKind::Transform,
        NodeKind::Mountain,
        NodeKind::Noise,
        NodeKind::Twist,
        NodeKind::Bend,
        NodeKind::Taper,
        NodeKind::Color,
        NodeKind::Normal,
        NodeKind::Subdivide,
        NodeKind::Smooth,
        NodeKind::Mirror,
        NodeKind::Attribute,
        NodeKind::AttributeAdjust,
        NodeKind::GroupCreate,
        NodeKind::Resample,
        NodeKind::Carve,
        NodeKind::Reverse,
        NodeKind::Delete,
        NodeKind::Fuse,
        NodeKind::Peak,
        NodeKind::CopyAndTransform,
        NodeKind::UvProject,
        NodeKind::AttributeDelete,
        NodeKind::AttributeRename,
        NodeKind::AttributeNoise,
        NodeKind::AttributeWrangle,
        NodeKind::AttributeCopy,
        NodeKind::Measure,
        NodeKind::Sort,
        NodeKind::GroupCombine,
        NodeKind::AttributeTransfer,
        NodeKind::Clip,
        NodeKind::GroupExpand,
        NodeKind::Divide,
        NodeKind::PolyReduce,
        NodeKind::PolyCap,
        NodeKind::PolyExtrude,
        NodeKind::Capsule,
        NodeKind::Add,
        NodeKind::Clean,
        NodeKind::AttributeBlur,
        NodeKind::GroupRename,
        NodeKind::GroupDelete,
        NodeKind::GroupCopy,
        NodeKind::Enumerate,
        NodeKind::Boolean,
        NodeKind::Merge,
        NodeKind::CopyToPoints,
        NodeKind::Scatter,
        NodeKind::Switch,
        NodeKind::Null,
        NodeKind::Blast,
        NodeKind::Sweep,
        NodeKind::Extrude,
        NodeKind::Remesh,
        NodeKind::PolyBevel,
        NodeKind::Dissolve,
        NodeKind::UvUnwrap,
        NodeKind::ForEach,
        NodeKind::Subnet,
    ];

    pub fn label(self) -> &'static str {
        match self {
            NodeKind::File => "File",
            NodeKind::Box => "Box",
            NodeKind::Sphere => "Sphere",
            NodeKind::Grid => "Grid",
            NodeKind::Torus => "Torus",
            NodeKind::Tube => "Tube",
            NodeKind::Cone => "Cone",
            NodeKind::Circle => "Circle",
            NodeKind::Line => "Line",
            NodeKind::Path => "Path",
            NodeKind::Font => "Font",
            NodeKind::Platonic => "Platonic Solid",
            NodeKind::Camera => "Camera",
            NodeKind::Light => "Light",
            NodeKind::Transform => "Transform",
            NodeKind::Mountain => "Mountain",
            NodeKind::Noise => "Noise",
            NodeKind::Twist => "Twist",
            NodeKind::Bend => "Bend",
            NodeKind::Taper => "Taper",
            NodeKind::Color => "Color",
            NodeKind::Normal => "Normal",
            NodeKind::Subdivide => "Subdivide",
            NodeKind::Smooth => "Smooth",
            NodeKind::Mirror => "Mirror",
            NodeKind::Attribute => "Attribute",
            NodeKind::AttributeAdjust => "Attribute Adjust",
            NodeKind::GroupCreate => "Group Create",
            NodeKind::Resample => "Resample",
            NodeKind::Carve => "Carve",
            NodeKind::Reverse => "Reverse",
            NodeKind::Delete => "Delete",
            NodeKind::Fuse => "Fuse",
            NodeKind::Peak => "Peak",
            NodeKind::CopyAndTransform => "Copy and Transform",
            NodeKind::UvProject => "UV Project",
            NodeKind::AttributeDelete => "Attribute Delete",
            NodeKind::AttributeRename => "Attribute Rename",
            NodeKind::AttributeNoise => "Attribute Noise",
            NodeKind::AttributeWrangle => "Attribute Wrangle",
            NodeKind::AttributeCopy => "Attribute Copy",
            NodeKind::Measure => "Measure",
            NodeKind::Sort => "Sort",
            NodeKind::GroupCombine => "Group Combine",
            NodeKind::AttributeTransfer => "Attribute Transfer",
            NodeKind::Clip => "Clip",
            NodeKind::GroupExpand => "Group Expand",
            NodeKind::Divide => "Divide",
            NodeKind::PolyReduce => "PolyReduce",
            NodeKind::PolyCap => "PolyCap",
            NodeKind::PolyExtrude => "PolyExtrude",
            NodeKind::Capsule => "Capsule",
            NodeKind::Add => "Add",
            NodeKind::Clean => "Clean",
            NodeKind::AttributeBlur => "Attribute Blur",
            NodeKind::GroupRename => "Group Rename",
            NodeKind::GroupDelete => "Group Delete",
            NodeKind::GroupCopy => "Group Copy",
            NodeKind::Enumerate => "Enumerate",
            NodeKind::Boolean => "Boolean",
            NodeKind::Merge => "Merge",
            NodeKind::CopyToPoints => "Copy to Points",
            NodeKind::Scatter => "Scatter",
            NodeKind::Switch => "Switch",
            NodeKind::Null => "Null",
            NodeKind::Blast => "Blast",
            NodeKind::Sweep => "Sweep",
            NodeKind::Extrude => "Extrude",
            NodeKind::Remesh => "Remesh",
            NodeKind::PolyBevel => "PolyBevel",
            NodeKind::Dissolve => "Dissolve",
            NodeKind::UvUnwrap => "UV Unwrap",
            NodeKind::ForEach => "For-Each",
            NodeKind::Subnet => "Subnet",
            NodeKind::SubnetInput => "Subnet Input",
        }
    }

    /// Cameras and lights are scene objects: they contribute viewport state
    /// and guides, not a replacement for the displayed geometry.
    pub fn is_scene_object(self) -> bool {
        matches!(self, NodeKind::Camera | NodeKind::Light)
    }

    pub fn category(self) -> Category {
        match self {
            NodeKind::File
            | NodeKind::Box
            | NodeKind::Sphere
            | NodeKind::Grid
            | NodeKind::Torus
            | NodeKind::Tube
            | NodeKind::Cone
            | NodeKind::Circle
            | NodeKind::Line
            | NodeKind::Path
            | NodeKind::Font
            | NodeKind::Platonic
            | NodeKind::Capsule
            | NodeKind::Add => Category::Generator,
            NodeKind::Camera | NodeKind::Light => Category::Generator,
            NodeKind::Transform
            | NodeKind::Mountain
            | NodeKind::Noise
            | NodeKind::Twist
            | NodeKind::Bend
            | NodeKind::Taper
            | NodeKind::Color
            | NodeKind::Normal
            | NodeKind::Subdivide
            | NodeKind::Smooth
            | NodeKind::Mirror
            | NodeKind::Attribute
            | NodeKind::AttributeAdjust
            | NodeKind::GroupCreate
            | NodeKind::Resample
            | NodeKind::Carve
            | NodeKind::Reverse
            | NodeKind::Delete
            | NodeKind::Fuse
            | NodeKind::Peak
            | NodeKind::CopyAndTransform
            | NodeKind::UvProject
            | NodeKind::AttributeDelete
            | NodeKind::AttributeRename
            | NodeKind::AttributeNoise
            | NodeKind::AttributeWrangle
            | NodeKind::AttributeCopy
            | NodeKind::Measure
            | NodeKind::Sort
            | NodeKind::GroupCombine
            | NodeKind::GroupExpand
            | NodeKind::Divide
            | NodeKind::PolyReduce
            | NodeKind::PolyCap
            | NodeKind::PolyExtrude
            | NodeKind::Clean
            | NodeKind::AttributeBlur
            | NodeKind::GroupRename
            | NodeKind::GroupDelete
            | NodeKind::GroupCopy
            | NodeKind::Enumerate => Category::Modifier,
            NodeKind::Clip | NodeKind::AttributeTransfer => Category::Modifier,
            NodeKind::Merge
            | NodeKind::CopyToPoints
            | NodeKind::Scatter
            | NodeKind::Switch
            | NodeKind::Null
            | NodeKind::Blast
            | NodeKind::Sweep
            | NodeKind::Extrude
            | NodeKind::Remesh
            | NodeKind::PolyBevel
            | NodeKind::Dissolve
            | NodeKind::UvUnwrap
            | NodeKind::ForEach
            | NodeKind::Subnet
            | NodeKind::Boolean => Category::Combiner,
            NodeKind::SubnetInput => Category::Generator,
        }
    }
}

// ---- parameters ---------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Float(f32),
    Int(i32),
    Bool(bool),
    Vec3(Vec3),
    Color(Vec3),
    Enum(usize),
    Text(String),
}

impl Value {
    fn float(&self) -> f32 {
        match self {
            Value::Float(value) => *value,
            Value::Int(value) => *value as f32,
            _ => 0.0,
        }
    }

    fn int(&self) -> i32 {
        match self {
            Value::Int(value) => *value,
            Value::Float(value) => value.round() as i32,
            Value::Enum(value) => *value as i32,
            _ => 0,
        }
    }

    fn boolean(&self) -> bool {
        match self {
            Value::Bool(value) => *value,
            _ => false,
        }
    }

    fn vector(&self) -> Vec3 {
        match self {
            Value::Vec3(value) | Value::Color(value) => *value,
            _ => Vec3::ZERO,
        }
    }

    fn enumeration(&self) -> usize {
        match self {
            Value::Enum(value) => *value,
            _ => 0,
        }
    }
}

/// Every parameter value on a node, in schema order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Values(pub Vec<Value>);

impl Values {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn f(&self, index: usize) -> f32 {
        self.0.get(index).map_or(0.0, Value::float)
    }

    pub fn iv(&self, index: usize) -> i32 {
        self.0.get(index).map_or(0, Value::int)
    }

    pub fn bv(&self, index: usize) -> bool {
        self.0.get(index).is_some_and(Value::boolean)
    }

    pub fn v(&self, index: usize) -> Vec3 {
        self.0.get(index).map_or(Vec3::ZERO, Value::vector)
    }

    pub fn ev(&self, index: usize) -> usize {
        self.0.get(index).map_or(0, Value::enumeration)
    }

    pub fn string(&self, index: usize) -> &str {
        match self.0.get(index) {
            Some(Value::Text(value)) => value.as_str(),
            _ => "",
        }
    }
}

/// A parameter's metadata and default value.
pub struct Param {
    pub label: &'static str,
    pub default: Value,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub options: &'static [&'static str],
    pub components: usize,
}

const AXES: [&str; 3] = ["X", "Y", "Z"];
const COLOR_MODES: [&str; 2] = ["Gradient", "Constant"];
const NORMAL_MODES: [&str; 2] = ["Recalculate", "Reverse"];
const ATTRIBUTE_MODES: [&str; 2] = ["Constant", "Random"];
const PLATONIC_SHAPES: [&str; 5] = [
    "Tetrahedron",
    "Cube",
    "Octahedron",
    "Dodecahedron",
    "Icosahedron",
];
const LIGHT_TYPES: [&str; 6] = ["Point", "Spot", "Distant", "Area", "Ambient", "Environment"];
const GROUP_MODES: [&str; 3] = ["Union", "Intersection", "Subtract"];
const BOOLEAN_MODES: [&str; 3] = ["Union", "Subtract", "Intersect"];
const FOREACH_MODES: [&str; 3] = ["Points", "Primitives", "Connected Pieces"];

fn float(label: &'static str, value: f32, min: f32, max: f32) -> Param {
    Param {
        label,
        default: Value::Float(value),
        min,
        max,
        step: ((max - min) / 200.0).max(0.0001),
        options: &[],
        components: 1,
    }
}

fn int(label: &'static str, value: i32, min: i32, max: i32) -> Param {
    Param {
        label,
        default: Value::Int(value),
        min: min as f32,
        max: max as f32,
        step: 0.2,
        options: &[],
        components: 1,
    }
}

fn boolean(label: &'static str, value: bool) -> Param {
    Param {
        label,
        default: Value::Bool(value),
        min: 0.0,
        max: 1.0,
        step: 1.0,
        options: &[],
        components: 1,
    }
}

fn vector(label: &'static str, value: Vec3) -> Param {
    Param {
        label,
        default: Value::Vec3(value),
        min: -10.0,
        max: 10.0,
        step: 0.01,
        options: &[],
        components: 3,
    }
}

fn vec2(label: &'static str, value: Vec2) -> Param {
    Param {
        label,
        default: Value::Vec3(Vec3::new(value.x, 0.0, value.y)),
        min: 0.01,
        max: 100.0,
        step: 0.05,
        options: &[],
        components: 2,
    }
}

fn color(label: &'static str, value: Vec3) -> Param {
    Param {
        label,
        default: Value::Color(value),
        min: 0.0,
        max: 1.0,
        step: 0.01,
        options: &[],
        components: 3,
    }
}

fn text(label: &'static str, value: &str) -> Param {
    Param {
        label,
        default: Value::Text(value.to_string()),
        min: 0.0,
        max: 0.0,
        step: 0.0,
        options: &[],
        components: 1,
    }
}

fn choice(label: &'static str, index: usize, options: &'static [&'static str]) -> Param {
    Param {
        label,
        default: Value::Enum(index.min(options.len().saturating_sub(1))),
        min: 0.0,
        max: options.len().saturating_sub(1) as f32,
        step: 1.0,
        options,
        components: 1,
    }
}

/// The static definition of one node type.
pub struct NodeDef {
    pub kind: NodeKind,
    pub label: &'static str,
    pub category: Category,
    pub params: Vec<Param>,
    pub eval: fn(&[Option<&Geometry>], &Values) -> Geometry,
}

static DEFS: OnceLock<Vec<NodeDef>> = OnceLock::new();

/// Look up a node type's definition.
pub fn def(kind: NodeKind) -> &'static NodeDef {
    DEFS.get_or_init(build_defs)
        .iter()
        .find(|def| def.kind == kind)
        .expect("every node kind has a definition")
}

/// The default parameter values for a node type.
pub fn defaults(kind: NodeKind) -> Values {
    Values(def(kind).params.iter().map(|p| p.default.clone()).collect())
}

/// Validate a File SOP path once per file modification. Returns a readable
/// diagnostic when the file is missing, unreadable, or contains no faces.
/// The inspector and the node card use this to make asset failures visible.
fn file_cache() -> &'static Mutex<HashMap<String, (SystemTime, Option<String>)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (SystemTime, Option<String>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn file_status(path: &str) -> Option<String> {
    let modified = match std::fs::metadata(path) {
        Ok(metadata) => metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        Err(_) => return Some("file not found · check the path".to_string()),
    };
    let cache = file_cache();
    if let Ok(cache) = cache.lock() {
        if let Some((stamp, status)) = cache.get(path) {
            if *stamp == modified {
                return status.clone();
            }
        }
    }
    let status = match crate::import::load_path(path) {
        Ok(geometry) if !geometry.is_empty() && geometry.tri_count() > 0 => None,
        Ok(_) => Some("no drawable triangles in the file".to_string()),
        Err(error) => Some(error),
    };
    if let Ok(mut cache) = cache.lock() {
        cache.insert(path.to_string(), (modified, status.clone()));
    }
    status
}

/// Record a path that an import just evaluated successfully, so the parameter
/// pane does not parse the same large asset a second time on its first frame.
pub fn remember_file_ok(path: &str) {
    let Ok(metadata) = std::fs::metadata(path) else {
        return;
    };
    let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    if let Ok(mut cache) = file_cache().lock() {
        cache.insert(path.to_string(), (modified, None));
    }
}

/// Replace a scene's parameter list with defaults when its shape does not
/// match the current schema (an older saved scene, for instance).
pub fn sanitize(kind: NodeKind, values: Values) -> Values {
    let schema = &def(kind).params;
    if values.len() != schema.len() {
        return defaults(kind);
    }
    let mut values = values;
    for (index, param) in schema.iter().enumerate() {
        let matches = matches!(
            (&values.0[index], &param.default),
            (Value::Float(_), Value::Float(_))
                | (Value::Int(_), Value::Int(_))
                | (Value::Bool(_), Value::Bool(_))
                | (Value::Vec3(_), Value::Vec3(_))
                | (Value::Color(_), Value::Color(_))
                | (Value::Enum(_), Value::Enum(_))
                | (Value::Text(_), Value::Text(_))
        );
        if !matches {
            values.0[index] = param.default.clone();
        }
    }
    values
}

/// Input connector count, including the animated input count of Merge and
/// Switch nodes.
pub fn max_inputs(kind: NodeKind, values: &Values) -> usize {
    match kind {
        NodeKind::Merge | NodeKind::Switch => values.iv(0).clamp(1, 8) as usize,
        NodeKind::CopyToPoints | NodeKind::AttributeTransfer | NodeKind::Boolean => 2,
        _ => match kind.category() {
            Category::Generator => 0,
            _ => 1,
        },
    }
}

/// Resolve every animated channel at `frame`, returning a new parameter list.
pub fn resolve(values: &Values, anim: &Anim, frame: f32) -> Values {
    let mut out = values.clone();
    for (channel, curve) in anim {
        let Some(animated) = curve.value(frame) else {
            continue;
        };
        let index = (*channel / 4) as usize;
        let component = (*channel % 4) as usize;
        let Some(value) = out.0.get_mut(index) else {
            continue;
        };
        match value {
            Value::Float(value) if component == 0 => *value = animated,
            Value::Int(value) if component == 0 => *value = animated.round() as i32,
            Value::Vec3(value) | Value::Color(value) => {
                let field = match component {
                    0 => &mut value.x,
                    1 => &mut value.y,
                    _ => &mut value.z,
                };
                *field = animated;
            }
            _ => {}
        }
    }
    out
}

fn primary<'a>(inputs: &'a [Option<&'a Geometry>]) -> Option<&'a Geometry> {
    inputs.first().copied().flatten()
}

fn slot<'a>(inputs: &'a [Option<&'a Geometry>], index: usize) -> Option<&'a Geometry> {
    inputs.get(index).copied().flatten()
}

fn clamp_index(value: i32, count: usize) -> usize {
    value.clamp(0, count.max(1) as i32 - 1) as usize
}

/// Run the operator behind `kind`.
pub fn evaluate(kind: NodeKind, inputs: &[Option<&Geometry>], values: &Values) -> Geometry {
    (def(kind).eval)(inputs, values)
}

// ---- generators ---------------------------------------------------------------

fn eval_file(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 file path
    let Some(Value::Text(path)) = p.0.first() else {
        return Geometry::new();
    };
    if path.trim().is_empty() {
        return Geometry::new();
    }
    crate::import::load_path(path.trim()).unwrap_or_default()
}

fn eval_box(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 size, 1 divisions
    geometry::box_mesh(p.v(0), p.iv(1).max(1) as u32)
}

fn eval_sphere(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 subdivisions
    geometry::sphere_mesh(p.f(0), p.iv(1).max(2) as u32)
}

fn eval_grid(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 size (Vec2 in x/z), 1 rows
    let size = p.v(0);
    geometry::grid_mesh(Vec2::new(size.x, size.z), p.iv(1).max(1) as u32)
}

fn eval_torus(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 tube, 2 segments, 3 sides
    geometry::torus_mesh(p.f(0), p.f(1), p.iv(2).max(3) as u32, p.iv(3).max(3) as u32)
}

fn eval_tube(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 height, 2 segments, 3 caps
    geometry::tube_mesh(p.f(0), p.f(1), p.iv(2).max(3) as u32, p.bv(3))
}

fn eval_cone(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 height, 2 segments, 3 caps
    geometry::cone_mesh(p.f(0), p.f(1), p.iv(2).max(3) as u32, p.bv(3))
}

fn eval_circle(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 segments
    geometry::circle_mesh(p.f(0), p.iv(1).max(3) as u32)
}

fn eval_line(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 length, 1 points
    geometry::line_points(p.f(0), p.iv(1).max(2) as u32)
}

fn eval_path(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 points text, 1 smooth, 2 divisions, 3 closed
    geometry::path_points(
        &geometry::control_points(p.string(0)),
        p.bv(1),
        p.iv(2).max(1) as u32,
        p.bv(3),
    )
}

fn eval_attribute_adjust(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute name, 1 value, 2 group
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let name = p.string(0).trim();
    let mut out = geometry.clone();
    if name.is_empty() {
        return out;
    }
    let points = out.point_count();
    let indices = attributes::parse_group(p.string(2), points);
    out.attributes.set_float(name, points, &indices, p.f(1));
    out
}

fn eval_peak(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 distance
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::peak(geometry, p.f(0))
}

fn eval_copy_and_transform(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 copies, 1 translate, 2 rotate, 3 scale step
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::copy_and_transform(geometry, p.iv(0).max(1) as u32, p.v(1), p.v(2), p.f(3))
}

fn eval_uv_project(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 axis
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::uv_project(geometry, p.ev(0))
}

fn eval_delete(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::delete_points(geometry, p.string(0))
}

fn eval_fuse(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 distance
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::fuse(geometry, p.f(0))
}

fn eval_attribute_copy(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 from, 1 to
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    out.attributes.copy(p.string(0), p.string(1));
    out
}

fn eval_attribute_transfer(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 target, 1 source, 2 attribute, 3 distance
    let Some(target) = slot(inputs, 0) else {
        return Geometry::new();
    };
    let Some(source) = slot(inputs, 1) else {
        return target.clone();
    };
    geometry::attribute_transfer(target, source, p.string(2).trim(), p.f(3))
}

fn eval_clip(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 axis, 1 position, 2 keep the positive side
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let axis = AXES
        .iter()
        .position(|name| *name == p.string(0).trim())
        .unwrap_or(1);
    geometry::clip(geometry, axis, p.f(1), p.bv(2))
}

fn eval_group_expand(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 spec, 1 group, 2 steps
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::group_expand(geometry, p.string(0), p.string(1), p.iv(2))
}

fn eval_capsule(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 height, 2 segments
    geometry::capsule_mesh(p.f(0), p.f(1), p.iv(2).max(0) as usize)
}

fn eval_add(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 points, 1 polygon
    geometry::add_mesh(p.string(0), p.bv(1))
}

fn eval_remesh(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 voxel size
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::remesh(geometry, p.f(0))
}

fn eval_poly_bevel(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 distance
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::poly_bevel(geometry, p.f(0))
}

fn eval_dissolve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group, 1 distance
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::dissolve(geometry, p.string(0), p.f(1))
}

fn eval_uv_unwrap(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 uv attribute name
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::uv_unwrap(geometry, p.string(0))
}

fn eval_clean(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 tolerance, 1 delete unused points
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::clean(geometry, p.f(0), p.bv(1))
}

fn eval_poly_extrude(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group, 1 distance
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::poly_extrude(geometry, p.string(0), p.f(1))
}

fn eval_attribute_blur(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute, 1 iterations
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::attrib_blur(geometry, p.string(0), p.iv(1))
}

fn eval_group_rename(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 from, 1 to
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    out.groups.rename_group(p.string(0), p.string(1));
    out
}

fn eval_boolean(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 operation, with the first input and the second input next to it
    let Some(first) = slot(inputs, 0) else {
        return Geometry::new();
    };
    let Some(second) = slot(inputs, 1) else {
        return first.clone();
    };
    geometry::boolean_mesh(first, second, p.ev(0))
}

fn eval_group_copy(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 from, 1 to
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    out.groups.copy_group(p.string(0), p.string(1));
    out
}

fn eval_enumerate(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute, 1 start, 2 step
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let name = p.string(0).trim();
    if name.is_empty() {
        return geometry.clone();
    }
    let (start, step) = (p.f(1), p.f(2));
    let mut out = geometry.clone();
    let column: Vec<f32> = (0..out.point_count())
        .map(|point| start + step * point as f32)
        .collect();
    out.attributes.floats.insert(name.to_string(), column);
    out
}

fn eval_group_delete(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    out.groups.delete_group(p.string(0));
    out
}

fn eval_divide(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 cuts
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::divide(geometry, p.iv(0))
}

fn eval_poly_reduce(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 percent
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::poly_reduce(geometry, p.f(0))
}

fn eval_poly_cap(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::poly_cap(geometry, p.string(0))
}

fn eval_measure(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::measure_area(geometry)
}

fn eval_sort(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute, 1 descending
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::sort_by_attribute(geometry, p.string(0).trim(), p.bv(1))
}

fn eval_group_combine(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 first, 1 second, 2 group, 3 mode
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    out.groups
        .combine(p.string(0), p.string(1), p.string(2), p.ev(3));
    out
}

fn eval_attribute_wrangle(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 expression
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let (out, _error) = crate::vex::run(p.string(0), geometry);
    out
}

fn eval_attribute_delete(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    out.attributes.remove(p.string(0).trim());
    out
}

fn eval_attribute_rename(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 from, 1 to
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    out.attributes.rename(p.string(0), p.string(1));
    out
}

fn eval_attribute_noise(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute, 1 amplitude, 2 frequency, 3 seed
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let name = p.string(0).trim();
    let mut out = geometry.clone();
    if name.is_empty() {
        return out;
    }
    let points = out.point_count();
    let amplitude = p.f(1);
    let frequency = p.f(2).max(0.01);
    let seed = p.iv(3) as f32 * 37.0;
    let mut column = Vec::with_capacity(points);
    for point in 0..points {
        let value = out.attributes.float(name, point).unwrap_or(0.0);
        let phase = point as f32 * frequency + seed;
        column.push(value + amplitude * phase.sin());
    }
    out.attributes.floats.insert(name.to_string(), column);
    out
}

fn eval_resample(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 points
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::resample(geometry, p.iv(0).max(2) as u32)
}

fn eval_carve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 first, 1 last
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::carve(geometry, p.f(0), p.f(1))
}

fn eval_reverse(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::reverse(geometry)
}

fn eval_group_create(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group name, 1 point list
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let name = p.string(0).trim();
    let mut out = geometry.clone();
    if name.is_empty() {
        return out;
    }
    let points = out.point_count();
    let indices = attributes::parse_group(p.string(1), points);
    out.groups.points.insert(name.to_string(), indices);
    out
}

fn eval_font(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 text, 1 size, 2 depth, 3 tracking, 4 weight, 5 alignment
    text::text_mesh(p.string(0), p.f(1), p.f(2), p.f(3), p.ev(4), p.ev(5))
}

fn eval_platonic(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 shape, 1 radius
    geometry::platonic_mesh(p.ev(0), p.f(1))
}

/// Camera transform shared by the viewport and the scene view's look-through
/// menu. Cameras point from `Position` at `Target`, with a focal length and a
/// 36 mm-style sensor width.
#[derive(Clone, Copy, Debug)]
pub struct CameraPose {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_x: f32,
}

pub fn camera_pose(p: &Values) -> CameraPose {
    let eye = p.v(0);
    let target = p.v(1);
    let focal = p.f(2).max(1.0);
    let sensor = p.f(3).max(1.0);
    let forward = (target - eye).normalize_or(Vec3::NEG_Z);
    let up = if forward.dot(Vec3::Y).abs() > 0.98 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    CameraPose {
        eye,
        target: eye + forward,
        up,
        fov_x: 2.0 * (sensor / (2.0 * focal)).atan(),
    }
}

fn camera_gizmo(p: &Values) -> Geometry {
    if !p.bv(4) {
        return Geometry::new();
    }
    let pose = camera_pose(p);
    let forward = (pose.target - pose.eye).normalize_or(Vec3::NEG_Z);
    let body_color = Vec3::new(0.24, 0.32, 0.43);
    let lens_color = Vec3::new(0.42, 0.65, 0.95);
    let frame_color = Vec3::new(0.32, 0.50, 0.76);

    let body = geometry::box_mesh(Vec3::new(0.46, 0.30, 0.52), 1).transformed(
        Mat4::from_translation(pose.eye - forward * 0.34),
        body_color,
    );
    let lens = geometry::segment_mesh(
        pose.eye - forward * 0.04,
        pose.eye + forward * 0.20,
        0.055,
        8,
    )
    .transformed(Mat4::IDENTITY, lens_color);
    let mut out = body;
    out.append(&lens);

    let right = forward.cross(pose.up).normalize_or(Vec3::X);
    let up = right.cross(forward).normalize_or(Vec3::Y);
    let far = 2.9;
    let half_h = (pose.fov_x * 0.5).tan() * far;
    let half_w = half_h;
    let center = pose.eye + forward * far;
    let corners = [
        center - right * half_w - up * half_h,
        center + right * half_w - up * half_h,
        center + right * half_w + up * half_h,
        center - right * half_w + up * half_h,
    ];
    for corner in corners {
        out.append(
            &geometry::segment_mesh(pose.eye, corner, 0.007, 3)
                .transformed(Mat4::IDENTITY, frame_color),
        );
    }
    for i in 0..4 {
        out.append(
            &geometry::segment_mesh(corners[i], corners[(i + 1) % 4], 0.007, 3)
                .transformed(Mat4::IDENTITY, frame_color),
        );
    }
    out
}

fn eval_camera(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    camera_gizmo(p)
}

/// Light parameters resolved for the viewport shader. `kind` matches the
/// order in `LIGHT_TYPES`; ambient/environment lights use no position.
#[derive(Clone, Copy, Debug, Default)]
pub struct LightData {
    pub kind: u32,
    pub position: Vec3,
    pub direction: Vec3,
    pub color: Vec3,
    pub intensity: f32,
    pub cone: f32,
    pub width: f32,
    pub height: f32,
}

pub fn light_data(p: &Values) -> LightData {
    let position = p.v(3);
    let direction = (p.v(4) - position).normalize_or(Vec3::NEG_Y);
    LightData {
        kind: p.ev(0) as u32,
        position,
        direction,
        color: p.v(1),
        intensity: p.f(2).max(0.0),
        cone: p.f(5).clamp(1.0, 89.0).to_radians().cos(),
        width: p.f(6).max(0.01),
        height: p.f(7).max(0.01),
    }
}

fn push_gizmo_segment(out: &mut Geometry, a: Vec3, b: Vec3, color: Vec3) {
    out.append(&geometry::segment_mesh(a, b, 0.012, 3).transformed(Mat4::IDENTITY, color));
}

fn light_gizmo(p: &Values) -> Geometry {
    let light = light_data(p);
    let tint = (light.color * 0.72 + Vec3::splat(0.18)).clamp(Vec3::ZERO, Vec3::ONE);
    let mut out = Geometry::new();
    match light.kind {
        0 => {
            out.append(
                &geometry::sphere_mesh(0.085, 6)
                    .transformed(Mat4::from_translation(light.position), tint),
            );
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                push_gizmo_segment(
                    &mut out,
                    light.position - axis * 0.24,
                    light.position + axis * 0.24,
                    tint,
                );
            }
        }
        1 => {
            out.append(
                &geometry::sphere_mesh(0.085, 6)
                    .transformed(Mat4::from_translation(light.position), tint),
            );
            let right = light.direction.cross(Vec3::Y).normalize_or(Vec3::X);
            let up = right.cross(light.direction).normalize_or(Vec3::Y);
            let target = light.position + light.direction * 1.25;
            for i in 0..4 {
                let angle = std::f32::consts::TAU * i as f32 / 4.0;
                let rim = target + right * angle.cos() * 0.24 + up * angle.sin() * 0.24;
                push_gizmo_segment(&mut out, light.position, rim, tint);
            }
        }
        2 => {
            let right = light.direction.cross(Vec3::Y).normalize_or(Vec3::X);
            let up = right.cross(light.direction).normalize_or(Vec3::Y);
            for i in 0..4 {
                let offset = right * ((i as f32 - 1.5) * 0.18) + up * 0.45;
                push_gizmo_segment(
                    &mut out,
                    light.position + offset - light.direction * 0.7,
                    light.position + offset + light.direction * 0.7,
                    tint,
                );
            }
        }
        3 => {
            let right = light.direction.cross(Vec3::Y).normalize_or(Vec3::X);
            let up = right.cross(light.direction).normalize_or(Vec3::Y);
            let half_w = light.width * 0.5;
            let half_h = light.height * 0.5;
            let corners = [
                light.position - right * half_w - up * half_h,
                light.position + right * half_w - up * half_h,
                light.position + right * half_w + up * half_h,
                light.position - right * half_w + up * half_h,
            ];
            for i in 0..4 {
                push_gizmo_segment(&mut out, corners[i], corners[(i + 1) % 4], tint);
            }
            push_gizmo_segment(&mut out, light.position, target_of(&light), tint);
        }
        _ => {
            // Ambient and environment lights are scene-wide; a small ring at
            // their position still gives them a selectable gizmo.
            out.append(
                &geometry::sphere_mesh(0.09, 6)
                    .transformed(Mat4::from_translation(light.position), tint),
            );
            for i in 0..12 {
                let a = std::f32::consts::TAU * i as f32 / 12.0;
                let b = std::f32::consts::TAU * (i + 1) as f32 / 12.0;
                push_gizmo_segment(
                    &mut out,
                    light.position + Vec3::new(a.cos(), 0.0, a.sin()) * 0.25,
                    light.position + Vec3::new(b.cos(), 0.0, b.sin()) * 0.25,
                    tint,
                );
            }
        }
    }
    out
}

fn target_of(light: &LightData) -> Vec3 {
    light.position + light.direction * 1.25
}

fn eval_light(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    light_gizmo(p)
}

// ---- modifiers -----------------------------------------------------------------

fn eval_transform(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 translate, 1 rotate (degrees), 2 scale, 3 uniform
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let rotate = p.v(1);
    let rotation = glam::Quat::from_euler(
        glam::EulerRot::XYZ,
        rotate.x.to_radians(),
        rotate.y.to_radians(),
        rotate.z.to_radians(),
    );
    let matrix = glam::Mat4::from_scale_rotation_translation(p.v(2) * p.f(3), rotation, p.v(0));
    geometry.transformed(matrix, Vec3::ONE)
}

fn eval_mountain(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 amplitude, 1 frequency, 2 octaves, 3 lacunarity, 4 seed
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    displace_mountain(
        &mut out,
        p.f(0),
        p.f(1),
        p.iv(2).clamp(1, 8) as u32,
        p.f(3),
        p.iv(4).max(0) as u32,
    );
    out
}

fn eval_noise(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 amplitude, 1 frequency, 2 seed
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    geometry::displace_vector(&mut out, p.f(0), p.f(1), p.iv(2).max(0) as u32);
    out
}

fn eval_twist(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 angle, 1 axis
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    twist(&mut out, p.f(0), p.ev(1));
    out
}

fn eval_bend(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 angle, 1 axis
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    geometry::bend(&mut out, p.f(0), p.ev(1));
    out
}

fn eval_taper(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 end scale, 1 axis
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    geometry::taper(&mut out, p.f(0), p.ev(1));
    out
}

fn eval_color(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 colour A, 1 colour B, 2 mode, 3 axis
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    apply_color(&mut out, p.v(0), p.v(1), p.ev(2) == 0, p.ev(3));
    out
}

fn eval_normal(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 mode (0 recalculate, 1 reverse)
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    if p.ev(0) == 1 {
        out.normals.iter_mut().for_each(|normal| *normal = -*normal);
    } else {
        out.compute_normals();
    }
    out
}

fn eval_subdivide(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 iterations, 1 smooth
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    geometry::subdivide(&mut out, p.iv(0).max(1) as u32);
    if p.bv(1) {
        out.compute_normals();
    } else {
        geometry::faceted(&mut out);
    }
    out
}

fn eval_smooth(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 iterations, 1 strength
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    geometry::smooth(&mut out, p.iv(0).max(1) as u32, p.f(1));
    out
}

fn eval_mirror(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 axis, 1 offset, 2 merge
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let reflected = geometry.reflected(p.ev(0), p.f(1));
    if p.bv(2) {
        Geometry::merged(&[geometry, &reflected])
    } else {
        reflected
    }
}

fn eval_attribute(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 mode (0 constant, 1 random), 1 value, 2 min, 3 max, 4 seed
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    let value = p.f(1);
    let (min, max) = (p.f(2), p.f(3));
    let seed = p.iv(4).max(0) as u32;
    for (i, pscale) in out.pscale.iter_mut().enumerate() {
        if p.ev(0) == 1 {
            let t = ((i as f32 * 12.9898 + seed as f32 * 78.233).sin() * 43_758.547)
                .fract()
                .abs();
            *pscale = min + (max - min) * t;
        } else {
            *pscale = value;
        }
    }
    out
}

// ---- combiners -----------------------------------------------------------------

fn eval_merge(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 inputs
    let count = p.iv(0).clamp(1, 8) as usize;
    let parts: Vec<&Geometry> = (0..count).filter_map(|index| slot(inputs, index)).collect();
    if parts.is_empty() {
        Geometry::new()
    } else {
        Geometry::merged(&parts)
    }
}

fn eval_copy(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 align to normal, 1 scale by pscale, 2 scale
    copy_to_points(slot(inputs, 0), slot(inputs, 1), p.bv(0), p.bv(1), p.f(2))
}

fn eval_scatter(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 count, 1 seed
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::scatter(geometry, p.iv(0).max(1) as usize, p.iv(1).max(0) as u32)
}

fn eval_switch(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 inputs, 1 index
    let count = p.iv(0).clamp(1, 8) as usize;
    let index = clamp_index(p.iv(1), count);
    slot(inputs, index).cloned().unwrap_or_default()
}

fn eval_null(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    primary(inputs).cloned().unwrap_or_default()
}

fn eval_blast(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 center, 1 size, 2 invert
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::blast(geometry, p.v(0), p.v(1), p.bv(2))
}

fn eval_sweep(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 sides, 2 caps
    let Some(path) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::sweep(path, p.f(0), p.iv(1).max(3) as u32, p.bv(2))
}

fn eval_extrude(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 distance
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::extrude(geometry, p.f(0))
}

fn build_defs() -> Vec<NodeDef> {
    vec![
        NodeDef {
            kind: NodeKind::File,
            label: "File",
            category: Category::Generator,
            params: vec![text("File", "")],
            eval: eval_file,
        },
        NodeDef {
            kind: NodeKind::Box,
            label: "Box",
            category: Category::Generator,
            params: vec![
                vector("Size", Vec3::new(1.6, 1.6, 1.6)),
                int("Divisions", 24, 1, 64),
            ],
            eval: eval_box,
        },
        NodeDef {
            kind: NodeKind::Sphere,
            label: "Sphere",
            category: Category::Generator,
            params: vec![
                float("Radius", 0.35, 0.01, 20.0),
                int("Subdivisions", 20, 2, 128),
            ],
            eval: eval_sphere,
        },
        NodeDef {
            kind: NodeKind::Grid,
            label: "Grid",
            category: Category::Generator,
            params: vec![vec2("Size", Vec2::new(14.0, 14.0)), int("Rows", 40, 1, 256)],
            eval: eval_grid,
        },
        NodeDef {
            kind: NodeKind::Torus,
            label: "Torus",
            category: Category::Generator,
            params: vec![
                float("Radius", 1.4, 0.05, 20.0),
                float("Tube", 0.45, 0.01, 5.0),
                int("Segments", 64, 3, 256),
                int("Sides", 24, 3, 128),
            ],
            eval: eval_torus,
        },
        NodeDef {
            kind: NodeKind::Tube,
            label: "Tube",
            category: Category::Generator,
            params: vec![
                float("Radius", 0.6, 0.001, 20.0),
                float("Height", 2.0, 0.001, 50.0),
                int("Segments", 48, 3, 256),
                boolean("Caps", true),
            ],
            eval: eval_tube,
        },
        NodeDef {
            kind: NodeKind::Cone,
            label: "Cone",
            category: Category::Generator,
            params: vec![
                float("Radius", 0.7, 0.001, 20.0),
                float("Height", 1.8, 0.001, 50.0),
                int("Segments", 48, 3, 256),
                boolean("Caps", true),
            ],
            eval: eval_cone,
        },
        NodeDef {
            kind: NodeKind::Circle,
            label: "Circle",
            category: Category::Generator,
            params: vec![
                float("Radius", 1.0, 0.001, 20.0),
                int("Segments", 64, 3, 512),
            ],
            eval: eval_circle,
        },
        NodeDef {
            kind: NodeKind::Line,
            label: "Line",
            category: Category::Generator,
            params: vec![float("Length", 6.0, 0.01, 100.0), int("Points", 24, 2, 512)],
            eval: eval_line,
        },
        NodeDef {
            kind: NodeKind::Path,
            label: "Path",
            category: Category::Generator,
            params: vec![
                text("Points", "-2, 0, 0; 0, 1.4, 0; 2, 0, 0"),
                boolean("Smooth", true),
                int("Divisions", 8, 1, 64),
                boolean("Closed", false),
            ],
            eval: eval_path,
        },
        NodeDef {
            kind: NodeKind::AttributeAdjust,
            label: "Attribute Adjust",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "height"),
                float("Value", 1.0, -100.0, 100.0),
                text("Group", ""),
            ],
            eval: eval_attribute_adjust,
        },
        NodeDef {
            kind: NodeKind::GroupCreate,
            label: "Group Create",
            category: Category::Modifier,
            params: vec![text("Group", "group1"), text("Points", "0-24")],
            eval: eval_group_create,
        },
        NodeDef {
            kind: NodeKind::Resample,
            label: "Resample",
            category: Category::Modifier,
            params: vec![int("Points", 32, 2, 512)],
            eval: eval_resample,
        },
        NodeDef {
            kind: NodeKind::Carve,
            label: "Carve",
            category: Category::Modifier,
            params: vec![float("First", 0.0, 0.0, 1.0), float("Last", 1.0, 0.0, 1.0)],
            eval: eval_carve,
        },
        NodeDef {
            kind: NodeKind::Reverse,
            label: "Reverse",
            category: Category::Modifier,
            params: vec![],
            eval: eval_reverse,
        },
        NodeDef {
            kind: NodeKind::Peak,
            label: "Peak",
            category: Category::Modifier,
            params: vec![float("Distance", 0.1, -10.0, 10.0)],
            eval: eval_peak,
        },
        NodeDef {
            kind: NodeKind::CopyAndTransform,
            label: "Copy and Transform",
            category: Category::Modifier,
            params: vec![
                int("Copies", 3, 1, 64),
                vector("Translate", Vec3::new(2.0, 0.0, 0.0)),
                vector("Rotate", Vec3::ZERO),
                float("Scale step", 1.0, 0.1, 2.0),
            ],
            eval: eval_copy_and_transform,
        },
        NodeDef {
            kind: NodeKind::UvProject,
            label: "UV Project",
            category: Category::Modifier,
            params: vec![choice("Axis", 1, &AXES)],
            eval: eval_uv_project,
        },
        NodeDef {
            kind: NodeKind::Delete,
            label: "Delete",
            category: Category::Modifier,
            params: vec![text("Group", "")],
            eval: eval_delete,
        },
        NodeDef {
            kind: NodeKind::Fuse,
            label: "Fuse",
            category: Category::Modifier,
            params: vec![float("Distance", 0.0001, 0.0, 1.0)],
            eval: eval_fuse,
        },
        NodeDef {
            kind: NodeKind::AttributeWrangle,
            label: "Attribute Wrangle",
            category: Category::Modifier,
            params: vec![text("VEXpression", "@height = @P.y + 1;")],
            eval: eval_attribute_wrangle,
        },
        NodeDef {
            kind: NodeKind::Capsule,
            label: "Capsule",
            category: Category::Generator,
            params: vec![
                float("Radius", 0.5, 0.001, 100.0),
                float("Height", 1.0, 0.0, 100.0),
                int("Segments", 16, 4, 128),
            ],
            eval: eval_capsule,
        },
        NodeDef {
            kind: NodeKind::Add,
            label: "Add",
            category: Category::Generator,
            params: vec![
                text("Points", "0 0 0 1 0 0 0 1 0"),
                boolean("Polygon", true),
            ],
            eval: eval_add,
        },
        NodeDef {
            kind: NodeKind::Clean,
            label: "Clean",
            category: Category::Modifier,
            params: vec![
                float("Tolerance", 0.001, 0.0, 10.0),
                boolean("Delete unused points", true),
            ],
            eval: eval_clean,
        },
        NodeDef {
            kind: NodeKind::PolyExtrude,
            label: "PolyExtrude",
            category: Category::Modifier,
            params: vec![text("Group", ""), float("Distance", 0.3, -10.0, 10.0)],
            eval: eval_poly_extrude,
        },
        NodeDef {
            kind: NodeKind::AttributeBlur,
            label: "Attribute Blur",
            category: Category::Modifier,
            params: vec![text("Attribute", "height"), int("Iterations", 1, 0, 64)],
            eval: eval_attribute_blur,
        },
        NodeDef {
            kind: NodeKind::Boolean,
            label: "Boolean",
            category: Category::Combiner,
            params: vec![choice("Operation", 0, &BOOLEAN_MODES)],
            eval: eval_boolean,
        },
        NodeDef {
            kind: NodeKind::GroupCopy,
            label: "Group Copy",
            category: Category::Modifier,
            params: vec![text("From", "group1"), text("To", "group2")],
            eval: eval_group_copy,
        },
        NodeDef {
            kind: NodeKind::Enumerate,
            label: "Enumerate",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "index"),
                float("Start at", 0.0, -1e6, 1e6),
                float("Step", 1.0, -1e6, 1e6),
            ],
            eval: eval_enumerate,
        },
        NodeDef {
            kind: NodeKind::GroupRename,
            label: "Group Rename",
            category: Category::Modifier,
            params: vec![text("From", "group1"), text("To", "group2")],
            eval: eval_group_rename,
        },
        NodeDef {
            kind: NodeKind::GroupDelete,
            label: "Group Delete",
            category: Category::Modifier,
            params: vec![text("Group", "group1")],
            eval: eval_group_delete,
        },
        NodeDef {
            kind: NodeKind::Divide,
            label: "Divide",
            category: Category::Modifier,
            params: vec![int("Cuts", 1, 0, 8)],
            eval: eval_divide,
        },
        NodeDef {
            kind: NodeKind::PolyReduce,
            label: "PolyReduce",
            category: Category::Modifier,
            params: vec![float("Percent", 50.0, 1.0, 100.0)],
            eval: eval_poly_reduce,
        },
        NodeDef {
            kind: NodeKind::PolyCap,
            label: "PolyCap",
            category: Category::Modifier,
            params: vec![text("Group", "")],
            eval: eval_poly_cap,
        },
        NodeDef {
            kind: NodeKind::AttributeTransfer,
            label: "Attribute Transfer",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "height"),
                float("Distance", 0.0, 0.0, 1000.0),
            ],
            eval: eval_attribute_transfer,
        },
        NodeDef {
            kind: NodeKind::Clip,
            label: "Clip",
            category: Category::Modifier,
            params: vec![
                choice("Axis", 1, &AXES),
                float("Position", 0.0, -1000.0, 1000.0),
                boolean("Keep positive side", true),
            ],
            eval: eval_clip,
        },
        NodeDef {
            kind: NodeKind::GroupExpand,
            label: "Group Expand",
            category: Category::Modifier,
            params: vec![
                text("Group", "group1"),
                text("Name", "expanded"),
                int("Steps", 1, -16, 16),
            ],
            eval: eval_group_expand,
        },
        NodeDef {
            kind: NodeKind::AttributeCopy,
            label: "Attribute Copy",
            category: Category::Modifier,
            params: vec![text("From", "height"), text("To", "elevation")],
            eval: eval_attribute_copy,
        },
        NodeDef {
            kind: NodeKind::Measure,
            label: "Measure",
            category: Category::Modifier,
            params: vec![],
            eval: eval_measure,
        },
        NodeDef {
            kind: NodeKind::Sort,
            label: "Sort",
            category: Category::Modifier,
            params: vec![text("Attribute", "area"), boolean("Descending", false)],
            eval: eval_sort,
        },
        NodeDef {
            kind: NodeKind::GroupCombine,
            label: "Group Combine",
            category: Category::Modifier,
            params: vec![
                text("First", "group1"),
                text("Second", "group2"),
                text("Group", "combined"),
                choice("Mode", 0, &GROUP_MODES),
            ],
            eval: eval_group_combine,
        },
        NodeDef {
            kind: NodeKind::AttributeDelete,
            label: "Attribute Delete",
            category: Category::Modifier,
            params: vec![text("Attribute", "height")],
            eval: eval_attribute_delete,
        },
        NodeDef {
            kind: NodeKind::AttributeRename,
            label: "Attribute Rename",
            category: Category::Modifier,
            params: vec![text("From", "height"), text("To", "elevation")],
            eval: eval_attribute_rename,
        },
        NodeDef {
            kind: NodeKind::AttributeNoise,
            label: "Attribute Noise",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "height"),
                float("Amplitude", 0.5, -10.0, 10.0),
                float("Frequency", 1.0, 0.01, 20.0),
                int("Seed", 3, 0, 9999),
            ],
            eval: eval_attribute_noise,
        },
        NodeDef {
            kind: NodeKind::ForEach,
            label: "For-Each",
            category: Category::Combiner,
            params: vec![
                choice("Iterate", 2, &FOREACH_MODES),
                text("Group", ""),
                boolean("Merge Results", true),
            ],
            eval: |_, _| Geometry::new(),
        },
        NodeDef {
            kind: NodeKind::Subnet,
            label: "Subnet",
            category: Category::Combiner,
            params: Vec::new(),
            eval: |_, _| Geometry::new(),
        },
        NodeDef {
            kind: NodeKind::SubnetInput,
            label: "Subnet Input",
            category: Category::Generator,
            params: Vec::new(),
            eval: |_, _| Geometry::new(),
        },
        NodeDef {
            kind: NodeKind::Font,
            label: "Font",
            category: Category::Generator,
            params: vec![
                text("Text", "STREAM"),
                float("Size", 1.0, 0.02, 12.0),
                float("Extrude", 0.14, 0.0, 2.0),
                float("Tracking", 0.02, -0.2, 1.0),
                choice("Weight", 2, &text::WEIGHTS),
                choice("Align", 1, &text::ALIGNMENTS),
            ],
            eval: eval_font,
        },
        NodeDef {
            kind: NodeKind::Platonic,
            label: "Platonic Solid",
            category: Category::Generator,
            params: vec![
                choice("Shape", 4, &PLATONIC_SHAPES),
                float("Radius", 1.0, 0.01, 20.0),
            ],
            eval: eval_platonic,
        },
        NodeDef {
            kind: NodeKind::Camera,
            label: "Camera",
            category: Category::Generator,
            params: vec![
                vector("Position", Vec3::new(4.0, 2.6, 7.0)),
                vector("Target", Vec3::ZERO),
                float("Focal length", 50.0, 8.0, 300.0),
                float("Sensor width", 36.0, 4.0, 70.0),
                boolean("Show frustum", true),
            ],
            eval: eval_camera,
        },
        NodeDef {
            kind: NodeKind::Light,
            label: "Light",
            category: Category::Generator,
            params: vec![
                choice("Type", 0, &LIGHT_TYPES),
                color("Color", Vec3::new(1.0, 0.94, 0.82)),
                float("Intensity", 1.4, 0.0, 8.0),
                vector("Position", Vec3::new(2.5, 4.0, 3.0)),
                vector("Target", Vec3::ZERO),
                float("Cone angle", 35.0, 1.0, 89.0),
                float("Area width", 1.5, 0.01, 20.0),
                float("Area height", 1.0, 0.01, 20.0),
            ],
            eval: eval_light,
        },
        NodeDef {
            kind: NodeKind::Transform,
            label: "Transform",
            category: Category::Modifier,
            params: vec![
                vector("Translate", Vec3::ZERO),
                vector("Rotate", Vec3::ZERO),
                vector("Scale", Vec3::ONE),
                float("Uniform scale", 1.0, 0.01, 10.0),
            ],
            eval: eval_transform,
        },
        NodeDef {
            kind: NodeKind::Mountain,
            label: "Mountain",
            category: Category::Modifier,
            params: vec![
                float("Amplitude", 0.85, 0.0, 6.0),
                float("Frequency", 0.55, 0.02, 6.0),
                int("Octaves", 4, 1, 8),
                float("Lacunarity", 2.0, 1.0, 4.0),
                int("Seed", 7, 0, 9999),
            ],
            eval: eval_mountain,
        },
        NodeDef {
            kind: NodeKind::Noise,
            label: "Noise",
            category: Category::Modifier,
            params: vec![
                float("Amplitude", 0.35, 0.0, 6.0),
                float("Frequency", 1.3, 0.02, 8.0),
                int("Seed", 5, 0, 9999),
            ],
            eval: eval_noise,
        },
        NodeDef {
            kind: NodeKind::Twist,
            label: "Twist",
            category: Category::Modifier,
            params: vec![
                float("Angle", 90.0, -720.0, 720.0),
                choice("Axis", 1, &AXES),
            ],
            eval: eval_twist,
        },
        NodeDef {
            kind: NodeKind::Bend,
            label: "Bend",
            category: Category::Modifier,
            params: vec![
                float("Angle", 90.0, -720.0, 720.0),
                choice("Axis", 1, &AXES),
            ],
            eval: eval_bend,
        },
        NodeDef {
            kind: NodeKind::Taper,
            label: "Taper",
            category: Category::Modifier,
            params: vec![float("End scale", 0.2, 0.01, 4.0), choice("Axis", 1, &AXES)],
            eval: eval_taper,
        },
        NodeDef {
            kind: NodeKind::Color,
            label: "Color",
            category: Category::Modifier,
            params: vec![
                color("Color A", Vec3::new(0.16, 0.42, 0.62)),
                color("Color B", Vec3::new(0.92, 0.66, 0.34)),
                choice("Mode", 0, &COLOR_MODES),
                choice("Gradient axis", 1, &AXES),
            ],
            eval: eval_color,
        },
        NodeDef {
            kind: NodeKind::Normal,
            label: "Normal",
            category: Category::Modifier,
            params: vec![choice("Mode", 0, &NORMAL_MODES)],
            eval: eval_normal,
        },
        NodeDef {
            kind: NodeKind::Subdivide,
            label: "Subdivide",
            category: Category::Modifier,
            params: vec![int("Iterations", 1, 1, 3), boolean("Smooth normals", true)],
            eval: eval_subdivide,
        },
        NodeDef {
            kind: NodeKind::Smooth,
            label: "Smooth",
            category: Category::Modifier,
            params: vec![
                int("Iterations", 3, 1, 32),
                float("Strength", 0.5, 0.0, 1.0),
            ],
            eval: eval_smooth,
        },
        NodeDef {
            kind: NodeKind::Mirror,
            label: "Mirror",
            category: Category::Modifier,
            params: vec![
                choice("Axis", 0, &AXES),
                float("Offset", 1.0, -20.0, 20.0),
                boolean("Merge with input", true),
            ],
            eval: eval_mirror,
        },
        NodeDef {
            kind: NodeKind::Attribute,
            label: "Attribute",
            category: Category::Modifier,
            params: vec![
                choice("Mode", 0, &ATTRIBUTE_MODES),
                float("pscale", 0.6, 0.0, 10.0),
                float("Minimum", 0.2, 0.0, 10.0),
                float("Maximum", 1.4, 0.0, 10.0),
                int("Seed", 3, 0, 9999),
            ],
            eval: eval_attribute,
        },
        NodeDef {
            kind: NodeKind::Merge,
            label: "Merge",
            category: Category::Combiner,
            params: vec![int("Inputs", 2, 1, 8)],
            eval: eval_merge,
        },
        NodeDef {
            kind: NodeKind::CopyToPoints,
            label: "Copy to Points",
            category: Category::Combiner,
            params: vec![
                boolean("Align to normal", true),
                boolean("Scale by pscale", true),
                float("Scale", 1.0, 0.01, 8.0),
            ],
            eval: eval_copy,
        },
        NodeDef {
            kind: NodeKind::Scatter,
            label: "Scatter",
            category: Category::Combiner,
            params: vec![int("Count", 120, 1, 20_000), int("Seed", 1, 0, 9999)],
            eval: eval_scatter,
        },
        NodeDef {
            kind: NodeKind::Switch,
            label: "Switch",
            category: Category::Combiner,
            params: vec![int("Inputs", 2, 1, 8), int("Index", 0, 0, 8)],
            eval: eval_switch,
        },
        NodeDef {
            kind: NodeKind::Null,
            label: "Null",
            category: Category::Combiner,
            params: vec![],
            eval: eval_null,
        },
        NodeDef {
            kind: NodeKind::Blast,
            label: "Blast",
            category: Category::Combiner,
            params: vec![
                vector("Center", Vec3::ZERO),
                vector("Size", Vec3::new(2.0, 2.0, 2.0)),
                boolean("Keep inside", false),
            ],
            eval: eval_blast,
        },
        NodeDef {
            kind: NodeKind::Sweep,
            label: "Sweep",
            category: Category::Combiner,
            params: vec![
                float("Radius", 0.25, 0.001, 10.0),
                int("Sides", 12, 3, 64),
                boolean("Caps", true),
            ],
            eval: eval_sweep,
        },
        NodeDef {
            kind: NodeKind::Extrude,
            label: "Extrude",
            category: Category::Combiner,
            params: vec![float("Distance", 0.3, -10.0, 10.0)],
            eval: eval_extrude,
        },
        NodeDef {
            kind: NodeKind::Remesh,
            label: "Remesh",
            category: Category::Modifier,
            params: vec![float("Voxel Size", 0.12, 0.001, 10.0)],
            eval: eval_remesh,
        },
        NodeDef {
            kind: NodeKind::PolyBevel,
            label: "PolyBevel",
            category: Category::Modifier,
            params: vec![float("Distance", 0.02, 0.0, 2.0)],
            eval: eval_poly_bevel,
        },
        NodeDef {
            kind: NodeKind::Dissolve,
            label: "Dissolve",
            category: Category::Modifier,
            params: vec![text("Group", ""), float("Distance", 0.05, 0.0, 10.0)],
            eval: eval_dissolve,
        },
        NodeDef {
            kind: NodeKind::UvUnwrap,
            label: "UV Unwrap",
            category: Category::Modifier,
            params: vec![text("UV Attribute", "uv")],
            eval: eval_uv_unwrap,
        },
    ]
}

// ---- inspector ----------------------------------------------------------------

/// Draw the parameter editor for a node. Returns `true` when a value or a key
/// changed. Editing an animated channel keys it at `frame`.
pub fn params_ui(
    ui: &mut egui::Ui,
    kind: NodeKind,
    values: &mut Values,
    anim: &mut Anim,
    frame: f32,
) -> bool {
    let def = def(kind);
    let mut changed = false;
    for (index, schema) in def.params.iter().enumerate() {
        if index >= values.0.len() {
            values.0 = defaults(kind).0;
        }
        let base = anim::channel(index, 0);
        let mut value_changed = false;
        let mut anim_changed = false;

        match &mut values.0[index] {
            Value::Float(value) => {
                let animated = anim.contains_key(&base);
                // Show the evaluated value at the current frame, not the raw
                // base value stored underneath the animation.
                let mut shown = anim
                    .get(&base)
                    .and_then(|curve| curve.value(frame))
                    .unwrap_or(*value);
                let (edited, keyed) = param_row(ui, schema.label, |ui| {
                    let width = (ui.available_width() - 72.0).max(40.0);
                    let edited = theme::value_slider_sized(
                        ui,
                        &mut shown,
                        schema.min..=schema.max,
                        width,
                        animated,
                    );
                    let keyed = key_editor(ui, anim, base, frame, shown);
                    (edited, keyed)
                });
                if edited {
                    *value = shown;
                    if animated {
                        let _ = anim
                            .entry(base)
                            .or_insert_with(Channel::default)
                            .set(frame, shown);
                        anim_changed = true;
                    }
                }
                if keyed && !anim.contains_key(&base) {
                    *value = shown;
                }
                value_changed = edited;
                anim_changed |= keyed;
            }
            Value::Int(value) => {
                let animated = anim.contains_key(&base);
                let mut shown = anim
                    .get(&base)
                    .and_then(|curve| curve.value(frame))
                    .map(|value| value.round() as i32)
                    .unwrap_or(*value);
                let (edited, keyed) = param_row(ui, schema.label, |ui| {
                    let edited = ui
                        .add(
                            egui::DragValue::new(&mut shown)
                                .speed(schema.step.max(0.2))
                                .range(schema.min as i32..=schema.max as i32),
                        )
                        .changed();
                    let keyed = key_editor(ui, anim, base, frame, shown as f32);
                    (edited, keyed)
                });
                if edited {
                    *value = shown;
                    if animated {
                        let _ = anim
                            .entry(base)
                            .or_insert_with(Channel::default)
                            .set(frame, shown as f32);
                        anim_changed = true;
                    }
                }
                if keyed && !anim.contains_key(&base) {
                    *value = shown;
                }
                value_changed = edited;
                anim_changed |= keyed;
            }
            Value::Bool(value) => {
                value_changed = param_row(ui, schema.label, |ui| theme::switch(ui, value, ""));
            }
            Value::Enum(value) => {
                let pairs: Vec<(usize, &'static str)> = schema
                    .options
                    .iter()
                    .enumerate()
                    .map(|(option, label)| (option, *label))
                    .collect();
                value_changed =
                    param_row(ui, schema.label, |ui| theme::segmented(ui, &pairs, value));
            }
            Value::Color(value) => {
                value_changed = param_row(ui, schema.label, |ui| color_editor(ui, value));
            }
            Value::Text(value) => {
                value_changed = param_row(ui, schema.label, |ui| {
                    theme::text_field(ui, value, crate::import::FORMAT_HINT).changed()
                });
                // Visible failure for the file asset: missing, unreadable and
                // malformed files all render empty, so say which one happened.
                if kind == NodeKind::File && !value.trim().is_empty() {
                    if let Some(error) = file_status(value.trim()) {
                        ui.label(
                            egui::RichText::new(format!(
                                "{error} · this node renders empty geometry"
                            ))
                            .font(theme::body_small())
                            .color(theme::ERROR),
                        );
                    }
                }
                if kind == NodeKind::AttributeWrangle && !value.trim().is_empty() {
                    if let Err(error) = crate::vex::compile(value) {
                        ui.label(
                            egui::RichText::new(format!(
                                "{error} · this node returns its input unchanged"
                            ))
                            .font(theme::body_small())
                            .color(theme::ERROR),
                        );
                    }
                }
            }
            Value::Vec3(value) => {
                let components = schema.components.clamp(1, 3);
                let mut shown = [value.x, value.y, value.z];
                for component in 0..components {
                    let channel = anim::channel(index, component);
                    if let Some(resolved) = anim.get(&channel).and_then(|curve| curve.value(frame))
                    {
                        shown[component] = resolved;
                    }
                }
                let mut edits = [false; 3];
                let mut keyed = false;
                param_row(ui, schema.label, |ui| {
                    ui.horizontal(|ui| {
                        for component in 0..components {
                            edits[component] =
                                theme::number_field(ui, &mut shown[component], schema.step);
                            let axis = ["X", "Y", "Z"][component];
                            ui.label(
                                egui::RichText::new(axis)
                                    .font(theme::label_small())
                                    .color(theme::ON_SURFACE_VARIANT),
                            );
                            let channel = anim::channel(index, component);
                            keyed |= key_editor(ui, anim, channel, frame, shown[component]);
                        }
                    });
                });
                for component in 0..components {
                    let channel = anim::channel(index, component);
                    if edits[component] {
                        value_changed = true;
                        match component {
                            0 => value.x = shown[component],
                            1 => value.y = shown[component],
                            _ => value.z = shown[component],
                        }
                        if anim.contains_key(&channel) {
                            let _ = anim
                                .entry(channel)
                                .or_insert_with(Channel::default)
                                .set(frame, shown[component]);
                            anim_changed = true;
                        }
                    }
                    if keyed && !anim.contains_key(&channel) {
                        match component {
                            0 => value.x = shown[component],
                            1 => value.y = shown[component],
                            _ => value.z = shown[component],
                        }
                        value_changed = true;
                    }
                }
                anim_changed |= keyed;
            }
        }

        changed |= value_changed || anim_changed;
    }
    changed
}

/// A settings row: quiet label on the left, control filling the rest.
fn param_row<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    // Narrow inspector: stack the caption above full-width controls so vectors
    // and key diamonds never overflow the pane.
    if ui.available_width() < theme::COMPACT_INSPECTOR_WIDTH {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(
                egui::RichText::new(label.to_uppercase())
                    .font(theme::mono(8.5))
                    .color(theme::ON_SURFACE_VARIANT),
            );
            ui.horizontal(|ui| add(ui)).inner
        })
        .inner
    } else {
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            ui.add_sized(
                [96.0, 20.0],
                egui::Label::new(
                    egui::RichText::new(label)
                        .font(theme::body_small())
                        .color(theme::ON_SURFACE_VARIANT),
                ),
            );
            add(ui)
        })
        .inner
    }
}

/// A small diamond that sets a key at `frame` (Alt-click removes it).
fn key_editor(ui: &mut egui::Ui, anim: &mut Anim, channel: u32, frame: f32, value: f32) -> bool {
    let has_key = anim.get(&channel).is_some_and(|curve| curve.has_key(frame));
    let has_any = anim.get(&channel).is_some_and(|curve| !curve.is_empty());
    let (rect, response) = ui.allocate_exact_size(egui::vec2(18.0, 22.0), egui::Sense::click());
    let center = rect.center();
    let radius = 4.2;
    let points = vec![
        egui::pos2(center.x, center.y - radius),
        egui::pos2(center.x + radius, center.y),
        egui::pos2(center.x, center.y + radius),
        egui::pos2(center.x - radius, center.y),
    ];
    let painter = ui.painter();
    if response.hovered() {
        painter.circle_filled(center, 8.0, theme::PRIMARY.gamma_multiply(0.12));
    }
    match (has_key, has_any) {
        (true, _) => {
            painter.add(egui::Shape::convex_polygon(
                points,
                theme::PRIMARY,
                egui::Stroke::NONE,
            ));
        }
        (false, true) => {
            painter.add(egui::Shape::closed_line(
                points,
                egui::Stroke::new(1.4, theme::PRIMARY),
            ));
        }
        (false, false) => {
            painter.add(egui::Shape::closed_line(
                points,
                egui::Stroke::new(1.0, theme::OUTLINE.gamma_multiply(0.85)),
            ));
        }
    }

    let mut changed = false;
    if response.clicked() {
        let alt = ui.input(|input| input.modifiers.alt);
        if alt {
            if let Some(curve) = anim.get_mut(&channel) {
                curve.remove(frame);
                if curve.is_empty() {
                    anim.remove(&channel);
                }
                changed = true;
            }
        } else {
            let curve = anim.entry(channel).or_insert_with(Channel::default);
            curve.set(frame, value);
            changed = true;
        }
    }
    response.on_hover_text(format!(
        "Key at frame {:.0} (Alt-click removes)\nValue {:.2}",
        frame, value
    ));
    changed
}

fn color_editor(ui: &mut egui::Ui, color: &mut Vec3) -> bool {
    let mut rgb = [color.x, color.y, color.z];
    let changed = ui.color_edit_button_rgb(&mut rgb).changed();
    if changed {
        *color = Vec3::new(rgb[0], rgb[1], rgb[2]);
    }
    changed
}

// ---- operators ----------------------------------------------------------------

/// Noise displacement along the vertex normal, in the spirit of a Mountain SOP.
pub fn displace_mountain(
    geo: &mut Geometry,
    amplitude: f32,
    frequency: f32,
    octaves: u32,
    lacunarity: f32,
    seed: u32,
) {
    if geo.is_empty() || amplitude == 0.0 {
        return;
    }
    geo.compute_normals();
    let perlin = noise::Perlin::new(seed);
    let octaves = octaves.clamp(1, 8);
    let mut normalization: f32 = 0.0;
    let mut weight = 1.0;
    for _ in 0..octaves {
        normalization += weight;
        weight *= 0.5;
    }

    for i in 0..geo.point_count() {
        let point = geo.positions[i];
        let mut sum = 0.0;
        let mut weight = 1.0;
        let mut scale = frequency;
        for _ in 0..octaves {
            sum += weight
                * perlin.get([
                    (point.x * scale) as f64,
                    (point.y * scale) as f64,
                    (point.z * scale) as f64,
                ]) as f32;
            weight *= 0.5;
            scale *= lacunarity;
        }
        let displacement = sum / normalization.max(f32::EPSILON) * amplitude;
        geo.positions[i] = point + geo.normals[i] * displacement;
    }
    geo.compute_normals();
}

/// Rotate points around the object centre on `axis`, spiralling along it.
pub fn twist(geo: &mut Geometry, angle_degrees: f32, axis: usize) {
    if geo.is_empty() {
        return;
    }
    let bounds = geo.bounds();
    let center = bounds.center();
    let axis_vector = match axis {
        0 => Vec3::X,
        1 => Vec3::Y,
        _ => Vec3::Z,
    };
    let extent = match axis {
        0 => bounds.size().x,
        1 => bounds.size().y,
        _ => bounds.size().z,
    }
    .max(0.0001);

    for i in 0..geo.point_count() {
        let local = geo.positions[i] - center;
        let t = local.dot(axis_vector) / extent + 0.5;
        let rotation = glam::Quat::from_axis_angle(axis_vector, angle_degrees.to_radians() * t);
        geo.positions[i] = center + rotation * local;
        geo.normals[i] = (rotation * geo.normals[i]).normalize_or_zero();
    }
    if geo.tri_count() > 0 {
        geo.compute_normals();
    }
}

/// Write `Cd`, either flat or as a gradient across the object bounds.
pub fn apply_color(geo: &mut Geometry, a: Vec3, b: Vec3, gradient: bool, axis: usize) {
    if geo.is_empty() {
        return;
    }
    if !gradient {
        for color in &mut geo.colors {
            *color = a;
        }
        return;
    }
    let bounds = geo.bounds();
    let center = bounds.center();
    let extent = match axis {
        0 => bounds.size().x,
        1 => bounds.size().y,
        _ => bounds.size().z,
    }
    .max(0.0001);
    for i in 0..geo.point_count() {
        let local = geo.positions[i] - center;
        let value = match axis {
            0 => local.x,
            1 => local.y,
            _ => local.z,
        };
        let t = (value / extent + 0.5).clamp(0.0, 1.0);
        geo.colors[i] = a.lerp(b, t);
    }
}

/// Instance `source` onto every point of `target`.
pub fn copy_to_points(
    source: Option<&Geometry>,
    target: Option<&Geometry>,
    align_to_normal: bool,
    scale_by_pscale: bool,
    scale: f32,
) -> Geometry {
    let (Some(source), Some(target)) = (source, target) else {
        return Geometry::new();
    };
    if source.is_empty() || target.is_empty() || source.tri_count() == 0 {
        return Geometry::new();
    }

    let mut out = Geometry::new();
    let instances = target
        .point_count()
        .min(MAX_POINTS / source.point_count().max(1));

    for i in 0..instances {
        let position = target.positions[i];
        let mut instance_scale = scale;
        if scale_by_pscale {
            instance_scale *= target.pscale[i];
        }
        let rotation = if align_to_normal {
            let normal = target.normals[i].normalize_or(Vec3::Y);
            glam::Quat::from_rotation_arc(Vec3::Y, normal)
        } else {
            glam::Quat::IDENTITY
        };
        let matrix = glam::Mat4::from_scale_rotation_translation(
            Vec3::splat(instance_scale),
            rotation,
            position,
        );
        let copy = source.transformed(matrix, target.colors[i]);
        out.append(&copy);
    }
    out
}

/// Serialise the current detail as Wavefront OBJ (points carry `Cd` as
/// extended vertex colours and normals as `vn`).
pub fn to_obj(geo: &Geometry, name: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(geo.point_count() * 64);
    let _ = writeln!(out, "# stream procedural export");
    let _ = writeln!(out, "o {}", name);
    for i in 0..geo.point_count() {
        let p = geo.positions[i];
        let c = geo.colors[i];
        let _ = writeln!(
            out,
            "v {:.6} {:.6} {:.6} {:.4} {:.4} {:.4}",
            p.x, p.y, p.z, c.x, c.y, c.z
        );
    }
    for normal in &geo.normals {
        let _ = writeln!(out, "vn {:.6} {:.6} {:.6}", normal.x, normal.y, normal.z);
    }
    for tri in geo.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] + 1, tri[1] + 1, tri[2] + 1);
        let _ = writeln!(out, "f {a}//{a} {b}//{b} {c}//{c}");
    }
    out
}

/// Serialise the detail as ASCII USD (`.usda`) with one static mesh prim.
/// Quads and n-gons arrive as triangle Fans in `faceVertexCounts`, matching the
/// triangle-only SOP model.
pub fn to_usda(geo: &Geometry, name: &str) -> String {
    use std::fmt::Write as _;
    let ident: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    let ident = if ident.is_empty() || ident.starts_with(|c: char| c.is_ascii_digit()) {
        format!("Mesh_{ident}")
    } else {
        ident
    };
    let mut out = String::with_capacity(geo.point_count() * 40);
    let _ = writeln!(out, "#usda 1.0");
    let _ = writeln!(out, "(");
    let _ = writeln!(out, "    defaultPrim = \"Root\"");
    let _ = writeln!(out, ")");
    let _ = writeln!(out);
    let _ = writeln!(out, "def Xform \"Root\"");
    let _ = writeln!(out, "{{");
    let _ = writeln!(out, "    def Mesh \"{ident}\"");
    let _ = writeln!(out, "    {{");
    let _ = write!(out, "        int[] faceVertexCounts = [");
    for tri in 0..geo.tri_count() {
        let _ = write!(out, "{}{}", if tri == 0 { "" } else { ", " }, 3);
    }
    let _ = writeln!(out, "]");
    let _ = write!(out, "        int[] faceVertexIndices = [");
    for (index, point) in geo.indices.iter().enumerate() {
        let _ = write!(out, "{}{}", if index == 0 { "" } else { ", " }, point);
    }
    let _ = writeln!(out, "]");
    let _ = write!(out, "        point3f[] points = [");
    for (index, position) in geo.positions.iter().enumerate() {
        let _ = write!(
            out,
            "{}({:.6}, {:.6}, {:.6})",
            if index == 0 { "" } else { ", " },
            position.x,
            position.y,
            position.z
        );
    }
    let _ = writeln!(out, "]");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usd_export_round_trips_through_the_importer() {
        let grid = crate::geometry::grid_mesh(Vec2::splat(2.0), 3);
        let text = to_usda(&grid, "my grid");
        assert!(text.starts_with("#usda 1.0"));
        assert!(text.contains("def Mesh \"my_grid\""));
        let restored = crate::import::load(text.as_bytes(), crate::import::Format::Usd, None)
            .expect("import the exported USDA");
        assert_eq!(restored.point_count(), grid.point_count());
        assert_eq!(restored.tri_count(), grid.tri_count());
        for (left, right) in restored.positions.iter().zip(&grid.positions) {
            assert!((*left - *right).length() < 1e-5, "{left:?} vs {right:?}");
        }
    }

    #[test]
    fn material_color_reaches_every_vertex() {
        let amber = Vec3::new(0.84, 0.55, 0.18);
        let values = Values(vec![
            Value::Color(amber),
            Value::Color(amber),
            Value::Enum(1),
            Value::Enum(1),
        ]);
        let source = geometry::box_mesh(Vec3::splat(1.0), 2);
        let colored = evaluate(NodeKind::Color, &[Some(&source)], &values);
        assert_eq!(colored.colors.len(), colored.positions.len());
        assert!(colored.colors.iter().all(|color| *color == amber));
    }

    #[test]
    fn obj_export_round_trips_through_the_parser() {
        let source = geometry::box_mesh(Vec3::splat(1.0), 2);
        let text = to_obj(&source, "box");
        let parsed = geometry::parse_obj(&text).expect("re-import exported OBJ");
        assert_eq!(parsed.point_count(), source.point_count());
        assert_eq!(parsed.tri_count(), source.tri_count());
        assert!(!parsed.normals.is_empty());
    }

    #[test]
    fn file_sop_imports_every_supported_model_format() {
        let dir = std::env::temp_dir().join(format!(
            "stream-file-sop-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");

        let mut buffer = Vec::new();
        for value in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            buffer.extend_from_slice(&value.to_le_bytes());
        }
        for index in [0u16, 1, 2] {
            buffer.extend_from_slice(&index.to_le_bytes());
        }
        std::fs::write(dir.join("tri.bin"), &buffer).expect("gltf buffer");
        let gltf = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
            "nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
                         {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],
            "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},
                           {"buffer":0,"byteOffset":36,"byteLength":6}],
            "buffers":[{"byteLength":42,"uri":"tri.bin"}]}"#;
        std::fs::write(dir.join("tri.gltf"), gltf).expect("gltf file");

        let stl = "solid t\nfacet normal 0 0 1\n outer loop\n  vertex 0 0 0\n  vertex 1 0 0\n  vertex 0 1 0\n endloop\nendfacet\nendsolid t\n";
        std::fs::write(dir.join("tri.stl"), stl).expect("stl file");
        std::fs::write(dir.join("tri.obj"), "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")
            .expect("obj file");

        for file in ["tri.obj", "tri.stl", "tri.gltf"] {
            let path = dir.join(file);
            let path_text = path.to_string_lossy().to_string();
            let mut values = defaults(NodeKind::File);
            values.0[0] = Value::Text(path_text.clone());
            let geometry = evaluate(NodeKind::File, &[], &values);
            assert_eq!(geometry.tri_count(), 1, "importing {file}");
            assert!(geometry.point_count() >= 3, "importing {file}");
            assert_eq!(file_status(&path_text), None, "importing {file}");
        }

        let missing = dir.join("missing.glb");
        let mut values = defaults(NodeKind::File);
        values.0[0] = Value::Text(missing.to_string_lossy().to_string());
        assert!(evaluate(NodeKind::File, &[], &values).is_empty());
        assert!(file_status(&missing.to_string_lossy()).is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn camera_focal_length_and_light_direction_are_resolved() {
        let camera = camera_pose(&Values(vec![
            Value::Vec3(Vec3::new(1.0, 2.0, 3.0)),
            Value::Vec3(Vec3::ZERO),
            Value::Float(50.0),
            Value::Float(36.0),
        ]));
        let expected = 2.0 * (36.0f32 / 100.0).atan();
        assert!((camera.fov_x - expected).abs() < 1e-5);
        assert!((camera.target - camera.eye).length() > 0.99);

        let light = light_data(&Values(vec![
            Value::Enum(2),
            Value::Color(Vec3::ONE),
            Value::Float(2.0),
            Value::Vec3(Vec3::new(0.0, 5.0, 0.0)),
            Value::Vec3(Vec3::ZERO),
            Value::Float(35.0),
            Value::Float(1.5),
            Value::Float(1.0),
        ]));
        assert_eq!(light.kind, 2);
        assert!((light.direction - Vec3::NEG_Y).length() < 1e-5);
        assert!((light.intensity - 2.0).abs() < 1e-5);
    }
}
