//! A VOP network: typed nodes, wires and one VEX program.
//!
//! The graph is compiled to VEX source in dependency order and then runs
//! through the same VEX parser, cache and interpreter as every wrangle and
//! surface shader. There is no second evaluator. The network lives in one text
//! parameter as JSON, so it saves and loads with the scene.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::geometry::Geometry;
use crate::nodes::{Value, Values};
use crate::vex::RunMode;

thread_local! {
    static LAST_REPORT: RefCell<Option<Report>> = const { RefCell::new(None) };
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static LAST_ERROR_NODE: RefCell<Option<u32>> = const { RefCell::new(None) };
}

/// What the most recent VOP cook did, for the VOP Network pane.
pub fn last_report() -> Option<Report> {
    LAST_REPORT.with(|report| report.borrow().clone())
}

pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

/// The VOP node whose compile error is shown on the canvas, when there is one.
pub fn last_error_node() -> Option<u32> {
    LAST_ERROR_NODE.with(|node| *node.borrow())
}

pub fn clear_last_error() {
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
    LAST_ERROR_NODE.with(|node| *node.borrow_mut() = None);
}

fn record_error(message: &str, node: Option<u32>) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(message.to_string()));
    LAST_ERROR_NODE.with(|slot| *slot.borrow_mut() = node);
}

// ---- sockets and signals ------------------------------------------------------

/// The type of a port. Every wire carries one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketKind {
    Float,
    Int,
    Vector,
    Colour,
}

impl SocketKind {
    pub fn label(self) -> &'static str {
        match self {
            SocketKind::Float => "float",
            SocketKind::Int => "int",
            SocketKind::Vector => "vector",
            SocketKind::Colour => "colour",
        }
    }

    fn from_index(index: i32) -> Self {
        match index {
            1 => SocketKind::Vector,
            2 => SocketKind::Colour,
            _ => SocketKind::Float,
        }
    }

    fn is_vector(self) -> bool {
        matches!(self, SocketKind::Vector | SocketKind::Colour)
    }
}

/// One sampled value in a report or a unit test. The runtime itself uses VEX
/// values; this small type is the read-back shape for the pane and tests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Signal {
    Float(f32),
    Int(i32),
    Vector(glam::Vec3),
    Colour(glam::Vec3),
}

impl Signal {
    /// A float stays a float; a vector or a colour becomes its length.
    pub fn to_float(self) -> f32 {
        match self {
            Signal::Float(value) => value,
            Signal::Int(value) => value as f32,
            Signal::Vector(value) | Signal::Colour(value) => value.length(),
        }
    }

    /// A float becomes a vector with all three parts equal.
    pub fn to_vector(self) -> glam::Vec3 {
        match self {
            Signal::Float(value) => glam::Vec3::splat(value),
            Signal::Int(value) => glam::Vec3::splat(value as f32),
            Signal::Vector(value) | Signal::Colour(value) => value,
        }
    }

    pub fn to_colour(self) -> glam::Vec3 {
        self.to_vector()
    }
}

// ---- the node set -------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VopKind {
    Constant,
    Parameter,
    FloatParameter,
    VectorParameter,
    IntParameter,
    Bind,
    BindExport,
    Global,
    Output,
    Add,
    Subtract,
    Multiply,
    Divide,
    Dot,
    Cross,
    Normalize,
    Length,
    Noise,
    Ramp,
    Clamp,
    Mix,
    Compare,
    Switch,
    Choose,
    Sin,
    Cos,
    Pow,
    Uv,
    Texture,
    GeometryQuery,
    VolumeSample,
    Subnetwork,
    SubInput,
    SubOutput,
    LightColour,
    LightIntensity,
    LightPosition,
    LightDirection,
    LightShadow,
    Lambert,
    Specular,
    Fresnel,
    Bump,
    Displace,
    IllumLoop,
}

impl VopKind {
    pub const ALL: [VopKind; 45] = [
        VopKind::FloatParameter,
        VopKind::VectorParameter,
        VopKind::IntParameter,
        VopKind::Bind,
        VopKind::BindExport,
        VopKind::Global,
        VopKind::Add,
        VopKind::Subtract,
        VopKind::Multiply,
        VopKind::Divide,
        VopKind::Dot,
        VopKind::Cross,
        VopKind::Normalize,
        VopKind::Length,
        VopKind::Sin,
        VopKind::Cos,
        VopKind::Pow,
        VopKind::Clamp,
        VopKind::Mix,
        VopKind::Compare,
        VopKind::Switch,
        VopKind::Choose,
        VopKind::Noise,
        VopKind::Ramp,
        VopKind::Uv,
        VopKind::Texture,
        VopKind::VolumeSample,
        VopKind::GeometryQuery,
        VopKind::Subnetwork,
        VopKind::SubInput,
        VopKind::SubOutput,
        VopKind::Output,
        VopKind::Constant,
        VopKind::Parameter,
        VopKind::LightColour,
        VopKind::LightIntensity,
        VopKind::LightPosition,
        VopKind::LightDirection,
        VopKind::LightShadow,
        VopKind::Lambert,
        VopKind::Specular,
        VopKind::Fresnel,
        VopKind::Bump,
        VopKind::Displace,
        VopKind::IllumLoop,
    ];

    pub fn name(self) -> &'static str {
        match self {
            VopKind::Constant => "Constant",
            VopKind::Parameter => "Parameter",
            VopKind::FloatParameter => "Float Parameter",
            VopKind::VectorParameter => "Vector Parameter",
            VopKind::IntParameter => "Int Parameter",
            VopKind::Bind => "Bind",
            VopKind::BindExport => "Bind Export",
            VopKind::Global => "Global",
            VopKind::Output => "Output",
            VopKind::Add => "Add",
            VopKind::Subtract => "Subtract",
            VopKind::Multiply => "Multiply",
            VopKind::Divide => "Divide",
            VopKind::Dot => "Dot Product",
            VopKind::Cross => "Cross Product",
            VopKind::Normalize => "Normalize",
            VopKind::Length => "Length",
            VopKind::Noise => "Noise",
            VopKind::Ramp => "Ramp",
            VopKind::Clamp => "Clamp",
            VopKind::Mix => "Mix",
            VopKind::Compare => "Compare",
            VopKind::Switch => "Switch",
            VopKind::Choose => "If/Choose",
            VopKind::Sin => "Sin",
            VopKind::Cos => "Cos",
            VopKind::Pow => "Power",
            VopKind::Uv => "UV",
            VopKind::Texture => "Texture",
            VopKind::GeometryQuery => "Geometry Query",
            VopKind::VolumeSample => "Volume Sample",
            VopKind::Subnetwork => "Subnetwork",
            VopKind::SubInput => "Sub Input",
            VopKind::SubOutput => "Sub Output",
            VopKind::LightColour => "Light Colour",
            VopKind::LightIntensity => "Light Intensity",
            VopKind::LightPosition => "Light Position",
            VopKind::LightDirection => "Light Direction",
            VopKind::LightShadow => "Light Shadow",
            VopKind::Lambert => "Lambert",
            VopKind::Specular => "Specular",
            VopKind::Fresnel => "Fresnel",
            VopKind::Bump => "Bump",
            VopKind::Displace => "Displace on Surface",
            VopKind::IllumLoop => "Illum Loop",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let cleaned: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        let want = match cleaned.as_str() {
            "dot" | "dotproduct" => "dotproduct",
            "cross" | "crossproduct" => "crossproduct",
            "pow" | "power" => "power",
            "if" | "choose" | "ifchoose" => "ifchoose",
            "parameterfloat" | "float" | "floatparameter" => "floatparameter",
            "parametervector" | "vector" | "vectorparameter" => "vectorparameter",
            "parameterint" | "int" | "intparameter" => "intparameter",
            "globalvariables" | "globalvariable" | "global" => "global",
            "bindexport" => "bindexport",
            "subnet" | "subnetwork" => "subnetwork",
            "subinput" | "subin" => "subinput",
            "suboutput" | "subout" => "suboutput",
            "geometryquery" | "geometry" => "geometryquery",
            "volumesample" | "volumesampler" => "volumesample",
            "filetexture" | "texture" => "texture",
            "lightcolor" => "lightcolour",
            "displace" | "displacesurface" => "displaceonsurface",
            "illum" => "illumloop",
            _ => cleaned.as_str(),
        };
        VopKind::ALL.iter().copied().find(|kind| {
            let candidate: String = kind
                .name()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect();
            candidate == want
        })
    }

    pub fn is_known(name: &str) -> bool {
        VopKind::from_name(name).is_some()
    }

    pub fn input_names(self) -> &'static [&'static str] {
        match self {
            VopKind::Constant
            | VopKind::Parameter
            | VopKind::FloatParameter
            | VopKind::VectorParameter
            | VopKind::IntParameter
            | VopKind::Bind
            | VopKind::Global
            | VopKind::Uv => &[],
            VopKind::Add
            | VopKind::Subtract
            | VopKind::Multiply
            | VopKind::Divide
            | VopKind::Dot
            | VopKind::Cross
            | VopKind::Pow
            | VopKind::Compare => &["a", "b"],
            VopKind::Normalize | VopKind::Length | VopKind::Sin | VopKind::Cos | VopKind::Ramp => {
                &["v"]
            }
            VopKind::Noise => &["p"],
            VopKind::Mix => &["a", "b", "t"],
            VopKind::Clamp => &["value", "min", "max"],
            VopKind::Switch => &["a", "b", "index"],
            VopKind::Choose => &["condition", "a", "b"],
            VopKind::BindExport | VopKind::Output => &["value"],
            VopKind::Lambert => &["normal", "light"],
            VopKind::Specular => &["normal", "light", "view"],
            VopKind::Fresnel => &["normal", "view"],
            VopKind::Bump => &["normal", "height"],
            VopKind::Displace => &["position", "normal", "amount"],
            VopKind::IllumLoop => &["base colour", "normal", "light colour", "light direction"],
            VopKind::LightShadow => &["position", "direction"],
            VopKind::LightColour
            | VopKind::LightIntensity
            | VopKind::LightPosition
            | VopKind::LightDirection => &[],
            VopKind::Texture => &["uv"],
            VopKind::GeometryQuery => &["position", "index"],
            VopKind::VolumeSample => &["position"],
            VopKind::Subnetwork => &["in A", "in B"],
            VopKind::SubInput => &[],
            VopKind::SubOutput => &["value"],
        }
    }

    pub fn input_kinds(self) -> &'static [SocketKind] {
        match self {
            VopKind::Constant
            | VopKind::Parameter
            | VopKind::FloatParameter
            | VopKind::VectorParameter
            | VopKind::IntParameter
            | VopKind::Bind
            | VopKind::Global
            | VopKind::Uv => &[],
            VopKind::Add
            | VopKind::Subtract
            | VopKind::Multiply
            | VopKind::Divide
            | VopKind::Pow
            | VopKind::Sin
            | VopKind::Cos
            | VopKind::Ramp => &[SocketKind::Float, SocketKind::Float],
            VopKind::Compare => &[SocketKind::Float, SocketKind::Float],
            VopKind::Clamp => &[SocketKind::Float, SocketKind::Float, SocketKind::Float],
            VopKind::Switch => &[SocketKind::Float, SocketKind::Float, SocketKind::Float],
            VopKind::Choose => &[SocketKind::Float, SocketKind::Float, SocketKind::Float],
            VopKind::Mix => &[SocketKind::Colour, SocketKind::Colour, SocketKind::Float],
            VopKind::Dot | VopKind::Cross => &[SocketKind::Vector, SocketKind::Vector],
            VopKind::Normalize | VopKind::Length => &[SocketKind::Vector],
            VopKind::Noise => &[SocketKind::Vector],
            VopKind::BindExport | VopKind::Output => &[SocketKind::Float],
            VopKind::Lambert => &[SocketKind::Vector, SocketKind::Vector],
            VopKind::Specular => &[SocketKind::Vector, SocketKind::Vector, SocketKind::Vector],
            VopKind::Fresnel => &[SocketKind::Vector, SocketKind::Vector],
            VopKind::Bump => &[SocketKind::Vector, SocketKind::Float],
            VopKind::Displace => &[SocketKind::Vector, SocketKind::Vector, SocketKind::Float],
            VopKind::IllumLoop => &[
                SocketKind::Colour,
                SocketKind::Vector,
                SocketKind::Colour,
                SocketKind::Vector,
            ],
            VopKind::LightShadow => &[SocketKind::Vector, SocketKind::Vector],
            VopKind::LightColour
            | VopKind::LightIntensity
            | VopKind::LightPosition
            | VopKind::LightDirection => &[],
            VopKind::Texture => &[SocketKind::Vector],
            VopKind::GeometryQuery => &[SocketKind::Vector, SocketKind::Float],
            VopKind::VolumeSample => &[SocketKind::Vector],
            VopKind::Subnetwork => &[SocketKind::Vector, SocketKind::Vector],
            VopKind::SubInput => &[],
            VopKind::SubOutput => &[SocketKind::Float],
        }
    }

    /// The declared output type when it does not depend on the wires.
    pub fn output_kind(self, values: &[f32]) -> SocketKind {
        match self {
            VopKind::Constant => {
                SocketKind::from_index(values.first().copied().unwrap_or(0.0) as i32)
            }
            VopKind::Parameter => match values.first().copied().unwrap_or(0.0) as i32 {
                1 | 2 | 3 => SocketKind::Vector,
                _ => SocketKind::Float,
            },
            VopKind::FloatParameter => SocketKind::Float,
            VopKind::VectorParameter => SocketKind::Vector,
            VopKind::IntParameter => SocketKind::Int,
            VopKind::Bind => match values.first().copied().unwrap_or(0.0) as i32 {
                1 => SocketKind::Vector,
                2 => SocketKind::Int,
                _ => SocketKind::Float,
            },
            VopKind::BindExport => match values.first().copied().unwrap_or(0.0) as i32 {
                1 => SocketKind::Vector,
                2 => SocketKind::Int,
                _ => SocketKind::Float,
            },
            VopKind::Global => SocketKind::Float,
            VopKind::Output => SocketKind::Float,
            VopKind::Dot
            | VopKind::Length
            | VopKind::Sin
            | VopKind::Cos
            | VopKind::Pow
            | VopKind::Compare
            | VopKind::Noise => SocketKind::Float,
            VopKind::Cross | VopKind::Normalize => SocketKind::Vector,
            VopKind::Clamp => SocketKind::Float,
            VopKind::Ramp | VopKind::Mix => SocketKind::Colour,
            VopKind::Add
            | VopKind::Subtract
            | VopKind::Multiply
            | VopKind::Divide
            | VopKind::Switch
            | VopKind::Choose => SocketKind::Float,
            VopKind::Uv => SocketKind::Vector,
            VopKind::Texture => {
                if values.get(6).copied().unwrap_or(0.0) > 0.5 {
                    SocketKind::Vector
                } else {
                    SocketKind::Colour
                }
            }
            VopKind::GeometryQuery => {
                if values.first().copied().unwrap_or(0.0) as i32 == 4 {
                    SocketKind::Vector
                } else {
                    SocketKind::Float
                }
            }
            VopKind::VolumeSample => SocketKind::Float,
            VopKind::LightColour | VopKind::IllumLoop => SocketKind::Colour,
            VopKind::LightIntensity | VopKind::LightShadow => SocketKind::Float,
            VopKind::LightPosition
            | VopKind::LightDirection
            | VopKind::Bump
            | VopKind::Displace => SocketKind::Vector,
            VopKind::Lambert | VopKind::Specular | VopKind::Fresnel => SocketKind::Float,
            VopKind::Subnetwork | VopKind::SubInput => SocketKind::Vector,
            VopKind::SubOutput => SocketKind::Float,
        }
    }

    /// The stored values a fresh node starts with.
    pub fn defaults(self) -> Vec<f32> {
        match self {
            VopKind::Constant => vec![0.0, 0.0, 0.0, 0.0],
            VopKind::Parameter => vec![0.0],
            VopKind::FloatParameter => vec![0.0],
            VopKind::VectorParameter => vec![0.0, 0.0, 0.0],
            VopKind::IntParameter => vec![0.0],
            VopKind::Bind => vec![0.0],
            VopKind::BindExport => vec![0.0],
            VopKind::Output => vec![0.0],
            VopKind::Global => vec![0.0],
            VopKind::Noise => vec![3.0, 1.0, 0.0, 0.0, 0.0],
            VopKind::Ramp => vec![
                0.0, 0.33, 0.66, 1.0, // stop positions
                0.02, 0.02, 0.05, // stop 0 colour
                0.15, 0.30, 0.75, // stop 1 colour
                0.95, 0.45, 0.12, // stop 2 colour
                1.0, 1.0, 1.0, // stop 3 colour
            ],
            VopKind::Compare => vec![0.0],
            // Tiling U/V, Offset U/V, UV set, wrap mode, normal map mode, normal strength.
            VopKind::Texture => vec![1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            VopKind::GeometryQuery => vec![0.0],
            VopKind::LightColour => vec![1.0, 1.0, 1.0],
            VopKind::LightIntensity => vec![1.0],
            VopKind::LightPosition => vec![2.0, 3.0, 2.0],
            VopKind::LightDirection => vec![0.0, -1.0, 0.0],
            VopKind::Specular => vec![0.25],
            VopKind::Fresnel => vec![1.5],
            VopKind::Bump => vec![1.0],
            VopKind::IllumLoop => vec![1.0],
            VopKind::SubInput => vec![0.0],
            _ => Vec::new(),
        }
    }

    /// The default text fields a fresh node starts with.
    pub fn default_text(self) -> Vec<String> {
        match self {
            VopKind::Bind | VopKind::BindExport => vec![String::new()],
            VopKind::Global => vec!["P".to_string()],
            VopKind::Output => vec!["Cd".to_string()],
            VopKind::FloatParameter | VopKind::VectorParameter | VopKind::IntParameter => {
                vec![String::new()]
            }
            VopKind::Uv => vec!["uv".to_string()],
            VopKind::Texture => vec![String::new()],
            VopKind::VolumeSample => vec!["density".to_string()],
            VopKind::GeometryQuery => vec!["P".to_string()],
            _ => Vec::new(),
        }
    }

    /// The labels of the stored values, for the property editor and the docs.
    pub fn value_labels(self) -> &'static [&'static str] {
        match self {
            VopKind::Constant => &["Type", "X", "Y", "Z"],
            VopKind::Parameter => &["Source"],
            VopKind::FloatParameter => &["Value"],
            VopKind::VectorParameter => &["X", "Y", "Z"],
            VopKind::IntParameter => &["Value"],
            VopKind::Bind => &["Type"],
            VopKind::BindExport => &["Type"],
            VopKind::Output => &[],
            VopKind::Global => &[],
            VopKind::Noise => &["Frequency", "Amplitude", "Offset X", "Offset Y", "Offset Z"],
            VopKind::Ramp => &[
                "Stop 0",
                "Stop 1",
                "Stop 2",
                "Stop 3",
                "Colour 0 R",
                "Colour 0 G",
                "Colour 0 B",
                "Colour 1 R",
                "Colour 1 G",
                "Colour 1 B",
                "Colour 2 R",
                "Colour 2 G",
                "Colour 2 B",
                "Colour 3 R",
                "Colour 3 G",
                "Colour 3 B",
            ],
            VopKind::Compare => &["Test"],
            VopKind::GeometryQuery => &["Query"],
            VopKind::LightColour => &["R", "G", "B"],
            VopKind::LightIntensity => &["Intensity"],
            VopKind::LightPosition | VopKind::LightDirection => &["X", "Y", "Z"],
            VopKind::Specular => &["Roughness"],
            VopKind::Fresnel => &["IOR"],
            VopKind::Bump => &["Scale"],
            VopKind::IllumLoop => &["Intensity"],
            VopKind::SubInput => &["Port"],
            _ => &[],
        }
    }

    pub fn value_choice(self, index: usize) -> Option<&'static [&'static str]> {
        match (self, index) {
            (VopKind::Constant, 0) => Some(&["Float", "Vector", "Colour"]),
            (VopKind::Parameter, 0) => Some(&[
                "Attribute",
                "Attribute vector",
                "P",
                "N",
                "Point number",
                "Primitive number",
            ]),
            (VopKind::Bind, 0) | (VopKind::BindExport, 0) => Some(&["Float", "Vector", "Int"]),
            (VopKind::Compare, 0) => {
                Some(&["a < b", "a <= b", "a > b", "a >= b", "a == b", "a != b"])
            }
            (VopKind::GeometryQuery, 0) => Some(&[
                "Point count",
                "Primitive count",
                "Nearest point",
                "Neighbour count",
                "Point position",
            ]),
            (VopKind::SubInput, 0) => Some(&["in A", "in B"]),
            (VopKind::Texture, 4) => Some(&["uv", "uv2"]),
            (VopKind::Texture, 5) => Some(&["Repeat", "Clamp", "Mirror"]),
            (VopKind::Texture, 6) => Some(&["Colour", "Normal Map"]),
            _ => None,
        }
    }

    pub fn text_labels(self) -> &'static [&'static str] {
        match self {
            VopKind::Bind | VopKind::BindExport => &["Name"],
            VopKind::Global => &["Variable"],
            VopKind::Output => &["Target"],
            VopKind::FloatParameter | VopKind::VectorParameter | VopKind::IntParameter => {
                &["Label"]
            }
            VopKind::Uv => &["UV Set"],
            VopKind::Texture => &["File"],
            VopKind::GeometryQuery => &["Attribute"],
            VopKind::VolumeSample => &["Volume"],
            _ => &[],
        }
    }

    pub fn text_choice(self, index: usize) -> Option<&'static [&'static str]> {
        match (self, index) {
            (VopKind::Global, 0) => Some(&["P", "N", "uv", "Time"]),
            (VopKind::Uv, 0) => Some(&["uv", "uv2"]),
            _ => None,
        }
    }
}

// ---- the graph ----------------------------------------------------------------

/// One VOP node: its kind, one wire per input socket, stored values, text
/// fields and canvas position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VopNode {
    pub id: u32,
    pub kind: String,
    #[serde(default)]
    pub inputs: Vec<Option<u32>>,
    #[serde(default)]
    pub values: Vec<f32>,
    #[serde(default)]
    pub text: Vec<String>,
    #[serde(default)]
    pub pos: [f32; 2],
    /// The user-facing name of this node; empty uses kind and id.
    #[serde(default)]
    pub name: String,
    /// The nested network of a Subnetwork node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subnet: Option<Box<Graph>>,
}

impl VopNode {
    pub fn kind_of(&self) -> Option<VopKind> {
        VopKind::from_name(&self.kind)
    }

    pub fn display_name(&self) -> String {
        if self.name.trim().is_empty() {
            let kind = self
                .kind_of()
                .map(VopKind::name)
                .unwrap_or(self.kind.as_str());
            format!("{kind} {}", self.id)
        } else {
            self.name.trim().to_string()
        }
    }

    pub fn input(&self, slot: usize) -> Option<u32> {
        self.inputs.get(slot).copied().flatten()
    }

    pub fn output_kind(&self) -> SocketKind {
        if self.kind_of() == Some(VopKind::Subnetwork) {
            if let Some(sub) = self.subnet.as_deref() {
                if let Some(out) = sub
                    .nodes
                    .iter()
                    .rev()
                    .find(|node| node.kind_of() == Some(VopKind::SubOutput))
                    && let Some(source) = out.input(0)
                {
                    return sub.inferred_kind(source, &mut BTreeSet::new());
                }
            }
            return SocketKind::Vector;
        }
        match self.kind_of() {
            Some(kind) => kind.output_kind(&self.values),
            None => SocketKind::Float,
        }
    }

    pub fn text_field(&self, index: usize) -> &str {
        self.text.get(index).map(String::as_str).unwrap_or("")
    }

    pub fn ensure_text(&mut self, index: usize, default: &str) {
        while self.text.len() <= index {
            self.text.push(default.to_string());
        }
    }
}

/// One legacy output: a wire and the attribute name it writes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VopOutput {
    pub name: String,
    pub from: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Graph {
    #[serde(default)]
    pub nodes: Vec<VopNode>,
    #[serde(default)]
    pub outputs: Vec<VopOutput>,
}

impl Graph {
    pub fn parse(text: &str) -> Result<Graph, String> {
        if text.trim().is_empty() {
            return Ok(Graph::default_graph());
        }
        let mut graph: Graph = serde_json::from_str(text)
            .map_err(|error| format!("VOP Network could not read its graph: {error}"))?;
        for node in &mut graph.nodes {
            let Some(kind) = node.kind_of() else {
                return Err(format!(
                    "VOP Network has no node called {} (node {})",
                    node.kind, node.id
                ));
            };
            // Older saved graphs have no text or position fields.
            if node.text.is_empty() {
                node.text = kind.default_text();
            }
            if node.inputs.is_empty() && !kind.input_names().is_empty() {
                node.inputs = vec![None; kind.input_names().len()];
            }
        }
        if graph.nodes.len() > 1 && graph.nodes.iter().all(|node| node.pos == [0.0, 0.0]) {
            graph.layout();
        }
        Ok(graph)
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Every Texture node in the graph with a missing or bad image reference.
    pub fn texture_problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for node in &self.nodes {
            if node.kind_of() == Some(VopKind::Texture)
                && let Err(error) = crate::texture::validate_reference(node.text_field(0))
            {
                problems.push(format!("Texture node {}: {error}", node.id));
            }
            if let Some(subnet) = node.subnet.as_deref() {
                problems.extend(subnet.texture_problems());
            }
        }
        problems
    }

    /// Spread nodes on a simple left-to-right grid when a graph arrives with no
    /// positions. Used for old graphs and for graphs built in scripts.
    pub fn layout(&mut self) {
        let mut depth: BTreeMap<u32, usize> = BTreeMap::new();
        for node in &self.nodes {
            let mut level = 0;
            for source in node.inputs.iter().flatten() {
                if let Some(parent) = self.nodes.iter().find(|n| n.id == *source) {
                    level = level.max(depth.get(&parent.id).copied().unwrap_or(0) + 1);
                }
            }
            depth.insert(node.id, level);
        }
        let mut rows: BTreeMap<usize, usize> = BTreeMap::new();
        for node in &mut self.nodes {
            let level = depth.get(&node.id).copied().unwrap_or(0);
            let row = rows.entry(level).or_insert(0);
            node.pos = [level as f32 * 220.0, *row as f32 * 96.0];
            *row += 1;
        }
    }

    /// The graph a node starts with: noise into a four-stop ramp, written to Cd.
    pub fn default_graph() -> Graph {
        Graph {
            nodes: vec![
                VopNode {
                    id: 1,
                    kind: "Noise".to_string(),
                    inputs: vec![None],
                    values: VopKind::Noise.defaults(),
                    text: Vec::new(),
                    pos: [0.0, 0.0],
                    name: "noise".to_string(),
                    subnet: None,
                },
                VopNode {
                    id: 2,
                    kind: "Ramp".to_string(),
                    inputs: vec![Some(1)],
                    values: VopKind::Ramp.defaults(),
                    text: Vec::new(),
                    pos: [220.0, 0.0],
                    name: "ramp".to_string(),
                    subnet: None,
                },
            ],
            outputs: vec![VopOutput {
                name: "Cd".to_string(),
                from: 2,
            }],
        }
    }

    pub fn node(&self, id: u32) -> Option<&VopNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn node_mut(&mut self, id: u32) -> Option<&mut VopNode> {
        self.nodes.iter_mut().find(|node| node.id == id)
    }

    pub fn next_id(&self) -> u32 {
        self.nodes.iter().map(|node| node.id).max().unwrap_or(0) + 1
    }

    /// Add a node of `kind`, wired to the newest compatible node if one fits.
    pub fn add(&mut self, kind: VopKind) -> u32 {
        let id = self.next_id();
        let mut node = VopNode {
            id,
            kind: kind.name().to_string(),
            inputs: vec![None; kind.input_names().len()],
            values: kind.defaults(),
            text: kind.default_text(),
            pos: [
                (self.nodes.len() % 4) as f32 * 210.0,
                (self.nodes.len() / 4) as f32 * 96.0,
            ],
            name: String::new(),
            subnet: None,
        };
        for slot in 0..kind.input_names().len() {
            if let Some(source) = self
                .nodes
                .iter()
                .rev()
                .find(|candidate| self.compatible(kind, slot, candidate.id))
            {
                node.inputs[slot] = Some(source.id);
            }
        }
        self.nodes.push(node);
        id
    }

    fn compatible(&self, kind: VopKind, slot: usize, candidate: u32) -> bool {
        let wanted = kind
            .input_kinds()
            .get(slot)
            .copied()
            .unwrap_or(SocketKind::Float);
        let actual = self.inferred_kind(candidate, &mut BTreeSet::new());
        match wanted {
            SocketKind::Float | SocketKind::Int => !actual.is_vector() || kind != VopKind::Ramp,
            _ => true,
        }
    }

    /// Copy selected nodes and the wires between them into a small graph.
    /// The copied graph uses fresh ids starting at 1, so selecting the whole
    /// network copies it unchanged.
    pub fn extract(&self, selected: &[u32]) -> Graph {
        let chosen: BTreeSet<u32> = selected.iter().copied().collect();
        let order: Vec<u32> = self
            .nodes
            .iter()
            .filter(|node| chosen.contains(&node.id))
            .map(|node| node.id)
            .collect();
        let map: BTreeMap<u32, u32> = order
            .iter()
            .enumerate()
            .map(|(index, id)| (*id, index as u32 + 1))
            .collect();
        let nodes = self
            .nodes
            .iter()
            .filter(|node| chosen.contains(&node.id))
            .map(|node| {
                let mut clone = node.clone();
                clone.id = map[&node.id];
                clone.inputs = node
                    .inputs
                    .iter()
                    .map(|source| source.and_then(|id| map.get(&id).copied()))
                    .collect();
                clone
            })
            .collect();
        let outputs = self
            .outputs
            .iter()
            .filter_map(|output| {
                map.get(&output.from).map(|from| VopOutput {
                    name: output.name.clone(),
                    from: *from,
                })
            })
            .collect();
        Graph { nodes, outputs }
    }

    /// Paste a copied graph into this one, moving it by `offset` and giving its
    /// nodes new ids. Returns the new node ids.
    pub fn paste(&mut self, copied: &Graph, offset: [f32; 2]) -> Vec<u32> {
        let base = self.next_id();
        let map: BTreeMap<u32, u32> = copied
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id, base + index as u32))
            .collect();
        let mut added = Vec::new();
        for node in &copied.nodes {
            let mut clone = node.clone();
            clone.id = map[&node.id];
            clone.pos = [node.pos[0] + offset[0], node.pos[1] + offset[1]];
            clone.inputs = node
                .inputs
                .iter()
                .map(|source| source.and_then(|id| map.get(&id).copied()))
                .collect();
            added.push(clone.id);
            self.nodes.push(clone);
        }
        for output in &copied.outputs {
            if let Some(from) = map.get(&output.from) {
                self.outputs.push(VopOutput {
                    name: output.name.clone(),
                    from: *from,
                });
            }
        }
        added
    }

    /// Remove a node, its wires and any output that read from it.
    pub fn remove(&mut self, id: u32) {
        self.nodes.retain(|node| node.id != id);
        for node in &mut self.nodes {
            for slot in &mut node.inputs {
                if *slot == Some(id) {
                    *slot = None;
                }
            }
        }
        self.outputs.retain(|output| output.from != id);
    }

    /// Wire input `slot` of `node` to the output of `source`, or clear it.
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
        if self.node(node).is_none() {
            return Vec::new();
        }
        self.nodes
            .iter()
            .filter(|candidate| candidate.id != node)
            .filter(|candidate| candidate.kind_of() != Some(VopKind::Output))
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

    /// The type on one node's output after following its wires.
    pub fn inferred_kind(&self, id: u32, visiting: &mut BTreeSet<u32>) -> SocketKind {
        let Some(node) = self.node(id) else {
            return SocketKind::Float;
        };
        if !visiting.insert(id) {
            return SocketKind::Float;
        }
        let Some(kind) = node.kind_of() else {
            visiting.remove(&id);
            return SocketKind::Float;
        };
        let input = |slot: usize, visiting: &mut BTreeSet<u32>| -> Option<SocketKind> {
            node.input(slot)
                .map(|source| self.inferred_kind(source, visiting))
        };
        let result = match kind {
            VopKind::Global => match node.values.first().copied().unwrap_or(0.0) as i32 {
                3 => SocketKind::Float,
                _ => SocketKind::Vector,
            },
            VopKind::Output | VopKind::BindExport => node
                .input(0)
                .map(|source| self.inferred_kind(source, visiting))
                .unwrap_or_else(|| kind.output_kind(&node.values)),
            VopKind::Add
            | VopKind::Subtract
            | VopKind::Multiply
            | VopKind::Divide
            | VopKind::Pow
            | VopKind::Clamp
            | VopKind::Choose
            | VopKind::Switch => {
                let slots: &[usize] = match kind {
                    VopKind::Choose => &[1, 2],
                    VopKind::Switch => &[0, 1],
                    _ => &[0, 1],
                };
                let kinds: Vec<SocketKind> = slots
                    .iter()
                    .filter_map(|slot| input(*slot, visiting))
                    .collect();
                if kinds.iter().any(|kind| kind.is_vector()) {
                    SocketKind::Vector
                } else if !kinds.is_empty() && kinds.iter().all(|kind| *kind == SocketKind::Int) {
                    SocketKind::Int
                } else {
                    SocketKind::Float
                }
            }
            VopKind::Subnetwork => node.output_kind(),
            other => other.output_kind(&node.values),
        };
        visiting.remove(&id);
        result
    }

    fn visit(
        &self,
        id: u32,
        state: &mut BTreeMap<u32, u8>,
        order: &mut Vec<u32>,
    ) -> Result<(), CompileError> {
        match state.get(&id).copied() {
            Some(2) => return Ok(()),
            Some(_) => {
                return Err(CompileError::at(
                    id,
                    format!("VOP Network has a loop through node {id}; a wire cannot feed itself"),
                ));
            }
            None => {}
        }
        let node = self.node(id).ok_or_else(|| {
            CompileError::at(
                id,
                format!("VOP Network is wired to node {id}, which is missing"),
            )
        })?;
        state.insert(id, 1);
        for source in node.inputs.iter().flatten().copied() {
            self.visit(source, state, order)?;
        }
        state.insert(id, 2);
        order.push(id);
        Ok(())
    }

    /// Compile this graph to VEX for a geometry wrangle (the old entry point).
    pub fn compile(&self) -> Result<Program, String> {
        self.compile_vex(Target::Geometry, "amount")
            .map_err(|error| error.message)
    }

    /// Compile this graph to VEX for geometry or a surface material.
    pub fn compile_vex(&self, target: Target, bind: &str) -> Result<Program, CompileError> {
        let bind = if bind.trim().is_empty() {
            "amount"
        } else {
            bind.trim()
        };
        let mut lines: Vec<String> = Vec::new();
        let scope = self.compile_scope(target, bind, "", &[], &mut lines)?;
        let mut outputs = scope.outputs;

        // Legacy Graph.outputs remain supported beside Output nodes.
        for output in &self.outputs {
            let source = scope.vars.get(&output.from).ok_or_else(|| {
                CompileError::at(
                    output.from,
                    format!(
                        "VOP Network writes {} from node {}, which is not in the graph",
                        output.name, output.from
                    ),
                )
            })?;
            let (attr_name, out_kind) = attribute_name(&output.name, source.kind)?;
            let assignment = assignment_for(target, &attr_name, out_kind, source, &mut lines);
            lines.push(assignment);
            outputs.push(CompiledOutput {
                name: attr_name,
                kind: out_kind,
                node: output.from,
            });
        }

        if outputs.is_empty() {
            return Err(CompileError::none(
                "VOP Network has no output; wire a value to Output or add an output",
            ));
        }
        Ok(Program {
            source: lines.join("\n") + "\n",
            outputs,
            steps: scope.steps,
        })
    }

    fn compile_scope(
        &self,
        target: Target,
        bind: &str,
        prefix: &str,
        outer_inputs: &[Var],
        lines: &mut Vec<String>,
    ) -> Result<Scope, CompileError> {
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut state: BTreeMap<u32, u8> = BTreeMap::new();
        for node in &self.nodes {
            self.visit(node.id, &mut state, &mut order)?;
        }
        let mut vars: BTreeMap<u32, Var> = BTreeMap::new();
        let mut outputs: Vec<CompiledOutput> = Vec::new();
        let mut sub_output: Option<Var> = None;

        for id in &order {
            let node = self.node(*id).expect("ordered node exists");
            let kind = node.kind_of().ok_or_else(|| {
                CompileError::at(*id, format!("VOP Network has no node called {}", node.kind))
            })?;
            if kind == VopKind::SubInput {
                let port = node.values.first().copied().unwrap_or(0.0) as usize;
                let var = outer_inputs.get(port).cloned().unwrap_or(Var {
                    kind: SocketKind::Float,
                    expr: "0.0".to_string(),
                });
                vars.insert(*id, var);
                continue;
            }
            if kind == VopKind::SubOutput {
                if node.input(0).is_none() {
                    return Err(CompileError::at(
                        *id,
                        format!("Sub Output node {id} has no input wired"),
                    ));
                }
                let var = self.input_var(node, 0, &vars, lines, *id);
                vars.insert(*id, var.clone());
                sub_output = Some(var);
                continue;
            }
            if matches!(kind, VopKind::Output | VopKind::BindExport) {
                if kind == VopKind::Output && node.input(0).is_none() {
                    return Err(CompileError::at(
                        *id,
                        format!("VOP Network Output node {id} has no input wired"),
                    ));
                }
                let name = if node.text_field(0).trim().is_empty() {
                    match kind {
                        VopKind::Output => "Cd".to_string(),
                        _ => "value".to_string(),
                    }
                } else {
                    node.text_field(0).trim().to_string()
                };
                let input = self.input_var(node, 0, &vars, lines, *id);
                let declared = match kind {
                    VopKind::BindExport => match node.values.first().copied().unwrap_or(0.0) as i32
                    {
                        1 => Some(SocketKind::Vector),
                        2 => Some(SocketKind::Int),
                        0 => Some(SocketKind::Float),
                        _ => None,
                    },
                    _ => None,
                };
                let (attr_name, out_kind) = attribute_name(&name, declared.unwrap_or(input.kind))?;
                let assignment = assignment_for(target, &attr_name, out_kind, &input, lines);
                lines.push(assignment);
                outputs.push(CompiledOutput {
                    name: attr_name,
                    kind: out_kind,
                    node: *id,
                });
                if kind == VopKind::BindExport {
                    vars.insert(
                        *id,
                        Var {
                            kind: out_kind,
                            expr: input.expr,
                        },
                    );
                }
                continue;
            }
            if kind == VopKind::Subnetwork {
                let sub = node.subnet.as_deref().ok_or_else(|| {
                    CompileError::at(
                        *id,
                        format!("Subnetwork node {id} has no network inside it"),
                    )
                })?;
                let inputs = vec![
                    self.input_var(node, 0, &vars, lines, *id),
                    self.input_var(node, 1, &vars, lines, *id),
                ];
                let sub_prefix = format!("{prefix}s{id}_");
                let scope = sub.compile_scope(target, bind, &sub_prefix, &inputs, lines)?;
                let result = scope.sub_output.ok_or_else(|| {
                    CompileError::at(
                        *id,
                        format!("Subnetwork node {id} has no Sub Output node wired"),
                    )
                })?;
                vars.insert(*id, result);
                continue;
            }
            let var = compile_node(*id, node, kind, self, &vars, lines, bind, target, prefix)?;
            vars.insert(*id, var);
        }

        let steps = order
            .iter()
            .filter(|id| {
                self.node(**id)
                    .and_then(|node| node.kind_of())
                    .is_some_and(|kind| !matches!(kind, VopKind::Output | VopKind::BindExport))
            })
            .count()
            .max(order.len());
        Ok(Scope {
            vars,
            outputs,
            sub_output,
            steps,
        })
    }

    fn input_var(
        &self,
        node: &VopNode,
        slot: usize,
        vars: &BTreeMap<u32, Var>,
        lines: &mut Vec<String>,
        id: u32,
    ) -> Var {
        if let Some(source) = node.input(slot)
            && let Some(var) = vars.get(&source)
        {
            return var.clone();
        }
        let _ = (lines, id);
        Var {
            kind: SocketKind::Float,
            expr: "0.0".to_string(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct CompileError {
    pub node: Option<u32>,
    pub message: String,
}

impl CompileError {
    fn none(message: impl Into<String>) -> Self {
        Self {
            node: None,
            message: message.into(),
        }
    }

    fn at(node: u32, message: impl Into<String>) -> Self {
        Self {
            node: Some(node),
            message: message.into(),
        }
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// Where a VOP network is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Geometry,
    Surface,
}

#[derive(Clone, Debug)]
struct Var {
    kind: SocketKind,
    expr: String,
}

struct Scope {
    vars: BTreeMap<u32, Var>,
    outputs: Vec<CompiledOutput>,
    sub_output: Option<Var>,
    steps: usize,
}

#[derive(Clone, Debug)]
pub struct CompiledOutput {
    pub name: String,
    pub kind: SocketKind,
    pub node: u32,
}

/// The compiled VEX source and its outputs.
#[derive(Clone, Debug)]
pub struct Program {
    source: String,
    outputs: Vec<CompiledOutput>,
    steps: usize,
}

impl Program {
    pub fn steps(&self) -> usize {
        self.steps
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn output_names(&self) -> Vec<String> {
        self.outputs
            .iter()
            .map(|output| output.name.clone())
            .collect()
    }
}

fn num(value: f32) -> String {
    if !value.is_finite() {
        return "0.0".to_string();
    }
    let text = format!("{value:.6}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        "0.0".to_string()
    } else if trimmed.contains('.') || trimmed.contains('e') || trimmed.contains('E') {
        trimmed.to_string()
    } else {
        format!("{trimmed}.0")
    }
}

fn vec_literal(x: f32, y: f32, z: f32) -> String {
    format!("{{{}, {}, {}}}", num(x), num(y), num(z))
}

fn coerce_float(var: &Var) -> String {
    match var.kind {
        SocketKind::Float => format!("float({})", var.expr),
        SocketKind::Int => format!("float({})", var.expr),
        SocketKind::Vector | SocketKind::Colour => format!("length({})", var.expr),
    }
}

fn coerce_vec(var: &Var) -> String {
    match var.kind {
        SocketKind::Vector | SocketKind::Colour => var.expr.clone(),
        SocketKind::Float | SocketKind::Int => format!("vector(float({}))", var.expr),
    }
}

fn coerce_int(var: &Var) -> String {
    format!("int({})", var.expr)
}

fn vex_string(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Read a legacy or new attribute name and its type.
fn attribute_name(raw: &str, socket: SocketKind) -> Result<(String, SocketKind), CompileError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(CompileError::none(
            "VOP Network writes an output with no attribute name",
        ));
    }
    for (prefix, kind) in [
        ("f@", SocketKind::Float),
        ("v@", SocketKind::Vector),
        ("c@", SocketKind::Colour),
        ("i@", SocketKind::Int),
    ] {
        if let Some(rest) = name.strip_prefix(prefix) {
            if rest.is_empty() {
                return Err(CompileError::none(format!(
                    "VOP Network output {name} has no name after the type"
                )));
            }
            return Ok((rest.to_string(), kind));
        }
    }
    let forced = match name {
        "Cd" => Some(SocketKind::Colour),
        "N" | "P" | "uv" => Some(SocketKind::Vector),
        _ => None,
    };
    Ok((name.to_string(), forced.unwrap_or(socket)))
}

fn assignment_for(
    target: Target,
    name: &str,
    kind: SocketKind,
    source: &Var,
    lines: &mut Vec<String>,
) -> String {
    let value = match kind {
        SocketKind::Float | SocketKind::Int => coerce_float(source),
        SocketKind::Vector | SocketKind::Colour => coerce_vec(source),
    };
    let attr = match target {
        Target::Surface => {
            if matches!(
                name,
                "Cd" | "P" | "N" | "uv" | "rough" | "refl" | "emit" | "alpha"
            ) {
                format!("@{name}")
            } else {
                match kind {
                    SocketKind::Float | SocketKind::Int => format!("f@{name}"),
                    SocketKind::Vector | SocketKind::Colour => format!("v@{name}"),
                }
            }
        }
        Target::Geometry => match name {
            "P" | "N" | "Cd" | "uv" | "v" | "pscale" | "ptnum" | "primnum" => {
                format!("@{name}")
            }
            _ => match kind {
                SocketKind::Float | SocketKind::Int => format!("f@{name}"),
                SocketKind::Vector | SocketKind::Colour => format!("v@{name}"),
            },
        },
    };
    let _ = lines;
    let value = match kind {
        SocketKind::Int => format!("float({value})"),
        _ => value,
    };
    format!("{attr} = {value};")
}

#[allow(clippy::too_many_arguments)]
fn compile_node(
    id: u32,
    node: &VopNode,
    kind: VopKind,
    graph: &Graph,
    vars: &BTreeMap<u32, Var>,
    lines: &mut Vec<String>,
    bind: &str,
    _target: Target,
    prefix: &str,
) -> Result<Var, CompileError> {
    let input = |slot: usize| -> Var {
        node.input(slot)
            .and_then(|source| vars.get(&source).cloned())
            .unwrap_or(Var {
                kind: SocketKind::Float,
                expr: "0.0".to_string(),
            })
    };
    let out_kind = graph.inferred_kind(id, &mut BTreeSet::new());
    let mut decls: Vec<String> = Vec::new();
    let mut result_kind = out_kind;
    let expr;

    match kind {
        VopKind::Constant => {
            let mode = node.values.first().copied().unwrap_or(0.0) as i32;
            match mode {
                1 => {
                    expr = vec_literal(
                        node.values.get(1).copied().unwrap_or(0.0),
                        node.values.get(2).copied().unwrap_or(0.0),
                        node.values.get(3).copied().unwrap_or(0.0),
                    )
                }
                2 => {
                    expr = vec_literal(
                        node.values.get(1).copied().unwrap_or(0.0),
                        node.values.get(2).copied().unwrap_or(0.0),
                        node.values.get(3).copied().unwrap_or(0.0),
                    );
                    result_kind = SocketKind::Colour;
                }
                _ => {
                    expr = num(node.values.get(1).copied().unwrap_or(0.0));
                    result_kind = SocketKind::Float;
                }
            }
        }
        VopKind::FloatParameter => {
            expr = num(node.values.first().copied().unwrap_or(0.0));
            result_kind = SocketKind::Float;
        }
        VopKind::VectorParameter => {
            expr = vec_literal(
                node.values.first().copied().unwrap_or(0.0),
                node.values.get(1).copied().unwrap_or(0.0),
                node.values.get(2).copied().unwrap_or(0.0),
            );
            result_kind = SocketKind::Vector;
        }
        VopKind::IntParameter => {
            expr = format!("{}", node.values.first().copied().unwrap_or(0.0) as i32);
            result_kind = SocketKind::Int;
        }
        VopKind::Parameter => {
            let mode = node.values.first().copied().unwrap_or(0.0) as i32;
            match mode {
                1 => {
                    expr = format!("v@{bind}");
                    result_kind = SocketKind::Vector;
                }
                2 => {
                    expr = "@P".to_string();
                    result_kind = SocketKind::Vector;
                }
                3 => {
                    expr = "@N".to_string();
                    result_kind = SocketKind::Vector;
                }
                4 => {
                    expr = "@ptnum".to_string();
                    result_kind = SocketKind::Float;
                }
                5 => {
                    expr = "@primnum".to_string();
                    result_kind = SocketKind::Float;
                }
                _ => {
                    expr = format!("f@{bind}");
                    result_kind = SocketKind::Float;
                }
            }
        }
        VopKind::Bind => {
            let name = node.text_field(0).trim();
            let name = if name.is_empty() { bind } else { name };
            let (attr, attr_kind, prefix) =
                bind_name(name, node.values.first().copied().unwrap_or(0.0) as i32);
            let _ = attr_kind;
            match attr_kind {
                SocketKind::Float => {
                    expr = format!("{prefix}@{attr}");
                    result_kind = SocketKind::Float;
                }
                SocketKind::Int => {
                    expr = format!("int({prefix}@{attr})");
                    result_kind = SocketKind::Int;
                }
                SocketKind::Vector | SocketKind::Colour => {
                    expr = format!("{prefix}@{attr}");
                    result_kind = attr_kind;
                }
            }
        }
        VopKind::Global => {
            let choice = node.values.first().copied().unwrap_or(0.0) as i32;
            let name = match choice {
                1 => "N",
                2 => "uv",
                3 => "Time",
                _ => "P",
            };
            let name = if node.text_field(0).trim().is_empty() {
                name
            } else {
                node.text_field(0).trim()
            };
            match name {
                "Time" | "Frame" => {
                    expr = format!("@{name}");
                    result_kind = SocketKind::Float;
                }
                "uv" => {
                    expr = "@uv".to_string();
                    result_kind = SocketKind::Vector;
                }
                "N" => {
                    expr = "@N".to_string();
                    result_kind = SocketKind::Vector;
                }
                "P" => {
                    expr = "@P".to_string();
                    result_kind = SocketKind::Vector;
                }
                other => {
                    expr = format!("v@{other}");
                    result_kind = SocketKind::Vector;
                }
            }
        }
        VopKind::Add | VopKind::Subtract | VopKind::Multiply | VopKind::Divide | VopKind::Pow => {
            let a = input(0);
            let b = input(1);
            let vector = out_kind.is_vector();
            result_kind = if vector {
                SocketKind::Vector
            } else if out_kind == SocketKind::Int {
                SocketKind::Int
            } else {
                SocketKind::Float
            };
            let (ae, be) = if vector {
                (coerce_vec(&a), coerce_vec(&b))
            } else if result_kind == SocketKind::Int {
                (coerce_int(&a), coerce_int(&b))
            } else {
                (coerce_float(&a), coerce_float(&b))
            };
            expr = match kind {
                VopKind::Add => format!("({ae} + {be})"),
                VopKind::Subtract => format!("({ae} - {be})"),
                VopKind::Multiply => format!("({ae} * {be})"),
                VopKind::Divide => {
                    if vector {
                        format!("({ae} / {be})")
                    } else {
                        let t = format!("__{prefix}v{id}_den");
                        decls.push(format!(
                            "{} {t} = {be};",
                            if result_kind == SocketKind::Int {
                                "int"
                            } else {
                                "float"
                            }
                        ));
                        format!("(abs({t}) < 1e-12 ? 0.0 : ({ae} / {t}))")
                    }
                }
                VopKind::Pow => {
                    if vector {
                        format!("pow({ae}, {be})")
                    } else {
                        format!("({ae} < 0.0 ? 0.0 : pow({ae}, {be}))")
                    }
                }
                _ => unreachable!(),
            };
        }
        VopKind::Dot => {
            let a = input(0);
            let b = input(1);
            expr = format!("dot({}, {})", coerce_vec(&a), coerce_vec(&b));
            result_kind = SocketKind::Float;
        }
        VopKind::Cross => {
            let a = input(0);
            let b = input(1);
            expr = format!("cross({}, {})", coerce_vec(&a), coerce_vec(&b));
            result_kind = SocketKind::Vector;
        }
        VopKind::Normalize => {
            let a = input(0);
            expr = format!("normalize({})", coerce_vec(&a));
            result_kind = SocketKind::Vector;
        }
        VopKind::Length => {
            let a = input(0);
            expr = format!("length({})", coerce_vec(&a));
            result_kind = SocketKind::Float;
        }
        VopKind::Sin => {
            let a = input(0);
            expr = format!("sin({})", coerce_float(&a));
            result_kind = SocketKind::Float;
        }
        VopKind::Cos => {
            let a = input(0);
            expr = format!("cos({})", coerce_float(&a));
            result_kind = SocketKind::Float;
        }
        VopKind::Clamp => {
            let value = input(0);
            let low = input(1);
            let high = input(2);
            let low = if node.input(1).is_none() {
                "0.0".to_string()
            } else {
                coerce_float(&low)
            };
            let high = if node.input(2).is_none() {
                "1.0".to_string()
            } else {
                coerce_float(&high)
            };
            result_kind = value.kind;
            if result_kind.is_vector() {
                expr = format!("clamp({}, {low}, {high})", coerce_vec(&value));
            } else {
                expr = format!("clamp({}, {low}, {high})", coerce_float(&value));
                result_kind = SocketKind::Float;
            }
        }
        VopKind::Mix => {
            let a = input(0);
            let b = input(1);
            let t = input(2);
            expr = format!(
                "lerp({}, {}, clamp({}, 0.0, 1.0))",
                coerce_vec(&a),
                coerce_vec(&b),
                coerce_float(&t)
            );
            result_kind = SocketKind::Colour;
        }
        VopKind::Compare => {
            let a = input(0);
            let b = input(1);
            let a = coerce_float(&a);
            let b = coerce_float(&b);
            let test = match node.values.first().copied().unwrap_or(0.0) as i32 {
                1 => format!("({a} <= {b})"),
                2 => format!("({a} > {b})"),
                3 => format!("({a} >= {b})"),
                4 => format!("(abs({a} - {b}) < 1e-6)"),
                5 => format!("(abs({a} - {b}) >= 1e-6)"),
                _ => format!("({a} < {b})"),
            };
            expr = format!("({test} ? 1.0 : 0.0)");
            result_kind = SocketKind::Float;
        }
        VopKind::Switch => {
            let a = input(0);
            let b = input(1);
            let index = input(2);
            let kind = result_kind;
            let (ae, be) = if kind.is_vector() {
                (coerce_vec(&a), coerce_vec(&b))
            } else {
                (coerce_float(&a), coerce_float(&b))
            };
            expr = format!("({} >= 0.5 ? {be} : {ae})", coerce_float(&index));
        }
        VopKind::Choose => {
            let condition = input(0);
            let a = input(1);
            let b = input(2);
            let kind = result_kind;
            let (ae, be) = if kind.is_vector() {
                (coerce_vec(&a), coerce_vec(&b))
            } else {
                (coerce_float(&a), coerce_float(&b))
            };
            expr = format!("({} >= 0.5 ? {ae} : {be})", coerce_float(&condition));
        }
        VopKind::Noise => {
            let position = if let Some(source) = node.input(0) {
                vars.get(&source)
                    .map(coerce_vec)
                    .unwrap_or_else(|| "@P".to_string())
            } else {
                "@P".to_string()
            };
            let frequency = node.values.first().copied().unwrap_or(1.0);
            let amplitude = node.values.get(1).copied().unwrap_or(1.0);
            let offset = vec_literal(
                node.values.get(2).copied().unwrap_or(0.0),
                node.values.get(3).copied().unwrap_or(0.0),
                node.values.get(4).copied().unwrap_or(0.0),
            );
            let point = format!("({position} * {} + {offset})", num(frequency));
            expr = format!("({} * (noise({point}) * 2.0 - 1.0))", num(amplitude));
            result_kind = SocketKind::Float;
        }
        VopKind::Ramp => {
            let t = input(0);
            let tt = format!("__{prefix}v{id}_t");
            decls.push(format!(
                "float {tt} = clamp({}, 0.0, 1.0);",
                coerce_float(&t)
            ));
            let stop = |index: usize| -> (f32, String) {
                (
                    node.values
                        .get(index)
                        .copied()
                        .unwrap_or(index as f32 / 3.0),
                    vec_literal(
                        node.values.get(4 + index * 3).copied().unwrap_or(0.0),
                        node.values.get(5 + index * 3).copied().unwrap_or(0.0),
                        node.values.get(6 + index * 3).copied().unwrap_or(0.0),
                    ),
                )
            };
            let mut expression = {
                let (_, colour) = stop(3);
                colour
            };
            for index in (1..4).rev() {
                let (a_pos, a_col) = stop(index - 1);
                let (b_pos, b_col) = stop(index);
                let span = (b_pos - a_pos).max(1e-6);
                let weight = format!("clamp(({tt} - {}) / {}, 0.0, 1.0)", num(a_pos), num(span));
                let segment = format!("lerp({a_col}, {b_col}, {weight})");
                expression = format!("({tt} <= {} ? {segment} : {expression})", num(b_pos));
            }
            let (first_pos, first_col) = stop(0);
            expr = format!("({tt} <= {} ? {first_col} : {expression})", num(first_pos));
            result_kind = SocketKind::Colour;
        }
        VopKind::Uv => {
            let set = node.text_field(0).trim();
            expr = if set.eq_ignore_ascii_case("uv2") {
                "@uv2".to_string()
            } else {
                "@uv".to_string()
            };
            result_kind = SocketKind::Vector;
        }
        VopKind::Texture => {
            let file = node.text_field(0).trim();
            if file.is_empty() {
                return Err(CompileError::at(
                    id,
                    format!("Texture node {id} has no file path"),
                ));
            }
            let value =
                |slot: usize, fallback: f32| node.values.get(slot).copied().unwrap_or(fallback);
            let tiling_u = value(0, 1.0);
            let tiling_v = value(1, 1.0);
            let offset_u = value(2, 0.0);
            let offset_v = value(3, 0.0);
            let uv_set = value(4, 0.0) as i32;
            let wrap = value(5, 0.0) as i32;
            let normal_map = value(6, 0.0) > 0.5;
            let strength = value(7, 1.0);
            let uv = if node.input(0).is_some() {
                coerce_vec(&input(0))
            } else if uv_set == 1 {
                "@uv2".to_string()
            } else {
                "@uv".to_string()
            };
            let plain = wrap == 0
                && (tiling_u - 1.0).abs() < 1e-6
                && (tiling_v - 1.0).abs() < 1e-6
                && offset_u.abs() < 1e-6
                && offset_v.abs() < 1e-6;
            if normal_map {
                expr = format!(
                    "texture_normal(\"{}\", {uv}, {wrap}, {}, {}, {}, {}, {})",
                    vex_string(file),
                    num(tiling_u),
                    num(tiling_v),
                    num(offset_u),
                    num(offset_v),
                    num(strength)
                );
                result_kind = SocketKind::Vector;
            } else if plain {
                expr = format!("texture(\"{}\", {uv})", vex_string(file));
                result_kind = SocketKind::Colour;
            } else {
                expr = format!(
                    "texture_wrap(\"{}\", {uv}, {wrap}, {}, {}, {}, {})",
                    vex_string(file),
                    num(tiling_u),
                    num(tiling_v),
                    num(offset_u),
                    num(offset_v)
                );
                result_kind = SocketKind::Colour;
            }
        }
        VopKind::GeometryQuery => {
            let mode = node.values.first().copied().unwrap_or(0.0) as i32;
            let index = if node.input(1).is_some() {
                coerce_float(&input(1))
            } else {
                "0.0".to_string()
            };
            match mode {
                1 => {
                    expr = "float(nprims(0))".to_string();
                    result_kind = SocketKind::Float;
                }
                2 => {
                    let position = if node.input(0).is_some() {
                        coerce_vec(&input(0))
                    } else {
                        "@P".to_string()
                    };
                    expr = format!("float(nearpoint(0, {position}))");
                    result_kind = SocketKind::Float;
                }
                3 => {
                    expr = format!("float(len(neighbours(0, int({index}))))");
                    result_kind = SocketKind::Float;
                }
                4 => {
                    let attribute = if node.text_field(0).trim().is_empty() {
                        "P"
                    } else {
                        node.text_field(0).trim()
                    };
                    expr = format!("point(0, \"{}\", int({index}))", vex_string(attribute));
                    result_kind = SocketKind::Vector;
                }
                _ => {
                    expr = "float(npoints(0))".to_string();
                    result_kind = SocketKind::Float;
                }
            }
        }
        VopKind::VolumeSample => {
            let volume = if node.text_field(0).trim().is_empty() {
                "density"
            } else {
                node.text_field(0).trim()
            };
            let position = if node.input(0).is_some() {
                coerce_vec(&input(0))
            } else {
                "@P".to_string()
            };
            expr = format!("volumesample(\"{}\", {position})", vex_string(volume));
            result_kind = SocketKind::Float;
        }
        VopKind::LightColour => {
            expr = format!(
                "light_color({}, {}, {})",
                num(node.values.first().copied().unwrap_or(1.0)),
                num(node.values.get(1).copied().unwrap_or(1.0)),
                num(node.values.get(2).copied().unwrap_or(1.0))
            );
            result_kind = SocketKind::Colour;
        }
        VopKind::LightIntensity => {
            expr = format!(
                "light_intensity({})",
                num(node.values.first().copied().unwrap_or(1.0))
            );
            result_kind = SocketKind::Float;
        }
        VopKind::LightPosition => {
            expr = format!(
                "light_position({}, {}, {})",
                num(node.values.first().copied().unwrap_or(2.0)),
                num(node.values.get(1).copied().unwrap_or(3.0)),
                num(node.values.get(2).copied().unwrap_or(2.0))
            );
            result_kind = SocketKind::Vector;
        }
        VopKind::LightDirection => {
            expr = format!(
                "light_direction({}, {}, {})",
                num(node.values.first().copied().unwrap_or(0.0)),
                num(node.values.get(1).copied().unwrap_or(-1.0)),
                num(node.values.get(2).copied().unwrap_or(0.0))
            );
            result_kind = SocketKind::Vector;
        }
        VopKind::LightShadow => {
            let position = if node.input(0).is_some() {
                coerce_vec(&input(0))
            } else {
                "@P".to_string()
            };
            let direction = if node.input(1).is_some() {
                coerce_vec(&input(1))
            } else {
                "@L".to_string()
            };
            expr = format!("light_shadow({position}, {direction})");
            result_kind = SocketKind::Float;
        }
        VopKind::Lambert => {
            let normal = if node.input(0).is_some() {
                coerce_vec(&input(0))
            } else {
                "@N".to_string()
            };
            let light = if node.input(1).is_some() {
                coerce_vec(&input(1))
            } else {
                "@L".to_string()
            };
            expr = format!("lambert({normal}, {light})");
            result_kind = SocketKind::Float;
        }
        VopKind::Specular => {
            let normal = if node.input(0).is_some() {
                coerce_vec(&input(0))
            } else {
                "@N".to_string()
            };
            let light = if node.input(1).is_some() {
                coerce_vec(&input(1))
            } else {
                "@L".to_string()
            };
            let view = if node.input(2).is_some() {
                coerce_vec(&input(2))
            } else {
                "@I".to_string()
            };
            let roughness = node.values.first().copied().unwrap_or(0.25);
            expr = format!("specular({normal}, {light}, {view}, {})", num(roughness));
            result_kind = SocketKind::Float;
        }
        VopKind::Fresnel => {
            let normal = if node.input(0).is_some() {
                coerce_vec(&input(0))
            } else {
                "@N".to_string()
            };
            let view = if node.input(1).is_some() {
                coerce_vec(&input(1))
            } else {
                "@I".to_string()
            };
            let ior = node.values.first().copied().unwrap_or(1.5);
            expr = format!("fresnel({normal}, {view}, {})", num(ior));
            result_kind = SocketKind::Float;
        }
        VopKind::Bump => {
            let normal = if node.input(0).is_some() {
                coerce_vec(&input(0))
            } else {
                "@N".to_string()
            };
            let height = if node.input(1).is_some() {
                coerce_float(&input(1))
            } else {
                "0.0".to_string()
            };
            let scale = node.values.first().copied().unwrap_or(1.0);
            expr = format!("bump({normal}, {height}, {})", num(scale));
            result_kind = SocketKind::Vector;
        }
        VopKind::Displace => {
            let position = if node.input(0).is_some() {
                coerce_vec(&input(0))
            } else {
                "@P".to_string()
            };
            let normal = if node.input(1).is_some() {
                coerce_vec(&input(1))
            } else {
                "@N".to_string()
            };
            let amount = if node.input(2).is_some() {
                coerce_float(&input(2))
            } else {
                "0.0".to_string()
            };
            expr = format!("displace_surface({position}, {normal}, {amount})");
            result_kind = SocketKind::Vector;
        }
        VopKind::IllumLoop => {
            let base = if node.input(0).is_some() {
                coerce_vec(&input(0))
            } else {
                "@Cd".to_string()
            };
            let normal = if node.input(1).is_some() {
                coerce_vec(&input(1))
            } else {
                "@N".to_string()
            };
            let light_colour = if node.input(2).is_some() {
                coerce_vec(&input(2))
            } else {
                vec_literal(1.0, 1.0, 1.0)
            };
            let light_dir = if node.input(3).is_some() {
                coerce_vec(&input(3))
            } else {
                "@L".to_string()
            };
            let intensity = node.values.first().copied().unwrap_or(1.0);
            expr = format!(
                "illum_loop({base}, {normal}, {light_colour}, {light_dir}, {})",
                num(intensity)
            );
            result_kind = SocketKind::Colour;
        }
        VopKind::Output
        | VopKind::BindExport
        | VopKind::Subnetwork
        | VopKind::SubInput
        | VopKind::SubOutput => unreachable!("handled before nodes"),
    }

    let var_name = format!("{prefix}v{id}");
    let ty = match result_kind {
        SocketKind::Float | SocketKind::Colour => "float",
        SocketKind::Int => "int",
        SocketKind::Vector => "vector",
    };
    let ty = if result_kind.is_vector() {
        "vector"
    } else {
        ty
    };
    for decl in &decls {
        lines.push(decl.clone());
    }
    lines.push(format!("{ty} {var_name} = {expr};"));
    Ok(Var {
        kind: result_kind,
        expr: var_name,
    })
}

fn bind_name(raw: &str, fallback: i32) -> (String, SocketKind, &'static str) {
    let name = raw.trim();
    for (prefix, kind, out) in [
        ("f@", SocketKind::Float, "f"),
        ("v@", SocketKind::Vector, "v"),
        ("c@", SocketKind::Colour, "v"),
        ("i@", SocketKind::Int, "i"),
        ("s@", SocketKind::Float, "f"),
    ] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return (rest.to_string(), kind, out);
        }
    }
    match name {
        "P" | "N" => (name.to_string(), SocketKind::Vector, ""),
        "Cd" => (name.to_string(), SocketKind::Colour, ""),
        "uv" => (name.to_string(), SocketKind::Vector, ""),
        "ptnum" | "primnum" | "Time" | "Frame" => (name.to_string(), SocketKind::Float, ""),
        _ => match fallback {
            1 => (name.to_string(), SocketKind::Vector, "v"),
            2 => (name.to_string(), SocketKind::Int, "i"),
            _ => (name.to_string(), SocketKind::Float, "f"),
        },
    }
}

// ---- running the compiled program ----------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Point,
    Primitive,
}

impl Class {
    pub fn label(self) -> &'static str {
        match self {
            Class::Point => "Point",
            Class::Primitive => "Primitive",
        }
    }

    fn from_index(index: i32) -> Self {
        if index == 1 {
            Class::Primitive
        } else {
            Class::Point
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub name: String,
    pub bind: String,
    pub class: Class,
}

impl Settings {
    pub fn from_values(values: &Values) -> Self {
        Self {
            name: values.string(P_NAME).to_string(),
            bind: values.string(P_BIND).to_string(),
            class: Class::from_index(values.iv(P_CLASS)),
        }
    }
}

pub const P_NAME: usize = 0;
pub const P_BIND: usize = 1;
pub const P_CLASS: usize = 2;
pub const P_GRAPH: usize = 3;

#[derive(Clone, Debug)]
pub struct OutputReport {
    pub name: String,
    pub kind: SocketKind,
    pub count: usize,
    pub samples: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub class: Class,
    pub bind: String,
    pub points: usize,
    pub prims: usize,
    pub nodes: usize,
    pub steps: usize,
    pub outputs: Vec<OutputReport>,
    pub milliseconds: f32,
}

fn sample_text(signal: Signal) -> String {
    match signal {
        Signal::Float(value) => format!("{value:.4}"),
        Signal::Int(value) => format!("{value}"),
        Signal::Vector(value) | Signal::Colour(value) => {
            format!("({:.3}, {:.3}, {:.3})", value.x, value.y, value.z)
        }
    }
}

/// Compile to VEX, run it through the shared VEX engine and read the outputs
/// back for the report.
pub fn run(
    graph: &Graph,
    geometry: &Geometry,
    settings: &Settings,
) -> Result<(Geometry, Report), String> {
    let program = graph
        .compile_vex(Target::Geometry, &settings.bind)
        .map_err(|error| {
            record_error(&error.message, error.node);
            error.message
        })?;
    // wasm32-unknown-unknown has no clock for Instant; the browser report
    // shows 0.00 ms instead of panicking.
    #[cfg(not(target_arch = "wasm32"))]
    let start = Instant::now();
    let mode = match settings.class {
        Class::Point => RunMode::Points,
        Class::Primitive => RunMode::Primitives,
    };
    // A missing bound attribute reads as zero in a VOP graph, while a plain
    // VEX wrangle reports a missing attribute. Add zero columns for the bind
    // name during the run and remove them again afterwards.
    let mut prepared = geometry.clone();
    let bind_name = settings.bind.trim();
    let mut added_float = false;
    let mut added_vector = false;
    if !bind_name.is_empty() {
        let count = match settings.class {
            Class::Point => prepared.point_count(),
            Class::Primitive => prepared.tri_count(),
        };
        let (floats, vectors) = match settings.class {
            Class::Point => (
                &mut prepared.attributes.floats,
                &mut prepared.attributes.vectors,
            ),
            Class::Primitive => (
                &mut prepared.prim_attributes.floats,
                &mut prepared.prim_attributes.vectors,
            ),
        };
        if !floats.contains_key(bind_name) {
            floats.insert(bind_name.to_string(), vec![0.0; count]);
            added_float = true;
        }
        if !vectors.contains_key(bind_name) {
            vectors.insert(bind_name.to_string(), vec![glam::Vec3::ZERO; count]);
            added_vector = true;
        }
    }
    let mut out = crate::vex::run_mode(&program.source, &prepared, mode).map_err(|error| {
        let message = error.to_string();
        record_error(&message, None);
        message
    })?;
    if added_float || added_vector {
        let store = match settings.class {
            Class::Point => &mut out.attributes,
            Class::Primitive => &mut out.prim_attributes,
        };
        if added_float {
            store.floats.remove(bind_name);
        }
        if added_vector {
            store.vectors.remove(bind_name);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let milliseconds = start.elapsed().as_secs_f32() * 1000.0;
    #[cfg(target_arch = "wasm32")]
    let milliseconds = 0.0;
    let class = settings.class;
    let mut report = Report {
        class,
        bind: settings.bind.clone(),
        points: geometry.point_count(),
        prims: geometry.tri_count(),
        nodes: graph.nodes.len(),
        steps: program.steps(),
        outputs: Vec::new(),
        milliseconds,
    };
    for output in &program.outputs {
        let column = read_output(&out, class, output);
        report.outputs.push(OutputReport {
            name: output.name.clone(),
            kind: output.kind,
            count: column.len(),
            samples: column.iter().take(3).copied().map(sample_text).collect(),
        });
    }
    clear_last_error();
    Ok((out, report))
}

fn read_output(geometry: &Geometry, class: Class, output: &CompiledOutput) -> Vec<Signal> {
    let count = match class {
        Class::Point => geometry.point_count(),
        Class::Primitive => geometry.tri_count(),
    };
    let floats = match class {
        Class::Point => &geometry.attributes.floats,
        Class::Primitive => &geometry.prim_attributes.floats,
    };
    let vectors = match class {
        Class::Point => &geometry.attributes.vectors,
        Class::Primitive => &geometry.prim_attributes.vectors,
    };
    match output.kind {
        SocketKind::Float | SocketKind::Int => {
            let column = floats
                .get(&output.name)
                .cloned()
                .unwrap_or_else(|| vec![0.0; count]);
            if output.kind == SocketKind::Int {
                column
                    .into_iter()
                    .map(|value| Signal::Int(value as i32))
                    .collect()
            } else {
                column.into_iter().map(Signal::Float).collect()
            }
        }
        SocketKind::Colour => {
            if class == Class::Point && output.name == "Cd" && geometry.colors.len() == count {
                geometry
                    .colors
                    .iter()
                    .copied()
                    .map(Signal::Colour)
                    .collect()
            } else {
                vectors
                    .get(&output.name)
                    .cloned()
                    .unwrap_or_else(|| vec![glam::Vec3::ZERO; count])
                    .into_iter()
                    .map(Signal::Colour)
                    .collect()
            }
        }
        SocketKind::Vector => {
            if class == Class::Point && output.name == "N" && geometry.normals.len() == count {
                geometry
                    .normals
                    .iter()
                    .copied()
                    .map(Signal::Vector)
                    .collect()
            } else if class == Class::Point && output.name == "P" {
                geometry
                    .positions
                    .iter()
                    .copied()
                    .map(Signal::Vector)
                    .collect()
            } else {
                vectors
                    .get(&output.name)
                    .cloned()
                    .unwrap_or_else(|| vec![glam::Vec3::ZERO; count])
                    .into_iter()
                    .map(Signal::Vector)
                    .collect()
            }
        }
    }
}

/// The node entry point: input 0 is the geometry, the graph comes from the text
/// parameter, and the report and error go into the thread-local slots.
pub fn evaluate(inputs: &[Option<&Geometry>], values: &Values) -> Geometry {
    let Some(geometry) = inputs.first().and_then(|input| *input) else {
        return Geometry::new();
    };
    let settings = Settings::from_values(values);
    let graph = match Graph::parse(values.string(P_GRAPH)) {
        Ok(graph) => graph,
        Err(error) => {
            record_error(&error, None);
            return geometry.clone();
        }
    };
    match run(&graph, geometry, &settings) {
        Ok((out, report)) => {
            LAST_REPORT.with(|slot| *slot.borrow_mut() = Some(report));
            out
        }
        Err(error) => {
            if last_error().is_none() {
                record_error(&error, None);
            }
            geometry.clone()
        }
    }
}

pub fn graph_from_values(values: &Values) -> Graph {
    Graph::parse(values.string(P_GRAPH)).unwrap_or_else(|_| Graph::default_graph())
}

pub fn store_graph(values: &mut Values, graph: &Graph) {
    if let Some(Value::Text(text)) = values.0.get_mut(P_GRAPH) {
        *text = graph.to_text();
    }
}

// ---- compatibility helpers used by the old unit tests -------------------------

pub fn ramp_colour(values: &[f32], t: f32) -> glam::Vec3 {
    let stop = |index: usize| {
        (
            values.get(index).copied().unwrap_or(index as f32 / 3.0),
            glam::Vec3::new(
                values.get(4 + index * 3).copied().unwrap_or(0.0),
                values.get(5 + index * 3).copied().unwrap_or(0.0),
                values.get(6 + index * 3).copied().unwrap_or(0.0),
            ),
        )
    };
    let t = t.clamp(0.0, 1.0);
    let mut previous = stop(0);
    if t <= previous.0 {
        return previous.1;
    }
    for index in 1..4 {
        let next = stop(index);
        if t <= next.0 {
            let span = (next.0 - previous.0).max(1e-6);
            let weight = ((t - previous.0) / span).clamp(0.0, 1.0);
            return previous.1.lerp(next.1, weight);
        }
        previous = next;
    }
    previous.1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values_for(graph: &Graph, bind: &str, class: Class) -> Values {
        let mut values = Values(vec![
            Value::Text("vop".to_string()),
            Value::Text(bind.to_string()),
            Value::Int(if class == Class::Primitive { 1 } else { 0 }),
            Value::Text(graph.to_text()),
        ]);
        store_graph(&mut values, graph);
        values
    }

    /// A grid whose `amount` attribute runs from 0 to 1 along X.
    fn grid(divisions: usize) -> Geometry {
        let mut geometry = crate::geometry::grid_mesh(glam::Vec2::splat(4.0), divisions as u32);
        let amount: Vec<f32> = geometry
            .positions
            .iter()
            .map(|position| (position.x / 4.0 + 0.5).clamp(0.0, 1.0))
            .collect();
        geometry
            .attributes
            .floats
            .insert("amount".to_string(), amount);
        geometry
    }

    fn node(id: u32, kind: &str, inputs: Vec<Option<u32>>, values: Vec<f32>) -> VopNode {
        let kind_of = VopKind::from_name(kind);
        VopNode {
            id,
            kind: kind.to_string(),
            inputs,
            values,
            text: kind_of.map(VopKind::default_text).unwrap_or_default(),
            pos: [0.0, 0.0],
            name: String::new(),
            subnet: None,
        }
    }

    fn output(name: &str, from: u32) -> VopOutput {
        VopOutput {
            name: name.to_string(),
            from,
        }
    }

    fn first(name: &str, geometry: &Geometry) -> Signal {
        if let Some(column) = geometry.attributes.floats.get(name) {
            return Signal::Float(column[0]);
        }
        if let Some(column) = geometry.attributes.vectors.get(name) {
            return Signal::Vector(column[0]);
        }
        if name == "Cd" {
            return Signal::Colour(geometry.colors[0]);
        }
        panic!("no attribute called {name}");
    }

    fn hand_ramp(values: &[f32], t: f32) -> glam::Vec3 {
        let stop = |index: usize| {
            (
                values[index],
                glam::Vec3::new(
                    values[4 + index * 3],
                    values[5 + index * 3],
                    values[6 + index * 3],
                ),
            )
        };
        let t = t.clamp(0.0, 1.0);
        let mut previous = stop(0);
        if t <= previous.0 {
            return previous.1;
        }
        for index in 1..4 {
            let next = stop(index);
            if t <= next.0 {
                let span = (next.0 - previous.0).max(1e-6);
                return previous
                    .1
                    .lerp(next.1, ((t - previous.0) / span).clamp(0.0, 1.0));
            }
            previous = next;
        }
        previous.1
    }

    #[test]
    fn a_constant_reaches_a_named_attribute() {
        let graph = Graph {
            nodes: vec![node(1, "Constant", vec![], vec![0.0, 2.5, 0.0, 0.0])],
            outputs: vec![output("f@amount2", 1)],
        };
        let input = grid(4);
        let values = values_for(&graph, "amount", Class::Point);
        let out = evaluate(&[Some(&input)], &values);
        let column = &out.attributes.floats["amount2"];
        assert_eq!(column.len(), input.point_count());
        assert!(column.iter().all(|value| (*value - 2.5).abs() < 1e-6));
    }

    #[test]
    fn noise_into_a_ramp_gives_the_hand_computed_colour() {
        let ramp = VopKind::Ramp.defaults();
        let graph = Graph {
            nodes: vec![
                node(1, "Noise", vec![None], vec![3.0, 1.0, 0.0, 0.0, 0.0]),
                node(2, "Ramp", vec![Some(1)], ramp.clone()),
            ],
            outputs: vec![output("Cd", 2), output("f@noise", 1)],
        };
        let input = grid(20);
        let values = values_for(&graph, "amount", Class::Point);
        let out = evaluate(&[Some(&input)], &values);
        assert_eq!(out.colors.len(), input.point_count());
        let noise = &out.attributes.floats["noise"];
        for (index, (value, colour)) in noise.iter().zip(&out.colors).enumerate() {
            let wanted = hand_ramp(&ramp, *value);
            assert!(
                (*colour - wanted).length() < 1e-4,
                "point {index}: noise {value} gave {colour:?}, the hand ramp is {wanted:?}"
            );
        }
        let again = evaluate(&[Some(&input)], &values);
        assert_eq!(again.colors, out.colors);
    }

    #[test]
    fn the_ramp_is_graded_across_the_grid() {
        let graph = Graph {
            nodes: vec![node(1, "Parameter", vec![], vec![0.0])],
            outputs: vec![output("f@out", 1)],
        };
        let input = grid(4);
        let mut values = values_for(&graph, "amount", Class::Point);
        values.0[P_BIND] = Value::Text("amount".to_string());
        let out = evaluate(&[Some(&input)], &values);
        let column = &out.attributes.floats["out"];
        assert_eq!(column, &input.attributes.floats["amount"]);
    }

    #[test]
    fn a_parameter_reads_the_bound_attribute_per_point() {
        let graph = Graph {
            nodes: vec![
                node(1, "Parameter", vec![], vec![0.0]),
                node(2, "Constant", vec![], vec![0.0, 2.0, 0.0, 0.0]),
                node(3, "Multiply", vec![Some(1), Some(2)], vec![]),
            ],
            outputs: vec![output("f@twice", 3)],
        };
        let input = grid(4);
        let values = values_for(&graph, "amount", Class::Point);
        let out = evaluate(&[Some(&input)], &values);
        for (got, want) in out.attributes.floats["twice"]
            .iter()
            .zip(&input.attributes.floats["amount"])
        {
            assert!((*got - want * 2.0).abs() < 1e-6);
        }
    }

    #[test]
    fn a_missing_bound_attribute_reads_as_zero() {
        let graph = Graph {
            nodes: vec![node(1, "Parameter", vec![], vec![0.0])],
            outputs: vec![output("f@out", 1)],
        };
        let input = grid(2);
        let values = values_for(&graph, "missing", Class::Point);
        let out = evaluate(&[Some(&input)], &values);
        assert!(
            out.attributes.floats["out"]
                .iter()
                .all(|value| *value == 0.0)
        );
    }

    #[test]
    fn every_node_computes_a_real_value() {
        let cases: Vec<(Vec<f32>, &str, &str, Signal)> = vec![
            (
                vec![0.0, 2.5, 0.0, 0.0],
                "f@scalar",
                "scalar",
                Signal::Float(2.5),
            ),
            (
                vec![1.0, 0.6, 0.8, 0.0],
                "v@out",
                "out",
                Signal::Vector(glam::Vec3::new(0.6, 0.8, 0.0)),
            ),
            (
                vec![2.0, 0.2, 0.4, 0.6],
                "c@tint",
                "tint",
                Signal::Colour(glam::Vec3::new(0.2, 0.4, 0.6)),
            ),
        ];
        for (values, name, attribute, wanted) in &cases {
            let graph = Graph {
                nodes: vec![node(1, "Constant", vec![], values.clone())],
                outputs: vec![output(name, 1)],
            };
            let params = values_for(&graph, "amount", Class::Point);
            let out = evaluate(&[Some(&grid(2))], &params);
            let got = first(attribute, &out);
            match wanted {
                Signal::Float(value) => assert!((got.to_float() - value).abs() < 1e-6),
                Signal::Int(value) => assert_eq!(got.to_float(), *value as f32),
                Signal::Vector(value) | Signal::Colour(value) => {
                    assert!((got.to_vector() - *value).length() < 1e-6, "{got:?}")
                }
            }
        }

        let graph = Graph {
            nodes: vec![
                node(1, "Constant", vec![], vec![0.0, 3.0, 0.0, 0.0]),
                node(2, "Constant", vec![], vec![0.0, 4.0, 0.0, 0.0]),
                node(3, "Add", vec![Some(1), Some(2)], vec![]),
                node(4, "Subtract", vec![Some(1), Some(2)], vec![]),
                node(5, "Multiply", vec![Some(1), Some(2)], vec![]),
                node(6, "Divide", vec![Some(1), Some(2)], vec![]),
                node(7, "Pow", vec![Some(1), Some(2)], vec![]),
                node(8, "Sin", vec![Some(1)], vec![]),
                node(9, "Cos", vec![Some(1)], vec![]),
                node(10, "Constant", vec![], vec![1.0, 3.0, 4.0, 0.0]),
                node(11, "Constant", vec![], vec![1.0, 0.0, 0.0, 1.0]),
                node(12, "Dot", vec![Some(10), Some(11)], vec![]),
                node(13, "Cross", vec![Some(10), Some(11)], vec![]),
                node(14, "Normalize", vec![Some(10)], vec![]),
                node(15, "Length", vec![Some(10)], vec![]),
                node(16, "Compare", vec![Some(1), Some(2)], vec![0.0]),
                node(17, "Switch", vec![Some(1), Some(2), Some(16)], vec![]),
                node(
                    18,
                    "Ramp",
                    vec![Some(6)],
                    vec![
                        0.0, 0.5, 0.75, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0,
                        1.0,
                    ],
                ),
                node(19, "Mix", vec![Some(1), Some(2), Some(16)], vec![]),
                node(20, "Noise", vec![Some(10)], vec![1.0, 1.0, 0.0, 0.0, 0.0]),
            ],
            outputs: vec![
                output("f@add", 3),
                output("f@sub", 4),
                output("f@mul", 5),
                output("f@div", 6),
                output("f@pow", 7),
                output("f@sin", 8),
                output("f@cos", 9),
                output("f@dot", 12),
                output("v@cross", 13),
                output("v@unit", 14),
                output("f@len", 15),
                output("f@test", 16),
                output("f@switch", 17),
                output("c@ramp", 18),
                output("f@noise", 20),
            ],
        };
        let values = values_for(&graph, "amount", Class::Point);
        let out = evaluate(&[Some(&grid(2))], &values);
        let check = |name: &str, wanted: f32| {
            let got = out.attributes.floats.get(name).unwrap_or_else(|| {
                panic!(
                    "output {name} missing; got {:?}",
                    out.attributes.floats.keys().collect::<Vec<_>>()
                )
            })[0];
            assert!(
                (got - wanted).abs() < 1e-4,
                "{name} is {got}, wanted {wanted}"
            );
        };
        check("add", 7.0);
        check("sub", -1.0);
        check("mul", 12.0);
        check("div", 0.75);
        check("pow", 81.0);
        check("sin", 3.0f32.sin());
        check("cos", 3.0f32.cos());
        check("dot", 0.0);
        check("len", 5.0);
        check("test", 1.0);
        check("switch", 4.0);
        assert!(
            (out.attributes.vectors["cross"][0] - glam::Vec3::new(4.0, -3.0, 0.0)).length() < 1e-5
        );
        assert!(
            (out.attributes.vectors["unit"][0] - glam::Vec3::new(0.6, 0.8, 0.0)).length() < 1e-5
        );
        assert!(out.attributes.vectors["ramp"][0].is_finite());
        assert!(out.attributes.floats["noise"][0].abs() <= 1.5);
        assert_eq!(out.attributes.vectors["ramp"].len(), out.point_count());

        let mix = Graph {
            nodes: vec![
                node(1, "Constant", vec![], vec![2.0, 1.0, 0.0, 0.0]),
                node(2, "Constant", vec![], vec![2.0, 0.0, 0.0, 1.0]),
                node(3, "Constant", vec![], vec![0.0, 1.0, 0.0, 0.0]),
                node(4, "Mix", vec![Some(1), Some(2), Some(3)], vec![]),
            ],
            outputs: vec![output("c@mixed", 4)],
        };
        let params = values_for(&mix, "amount", Class::Point);
        let out = evaluate(&[Some(&grid(2))], &params);
        assert!(
            (out.attributes.vectors["mixed"][0] - glam::Vec3::new(0.0, 0.0, 1.0)).length() < 1e-6
        );
    }

    #[test]
    fn a_primitive_output_lands_on_the_primitives() {
        let graph = Graph {
            nodes: vec![node(1, "Constant", vec![], vec![0.0, 1.0, 0.0, 0.0])],
            outputs: vec![output("f@face", 1)],
        };
        let input = crate::geometry::box_mesh(glam::Vec3::splat(2.0), 2);
        let values = values_for(&graph, "amount", Class::Primitive);
        let out = evaluate(&[Some(&input)], &values);
        assert_eq!(out.prim_attributes.floats["face"].len(), input.tri_count());
        assert!(!out.attributes.floats.contains_key("face"));
        assert!(
            out.prim_attributes.floats["face"]
                .iter()
                .all(|value| *value == 1.0)
        );
    }

    #[test]
    fn an_output_name_sets_the_attribute_type() {
        let graph = Graph {
            nodes: vec![
                node(1, "Constant", vec![], vec![1.0, 1.0, 0.0, 0.0]),
                node(2, "Constant", vec![], vec![0.0, 0.5, 0.0, 0.0]),
            ],
            outputs: vec![
                output("f@scalar", 1),
                output("v@dir", 1),
                output("c@tint", 2),
            ],
        };
        let values = values_for(&graph, "amount", Class::Point);
        let out = evaluate(&[Some(&grid(2))], &values);
        assert!(out.attributes.floats.contains_key("scalar"));
        assert!(out.attributes.vectors.contains_key("dir"));
        assert!(out.attributes.vectors.contains_key("tint"));
        assert_eq!(
            out.attributes.vectors["dir"][0],
            glam::Vec3::new(1.0, 0.0, 0.0)
        );
    }

    #[test]
    fn the_default_graph_writes_a_colour() {
        let values = Values(vec![
            Value::Text("vop".to_string()),
            Value::Text("amount".to_string()),
            Value::Int(0),
            Value::Text(String::new()),
        ]);
        let input = grid(4);
        let out = evaluate(&[Some(&input)], &values);
        assert_eq!(out.colors.len(), input.point_count());
        assert!(out.colors.iter().all(|colour| colour.is_finite()));
        let report = last_report().expect("report");
        assert_eq!(report.nodes, 2);
        assert_eq!(report.steps, 2);
        assert_eq!(report.outputs.len(), 1);
        assert_eq!(report.outputs[0].name, "Cd");
        assert_eq!(report.outputs[0].kind, SocketKind::Colour);
    }

    #[test]
    fn a_new_node_joins_the_graph() {
        let mut graph = Graph::default_graph();
        let id = graph.add(VopKind::Multiply);
        assert_eq!(id, 3);
        let node = graph.node(id).expect("node");
        assert_eq!(node.kind, "Multiply");
        assert!(
            node.inputs.iter().flatten().count() >= 1,
            "the new node is wired"
        );
        let mut looped = graph.clone();
        looped.connect(1, 0, Some(3));
        assert_eq!(looped.node(1).and_then(|n| n.input(0)), None);
        assert!(looped.candidates(1, 0).iter().all(|id| *id != 3));
    }

    #[test]
    fn removing_a_node_clears_its_wires() {
        let mut graph = Graph::default_graph();
        graph.remove(1);
        assert!(graph.node(1).is_none());
        assert_eq!(graph.node(2).and_then(|node| node.input(0)), None);
        assert!(graph.compile().is_ok());
    }

    #[test]
    fn a_loop_and_an_unknown_node_are_reported() {
        let looped = Graph {
            nodes: vec![
                node(1, "Add", vec![Some(2), None], vec![]),
                node(2, "Add", vec![Some(1), None], vec![]),
            ],
            outputs: vec![output("f@v", 1)],
        };
        let error = looped.compile().err().expect("a loop must fail");
        assert!(error.contains("loop"), "{error}");

        let unknown = Graph::parse(r#"{"nodes":[{"id":1,"kind":"Wrangle"}],"outputs":[]}"#)
            .err()
            .expect("an unknown node must fail");
        assert!(unknown.contains("Wrangle"), "{unknown}");

        let damaged = Graph::parse("{").err().expect("bad json");
        assert!(damaged.contains("graph"), "{damaged}");
    }

    #[test]
    fn the_text_parameter_round_trips_the_graph() {
        let graph = Graph::default_graph();
        let text = graph.to_text();
        let back = Graph::parse(&text).expect("parse");
        assert_eq!(back, graph);
        let mut values = values_for(&graph, "amount", Class::Point);
        store_graph(&mut values, &graph);
        assert_eq!(graph_from_values(&values), graph);
    }

    #[test]
    fn compiler_writes_nodes_in_dependency_order() {
        let graph = Graph {
            nodes: vec![
                node(3, "Add", vec![Some(2), Some(1)], vec![]),
                node(2, "Multiply", vec![Some(1), Some(1)], vec![]),
                node(1, "Float Parameter", vec![], vec![2.0]),
            ],
            outputs: vec![output("f@result", 3)],
        };
        let program = graph
            .compile_vex(Target::Geometry, "amount")
            .expect("compiles");
        let source = program.source();
        let first = source.find("float v1 =").expect("v1");
        let second = source.find("float v2 =").expect("v2");
        let third = source.find("float v3 =").expect("v3");
        assert!(first < second && second < third, "{source}");
        assert!(source.ends_with("f@result = float(v3);\n"), "{source}");
    }

    #[test]
    fn compiled_vex_matches_the_vop_cook_on_the_same_geometry() {
        // One network with bind, globals, uv, noise, ramp, mix, sin and clamps
        // runs twice on the same grid and parameters: through the VOP cook
        // (which compiles to VEX and runs it) and by running the compiled VEX
        // source straight through the shared VEX interpreter. Every output
        // attribute must agree within 1e-5.
        let mut geometry = grid(6);
        let uv: Vec<glam::Vec3> = geometry
            .positions
            .iter()
            .map(|p| glam::Vec3::new(p.x / 4.0 + 0.5, p.y / 4.0 + 0.5, 0.0))
            .collect();
        geometry
            .attributes
            .vectors
            .insert("uv".to_string(), uv.clone());
        geometry.attributes.vectors.insert("uv2".to_string(), uv);
        let constant = |id: u32, mode: f32, x: f32, y: f32, z: f32| {
            node(id, "Constant", vec![], vec![mode, x, y, z])
        };
        let graph = Graph {
            nodes: vec![
                {
                    let mut first = node(1, "Bind", vec![], vec![0.0]);
                    first.text = vec!["amount".to_string()];
                    first
                },
                node(2, "Global", vec![], vec![0.0]),
                node(3, "Global", vec![], vec![1.0]),
                node(4, "Uv", vec![], vec![]),
                node(5, "Noise", vec![Some(2)], vec![2.0, 0.75, 0.0, 0.0, 0.0]),
                {
                    let mut ramp = node(6, "Ramp", vec![Some(5)], vec![]);
                    ramp.values = VopKind::Ramp.defaults();
                    ramp
                },
                constant(7, 2.0, 0.2, 0.35, 0.5),
                node(8, "Mix", vec![Some(6), Some(7), Some(1)], vec![]),
                node(9, "Sin", vec![Some(1)], vec![]),
                node(10, "Multiply", vec![Some(9), Some(5)], vec![]),
                constant(11, 1.0, 0.0, 0.1, 0.25),
                node(12, "Multiply", vec![Some(11), Some(10)], vec![]),
                node(13, "Add", vec![Some(2), Some(12)], vec![]),
                constant(18, 0.0, 0.2, 0.0, 0.0),
                constant(19, 0.0, 0.9, 0.0, 0.0),
                {
                    let mut clamp = node(14, "Clamp", vec![Some(5), Some(18), Some(19)], vec![]);
                    clamp.values = VopKind::Clamp.defaults();
                    clamp
                },
                {
                    let mut out = node(15, "Output", vec![Some(13)], vec![]);
                    out.text = vec!["P".to_string()];
                    out
                },
                {
                    let mut out = node(16, "Output", vec![Some(8)], vec![]);
                    out.text = vec!["Cd".to_string()];
                    out
                },
                {
                    let mut out = node(17, "BindExport", vec![Some(10)], vec![0.0]);
                    out.text = vec!["wave".to_string()];
                    out
                },
                {
                    let mut out = node(20, "BindExport", vec![Some(14)], vec![0.0]);
                    out.name = "Banded".to_string();
                    out.text = vec!["banded".to_string()];
                    out
                },
            ],
            outputs: vec![],
        };
        let program = graph
            .compile_vex(Target::Geometry, "amount")
            .expect("the network compiles to VEX");
        let source = program.source().to_string();
        assert!(source.contains("f@amount"), "{source}");
        assert!(source.contains("@uv"), "{source}");
        let settings = Settings {
            name: "probe".to_string(),
            bind: "amount".to_string(),
            class: Class::Point,
        };
        let (cooked, report) = run(&graph, &geometry, &settings).expect("the VOP cook runs");
        let direct = crate::vex::run_mode(&source, &geometry, RunMode::Points)
            .expect("the compiled VEX runs directly");
        assert!(report.outputs.len() >= 3, "outputs: {:?}", report.outputs);
        assert!(program.output_names().contains(&"wave".to_string()));
        let max_diff = |a: f32, b: f32| (a - b).abs();
        assert_eq!(cooked.positions.len(), direct.positions.len());
        for (a, b) in cooked.positions.iter().zip(&direct.positions) {
            assert!(
                max_diff(a.x, b.x) <= 1e-5
                    && max_diff(a.y, b.y) <= 1e-5
                    && max_diff(a.z, b.z) <= 1e-5,
                "P differs: {a:?} vs {b:?}"
            );
        }
        for (a, b) in cooked.colors.iter().zip(&direct.colors) {
            assert!(
                max_diff(a.x, b.x) <= 1e-5
                    && max_diff(a.y, b.y) <= 1e-5
                    && max_diff(a.z, b.z) <= 1e-5,
                "Cd differs: {a:?} vs {b:?}"
            );
        }
        for (name, column) in &direct.attributes.floats {
            let other = cooked
                .attributes
                .floats
                .get(name)
                .unwrap_or_else(|| panic!("the VOP cook did not write float {name}"));
            assert_eq!(column.len(), other.len(), "{name} length");
            assert!(
                column
                    .iter()
                    .zip(other)
                    .all(|(a, b)| max_diff(*a, *b) <= 1e-5),
                "float {name} differs"
            );
        }
        for (name, column) in &direct.attributes.vectors {
            let other = cooked
                .attributes
                .vectors
                .get(name)
                .unwrap_or_else(|| panic!("the VOP cook did not write vector {name}"));
            assert_eq!(column.len(), other.len(), "{name} length");
            assert!(
                column
                    .iter()
                    .zip(other)
                    .all(|(a, b)| max_diff(a.x, b.x) <= 1e-5
                        && max_diff(a.y, b.y) <= 1e-5
                        && max_diff(a.z, b.z) <= 1e-5),
                "vector {name} differs"
            );
        }
        assert!(
            direct.attributes.floats.contains_key("wave"),
            "the compiled VEX writes wave"
        );
    }

    #[test]
    fn compile_errors_name_the_node_that_cannot_compile() {
        let unknown = Graph {
            nodes: vec![node(4, "Not A Vop", vec![], vec![])],
            outputs: vec![output("f@probe", 4)],
        };
        let error = unknown
            .compile_vex(Target::Geometry, "amount")
            .expect_err("an unknown node kind must not compile");
        assert_eq!(error.node, Some(4));
        assert!(error.message.contains("Not A Vop"), "{error}");
        let unwired = Graph {
            nodes: vec![node(7, "Output", vec![None], vec![])],
            outputs: vec![],
        };
        let error = unwired
            .compile_vex(Target::Geometry, "amount")
            .expect_err("an unwired Output must not compile");
        assert_eq!(error.node, Some(7));
        assert!(error.message.contains("Output node 7"), "{error}");
    }

    #[test]
    fn compiler_reports_a_cycle_on_the_node() {
        let graph = Graph {
            nodes: vec![
                node(1, "Add", vec![Some(2), None], vec![]),
                node(2, "Add", vec![Some(1), None], vec![]),
            ],
            outputs: vec![output("f@v", 1)],
        };
        let error = graph
            .compile_vex(Target::Geometry, "amount")
            .expect_err("a loop must fail");
        assert!(error.node.is_some(), "{error}");
        assert!(error.message.contains("loop through node"), "{error}");
    }

    #[test]
    fn compiler_reports_an_unwired_output_node() {
        let graph = Graph {
            nodes: vec![node(7, "Output", vec![None], vec![])],
            outputs: vec![],
        };
        let error = graph
            .compile_vex(Target::Geometry, "amount")
            .expect_err("an unwired Output must fail");
        assert_eq!(error.node, Some(7));
        assert!(error.message.contains("no input wired"), "{error}");
    }

    #[test]
    fn every_node_kind_compiles_and_runs_through_vex() {
        for kind in VopKind::ALL {
            let inputs = kind.input_names().len();
            let mut nodes: Vec<VopNode> = (0..inputs)
                .map(|slot| node(100 + slot as u32, "Float Parameter", vec![], vec![1.0]))
                .collect();
            let mut main = node(
                1,
                kind.name(),
                (0..inputs).map(|slot| Some(100 + slot as u32)).collect(),
                kind.defaults(),
            );
            main.text = kind.default_text();
            if kind == VopKind::Texture {
                main.text = vec!["assets/stream-icon.png".to_string()];
            }
            if kind == VopKind::Subnetwork {
                main.subnet = Some(Box::new(Graph {
                    nodes: vec![
                        node(10, "Sub Input", vec![], vec![0.0]),
                        node(11, "Sub Output", vec![Some(10)], vec![]),
                    ],
                    outputs: vec![],
                }));
            }
            let writes = matches!(kind, VopKind::Output | VopKind::BindExport);
            if writes {
                main.ensure_text(0, "probe");
                main.text[0] = "probe".to_string();
            }
            nodes.push(main);
            let graph = Graph {
                nodes,
                outputs: if writes {
                    vec![]
                } else {
                    vec![output("f@probe", 1)]
                },
            };
            let program = graph
                .compile_vex(Target::Geometry, "amount")
                .unwrap_or_else(|error| panic!("{}: {error}", kind.name()));
            assert!(!program.source().is_empty(), "{}", kind.name());
            let settings = Settings {
                name: "probe".to_string(),
                bind: "amount".to_string(),
                class: Class::Point,
            };
            let mut geometry = grid(2);
            let uv: Vec<glam::Vec3> = geometry
                .positions
                .iter()
                .map(|p| glam::Vec3::new(p.x / 4.0 + 0.5, p.y / 4.0 + 0.5, 0.0))
                .collect();
            geometry
                .attributes
                .vectors
                .insert("uv".to_string(), uv.clone());
            geometry.attributes.vectors.insert("uv2".to_string(), uv);
            let (out, _) = run(&graph, &geometry, &settings)
                .unwrap_or_else(|error| panic!("{}: {error}", kind.name()));
            let value = out
                .attributes
                .floats
                .get("probe")
                .unwrap_or_else(|| panic!("{} wrote no float probe", kind.name()))[0];
            assert!(value.is_finite(), "{} gave {value}", kind.name());
        }
    }

    #[test]
    fn texture_node_samples_a_file() {
        let graph = Graph {
            nodes: vec![
                node(1, "Global", vec![], vec![2.0]),
                {
                    let mut texture = node(2, "Texture", vec![Some(1)], vec![]);
                    texture.text = vec!["assets/stream-icon.png".to_string()];
                    texture
                },
                node(3, "Output", vec![Some(2)], vec![]),
            ],
            outputs: vec![],
        };
        let program = graph
            .compile_vex(Target::Geometry, "amount")
            .expect("texture compiles");
        assert!(
            program
                .source()
                .contains("texture(\"assets/stream-icon.png\"")
        );
        let settings = Settings {
            name: "tex".to_string(),
            bind: "amount".to_string(),
            class: Class::Point,
        };
        let (out, _) = run(&graph, &grid(3), &settings).expect("texture samples");
        assert!(
            out.colors
                .iter()
                .all(|c| c.x.is_finite() && c.y.is_finite() && c.z.is_finite())
        );
        assert!(
            out.colors
                .iter()
                .any(|c| c.x > 0.0 || c.y > 0.0 || c.z > 0.0)
        );
    }

    #[test]
    fn texture_node_needs_a_file() {
        let graph = Graph {
            nodes: vec![node(1, "Texture", vec![None], vec![])],
            outputs: vec![output("Cd", 1)],
        };
        let error = graph
            .compile_vex(Target::Geometry, "amount")
            .expect_err("empty texture path must fail");
        assert_eq!(error.node, Some(1));
        assert!(error.message.contains("no file path"), "{error}");
    }

    #[test]
    fn geometry_query_modes_compile_and_run() {
        for mode in 0..5 {
            let mut query = node(
                2,
                "Geometry Query",
                vec![Some(1), Some(3)],
                vec![mode as f32],
            );
            query.text = vec!["P".to_string()];
            let graph = Graph {
                nodes: vec![
                    node(1, "Global", vec![], vec![0.0]),
                    query,
                    node(3, "Float Parameter", vec![], vec![0.0]),
                    node(4, "Output", vec![Some(2)], vec![]),
                ],
                outputs: vec![],
            };
            let program = graph
                .compile_vex(Target::Geometry, "amount")
                .unwrap_or_else(|error| panic!("mode {mode}: {error}"));
            let settings = Settings {
                name: "query".to_string(),
                bind: "amount".to_string(),
                class: Class::Point,
            };
            run(&graph, &grid(3), &settings).unwrap_or_else(|error| panic!("mode {mode}: {error}"));
            if mode == 0 {
                assert!(program.source().contains("npoints(0)"));
            }
            if mode == 2 {
                assert!(program.source().contains("nearpoint(0"));
            }
            if mode == 4 {
                assert!(program.source().contains("point(0, \"P\""));
            }
        }
    }

    #[test]
    fn volume_sample_compiles_and_runs() {
        let graph = Graph {
            nodes: vec![node(1, "Global", vec![], vec![0.0]), {
                let mut volume = node(2, "Volume Sample", vec![Some(1)], vec![]);
                volume.text = vec!["density".to_string()];
                volume
            }],
            outputs: vec![output("f@probe", 2)],
        };
        let program = graph
            .compile_vex(Target::Geometry, "amount")
            .expect("volume sample compiles");
        assert!(program.source().contains("volumesample(\"density\""));
        let settings = Settings {
            name: "vol".to_string(),
            bind: "amount".to_string(),
            class: Class::Point,
        };
        let (out, _) = run(&graph, &grid(3), &settings).expect("volume sample runs");
        let values = out.attributes.floats.get("probe").expect("probe attribute");
        assert!(values.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn subnetwork_inlines_its_inner_graph() {
        let inner = Graph {
            nodes: vec![
                node(10, "Sub Input", vec![], vec![0.0]),
                node(11, "Float Parameter", vec![], vec![2.0]),
                node(12, "Multiply", vec![Some(10), Some(11)], vec![]),
                node(13, "Sub Output", vec![Some(12)], vec![]),
            ],
            outputs: vec![],
        };
        let mut sub = node(2, "Subnetwork", vec![Some(1)], vec![]);
        sub.subnet = Some(Box::new(inner));
        let graph = Graph {
            nodes: vec![node(1, "Float Parameter", vec![], vec![3.0]), sub],
            outputs: vec![output("v@probe", 2)],
        };
        let program = graph
            .compile_vex(Target::Geometry, "amount")
            .expect("subnetwork compiles");
        assert!(program.source().contains("s2_v12"));
        let settings = Settings {
            name: "sub".to_string(),
            bind: "amount".to_string(),
            class: Class::Point,
        };
        let (out, _) = run(&graph, &grid(2), &settings).expect("subnetwork runs");
        let values = out
            .attributes
            .vectors
            .get("probe")
            .expect("probe attribute");
        assert!(
            (values[0] - glam::Vec3::splat(6.0)).length() < 1e-5,
            "got {}",
            values[0]
        );
    }

    #[test]
    fn subnetwork_reports_missing_inner_network() {
        let graph = Graph {
            nodes: vec![
                node(2, "Subnetwork", vec![None], vec![]),
                node(3, "Output", vec![Some(2)], vec![]),
            ],
            outputs: vec![],
        };
        let error = graph
            .compile_vex(Target::Geometry, "amount")
            .expect_err("empty subnetwork must fail");
        assert_eq!(error.node, Some(2));
        assert!(error.message.contains("no network inside"), "{error}");
    }

    #[test]
    fn copied_network_compiles_to_the_same_vex() {
        let graph = Graph {
            nodes: vec![
                node(1, "Global", vec![], vec![0.0]),
                node(2, "Float Parameter", vec![], vec![0.5]),
                node(3, "Multiply", vec![Some(1), Some(2)], vec![]),
                node(4, "Output", vec![Some(3)], vec![]),
            ],
            outputs: vec![],
        };
        let ids: Vec<u32> = graph.nodes.iter().map(|node| node.id).collect();
        let copied = graph.extract(&ids);
        assert_eq!(copied.nodes.len(), graph.nodes.len());
        assert!(
            copied
                .nodes
                .iter()
                .any(|node| node.input(0).is_some() && node.input(1).is_some())
        );
        let original = graph
            .compile_vex(Target::Geometry, "amount")
            .expect("original compiles");
        let copy = copied
            .compile_vex(Target::Geometry, "amount")
            .expect("copy compiles");
        assert_eq!(original.source(), copy.source());

        // Pasting into another graph remaps ids but keeps the internal wire.
        let mut target = Graph::default();
        let added = target.paste(&copied, [20.0, 10.0]);
        assert_eq!(added.len(), copied.nodes.len());
        let pasted = target.node(added[2]).expect("pasted multiply");
        assert_eq!(pasted.input(0), Some(added[0]));
        assert_eq!(pasted.input(1), Some(added[1]));
        assert!((pasted.pos[0] - 20.0).abs() < 1e-5);
        let pasted_program = target
            .compile_vex(Target::Geometry, "amount")
            .expect("pasted graph compiles");
        assert_eq!(
            original
                .source()
                .replace("v1", "v4")
                .replace("v2", "v5")
                .replace("v3", "v6"),
            pasted_program
                .source()
                .replace("v1", "v4")
                .replace("v2", "v5")
                .replace("v3", "v6")
        );
    }

    #[test]
    fn extract_keeps_only_wires_between_copied_nodes() {
        let graph = Graph {
            nodes: vec![
                node(1, "Float Parameter", vec![], vec![1.0]),
                node(2, "Multiply", vec![Some(1), Some(1)], vec![]),
                node(3, "Add", vec![Some(1), Some(2)], vec![]),
            ],
            outputs: vec![],
        };
        let copied = graph.extract(&[2, 3]);
        let multiply = copied.node(1).expect("multiply kept");
        assert_eq!(multiply.input(0), None);
        let add = copied.node(2).expect("add kept");
        assert_eq!(add.input(0), None);
        assert_eq!(add.input(1), Some(1));
    }
    #[test]
    fn light_and_shading_vops_compile_to_vex_and_run() {
        let mut light_colour = node(1, "Light Colour", vec![], vec![]);
        light_colour.values = vec![1.0, 0.8, 0.6];
        let intensity = node(2, "Light Intensity", vec![], vec![2.0]);
        let position = node(3, "Light Position", vec![], vec![]);
        let direction = node(4, "Light Direction", vec![], vec![]);
        let normal = node(5, "Vector Parameter", vec![], vec![0.0, 1.0, 0.0]);
        let light_dir = node(6, "Vector Parameter", vec![], vec![0.0, 1.0, 0.0]);
        let point = node(7, "Vector Parameter", vec![], vec![1.0, 2.0, 3.0]);
        let lambert = node(8, "Lambert", vec![Some(5), Some(6)], vec![]);
        let specular = node(9, "Specular", vec![Some(5), Some(6), Some(6)], vec![0.25]);
        let fresnel = node(10, "Fresnel", vec![Some(5), Some(6)], vec![1.5]);
        let bump = node(11, "Bump", vec![Some(5), Some(2)], vec![1.0]);
        let displace = node(
            12,
            "Displace on Surface",
            vec![Some(7), Some(5), Some(2)],
            vec![],
        );
        let illum = node(
            13,
            "Illum Loop",
            vec![Some(1), Some(5), Some(1), Some(6)],
            vec![2.0],
        );
        let shadow = node(14, "Light Shadow", vec![Some(7), Some(5)], vec![]);
        let graph = Graph {
            nodes: vec![
                light_colour,
                intensity,
                position,
                direction,
                normal,
                light_dir,
                point,
                lambert,
                specular,
                fresnel,
                bump,
                displace,
                illum,
                shadow,
            ],
            outputs: vec![
                output("f@lambert", 8),
                output("f@specular", 9),
                output("f@fresnel", 10),
                output("v@bump", 11),
                output("v@displaced", 12),
                output("f@shadow", 14),
                output("Cd", 13),
                output("f@intensity", 2),
                output("v@lightpos", 3),
                output("v@lightdir", 4),
                output("c@lightcolour", 1),
            ],
        };
        let program = graph
            .compile_vex(Target::Geometry, "amount")
            .expect("light and shading graph compiles");
        for call in [
            "light_color(",
            "light_intensity(",
            "light_position(",
            "light_direction(",
            "light_shadow(",
            "lambert(",
            "specular(",
            "fresnel(",
            "bump(",
            "displace_surface(",
            "illum_loop(",
        ] {
            assert!(program.source().contains(call), "missing {call} in VEX");
        }
        assert!(
            graph.compile_vex(Target::Surface, "look").is_ok(),
            "the same light graph compiles for a surface VOP network"
        );
        let settings = Settings {
            name: "lighting".to_string(),
            bind: "amount".to_string(),
            class: Class::Point,
        };
        let (out, _) = run(&graph, &grid(2), &settings).expect("light graph runs");
        let probe = |name: &str| out.attributes.floats.get(name).expect(name)[0];
        assert!((probe("lambert") - 1.0).abs() < 1e-4);
        assert!((probe("specular") - 1.0).abs() < 1e-4);
        assert!((probe("fresnel") - 0.04).abs() < 1e-4);
        assert!((probe("intensity") - 2.0).abs() < 1e-4);
        assert!(probe("shadow").is_finite());
        let bump_vec = out.attributes.vectors["bump"][0];
        assert!((bump_vec.length() - 1.0).abs() < 1e-4);
        let displaced = out.attributes.vectors["displaced"][0];
        assert!((displaced - glam::Vec3::new(1.0, 4.0, 3.0)).length() < 1e-4);
        let light_pos = out.attributes.vectors["lightpos"][0];
        assert!((light_pos - glam::Vec3::new(2.0, 3.0, 2.0)).length() < 1e-5);
        let light_dir = out.attributes.vectors["lightdir"][0];
        assert!((light_dir - glam::Vec3::new(0.0, -1.0, 0.0)).length() < 1e-5);
        let lit = out.colors[0];
        assert!((lit.x - 2.08).abs() < 1e-3, "red {lit:?}");
        assert!((lit.y - 1.344).abs() < 1e-3, "green {lit:?}");
        assert!((lit.z - 0.768).abs() < 1e-3, "blue {lit:?}");
    }

    #[test]
    fn volume_sample_reads_a_real_volume_and_texture_reads_image_pixels() {
        let volume = crate::geometry_types::volume_primitive(
            "Sphere",
            glam::Vec3::ONE,
            0.65,
            8,
            0.0,
            "heat",
            "Slice",
        );
        let centre = node(1, "Vector Parameter", vec![], vec![0.0, 0.0, 0.0]);
        let mut sample = node(2, "Volume Sample", vec![Some(1)], vec![]);
        sample.text = vec!["heat".to_string()];
        let graph = Graph {
            nodes: vec![centre, sample],
            outputs: vec![output("f@probe", 2)],
        };
        let program = graph
            .compile_vex(Target::Geometry, "amount")
            .expect("volume sample compiles");
        assert!(program.source().contains("volumesample(\"heat\""));
        let settings = Settings {
            name: "volume".to_string(),
            bind: "amount".to_string(),
            class: Class::Point,
        };
        let (out, _) = run(&graph, &volume, &settings).expect("volume sample runs");
        let values = out.attributes.floats.get("probe").expect("probe");
        assert!(!values.is_empty());
        assert!(
            values.iter().all(|value| *value > 0.9),
            "centre of the sphere volume should be dense, got {values:?}"
        );

        // A missing field reads as zero, and no procedural fallback invents a field.
        let mut missing = node(3, "Vector Parameter", vec![], vec![0.0, 0.0, 0.0]);
        missing.name = "centre".to_string();
        let mut sample_missing = node(4, "Volume Sample", vec![Some(3)], vec![]);
        sample_missing.text = vec!["missing".to_string()];
        let graph_missing = Graph {
            nodes: vec![missing, sample_missing],
            outputs: vec![output("f@probe", 4)],
        };
        let (missing_out, _) = run(&graph_missing, &volume, &settings).expect("missing field");
        assert!(
            missing_out
                .attributes
                .floats
                .get("probe")
                .unwrap()
                .iter()
                .all(|value| *value == 0.0)
        );
        let centre2 = node(5, "Vector Parameter", vec![], vec![0.0, 0.0, 0.0]);
        let mut sample_plain = node(6, "Volume Sample", vec![Some(5)], vec![]);
        sample_plain.text = vec!["density".to_string()];
        let graph_plain = Graph {
            nodes: vec![centre2, sample_plain],
            outputs: vec![output("f@probe", 6)],
        };
        let (plain_out, _) = run(&graph_plain, &grid(2), &settings).expect("no volume");
        assert!(
            plain_out
                .attributes
                .floats
                .get("probe")
                .unwrap()
                .iter()
                .all(|value| *value == 0.0),
            "a geometry without volumes must not use a procedural stand-in"
        );

        // Texture reads real pixels from an image file.
        let dir = std::env::temp_dir().join(format!("stream-vop-texture-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let image_path = dir.join("colours.png");
        let mut rgba = Vec::new();
        for (r, g, b) in [(255, 0, 0), (255, 0, 0), (0, 0, 255), (0, 0, 255)] {
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
        std::fs::write(&image_path, crate::png::encode(4, 1, &rgba)).unwrap();
        let texture_uv = |x: f32| {
            let uv = node(1, "Vector Parameter", vec![], vec![x, 0.5, 0.0]);
            let mut texture = node(2, "Texture", vec![Some(1)], vec![]);
            texture.text = vec![image_path.to_string_lossy().to_string()];
            Graph {
                nodes: vec![uv, texture],
                outputs: vec![output("Cd", 2)],
            }
        };
        let (red_out, _) = run(&texture_uv(0.25), &grid(2), &settings).expect("red sample");
        let red = red_out.colors[0];
        assert!(
            red.x > 0.8 && red.y < 0.2 && red.z < 0.2,
            "red pixel {red:?}"
        );
        let (blue_out, _) = run(&texture_uv(0.75), &grid(2), &settings).expect("blue sample");
        let blue = blue_out.colors[0];
        assert!(
            blue.z > 0.8 && blue.x < 0.2 && blue.y < 0.2,
            "blue pixel {blue:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
