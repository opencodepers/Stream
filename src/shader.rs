//! A material model of our own: a small graph of shading nodes that run per
//! pixel.
//!
//! A COP network makes a picture; a material makes the quantities a surface
//! needs at one point. This module has no image in it and does not touch
//! `src/cop.rs`: a material is evaluated at a [`Surface`] and answers with a
//! [`Shaded`].
//!
//! # The quantities a surface needs
//!
//! ```text
//! Surface              what the renderer knows about the point
//!   position  normal  view  uv  tangent  bitangent
//! Shaded               what the material answers
//!   normal  base_color  roughness  metallic  specular  emission  opacity
//! ```
//!
//! `normal` is the shading normal, so a bump or a normal map gives a surface a
//! different normal from the one the geometry has. `specular` scales the
//! dielectric reflectance: `f0` is `0.04 * specular` for a dielectric and the
//! base colour for a metal.
//!
//! # The graph
//!
//! Nodes are wired into a graph and the graph is compiled into a topological
//! order. Every node gives a [`Value`]: a float or a vector, so a vector plug
//! into a float input takes the average of its three parts and a float plug
//! into a vector input spreads over all three.
//!
//! # The light
//!
//! The shading maths in [`shade`] is the part the renderer calls:
//!
//! - diffuse is `base * (1 - metallic) * max(n . l, 0) * intensity`, with no
//!   `1 / pi` factor, so a light of unit intensity facing a white surface
//!   returns exactly one;
//! - specular is GGX with a Smith shadowing term and a Schlick Fresnel term,
//!   with `alpha = roughness * roughness`;
//! - Fresnel is Schlick: `f0 + (1 - f0) * (1 - cos)^5`, and
//!   `f0 = ((ior - 1) / (ior + 1))^2`, so an ior of 1.5 gives 0.04.
//!
//! # What is not here
//!
//! There is no MaterialX file, no UsdShade file read or write, no transmission
//! or refracted glass, no subsurface scattering, no texture file, no layer or
//! mask stack, no GPU and no threads. VEX Surface and VEX Displacement snippets
//! run through the existing VEX interpreter (`src/vex/`). See `docs/MATERIALS.md`.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::nodes::Values;
use crate::vex::{SurfaceInput, SurfaceProgram};

// ---- the surface and what a material answers ----------------------------------

/// What the renderer knows about one point of a surface. Every vector is in
/// world space and `view` points from the point to the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub position: Vec3,
    pub normal: Vec3,
    pub view: Vec3,
    pub uv: Vec2,
    /// Second UV set read by texture nodes that pick `uv2`.
    pub uv2: Vec2,
    pub tangent: Vec3,
    pub bitangent: Vec3,
}

impl Surface {
    /// A surface facing the eye, with a tangent frame built from the normal.
    pub fn facing(position: Vec3, normal: Vec3, view: Vec3, uv: Vec2) -> Surface {
        let normal = normal.normalize_or(Vec3::Y);
        let tangent = if normal.x.abs() < 0.9 {
            normal.cross(Vec3::X)
        } else {
            normal.cross(Vec3::Z)
        }
        .normalize_or(Vec3::X);
        let bitangent = normal.cross(tangent).normalize_or(Vec3::Z);
        Surface {
            position,
            normal,
            view: view.normalize_or(Vec3::Y),
            uv,
            uv2: uv,
            tangent,
            bitangent,
        }
    }

    /// The same surface with a second UV set.
    pub fn with_uv2(mut self, uv2: Vec2) -> Surface {
        self.uv2 = uv2;
        self
    }

    /// The same surface with a tangent frame built from real UV derivatives.
    pub fn with_tangent(mut self, tangent: Vec3, bitangent: Vec3) -> Surface {
        self.tangent = tangent.normalize_or(self.tangent);
        self.bitangent = bitangent.normalize_or(self.bitangent);
        self
    }

    /// The same surface with a new UV, used for the bump gradient.
    fn at_uv(self, uv: Vec2) -> Surface {
        Surface { uv, ..self }
    }
}

/// What a material answers for one point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shaded {
    pub normal: Vec3,
    pub base_color: Vec3,
    pub roughness: f32,
    pub metallic: f32,
    pub specular: f32,
    pub emission: Vec3,
    pub opacity: f32,
}

impl Default for Shaded {
    fn default() -> Self {
        Shaded {
            normal: Vec3::Y,
            base_color: Vec3::new(0.8, 0.8, 0.8),
            roughness: 0.5,
            metallic: 0.0,
            specular: 1.0,
            emission: Vec3::ZERO,
            opacity: 1.0,
        }
    }
}

impl Shaded {
    /// A diffuse surface of one colour.
    pub fn diffuse(color: Vec3) -> Shaded {
        Shaded {
            base_color: color,
            specular: 0.0,
            roughness: 1.0,
            ..Shaded::default()
        }
    }

    /// The dielectric reflectance at normal incidence.
    pub fn f0(&self) -> Vec3 {
        Vec3::splat(0.04 * self.specular).lerp(self.base_color, self.metallic.clamp(0.0, 1.0))
    }
}

/// A directional light. `direction` points from the surface towards the light,
/// and `intensity` of one means "the value a white surface returns when it
/// faces the light".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub direction: Vec3,
    pub color: Vec3,
    pub intensity: f32,
}

impl Light {
    pub fn new(direction: Vec3, color: Vec3, intensity: f32) -> Light {
        Light {
            direction,
            color,
            intensity,
        }
    }

    /// A white light, with its direction given.
    pub fn white(direction: Vec3, intensity: f32) -> Light {
        Light::new(direction, Vec3::ONE, intensity)
    }
}

// ---- the shading maths --------------------------------------------------------

/// Schlick's Fresnel term for a dielectric with this ior.
pub fn fresnel(cos_theta: f32, ior: f32) -> f32 {
    let ratio = (ior - 1.0) / (ior + 1.0);
    let f0 = ratio * ratio;
    let cos = cos_theta.clamp(0.0, 1.0);
    f0 + (1.0 - f0) * (1.0 - cos).powi(5)
}

/// The GGX normal distribution.
fn ggx_distribution(ndh: f32, roughness: f32) -> f32 {
    let alpha = (roughness * roughness).max(1e-4);
    let a2 = alpha * alpha;
    let ndh = ndh.clamp(0.0, 1.0);
    let root = ndh * ndh * (a2 - 1.0) + 1.0;
    a2 / (std::f32::consts::PI * root * root).max(1e-9)
}

/// The Smith shadowing term with the Schlick approximation.
fn smith_g(ndv: f32, ndl: f32, roughness: f32) -> f32 {
    let k = (roughness * roughness + 1.0) * 0.5 * 0.5;
    let gv = ndv / (ndv * (1.0 - k) + k).max(1e-6);
    let gl = ndl / (ndl * (1.0 - k) + k).max(1e-6);
    gv * gl
}

/// The specular lobe for one light, without the light's colour or intensity.
pub fn specular(normal: Vec3, view: Vec3, light: Vec3, f0: Vec3, roughness: f32) -> Vec3 {
    let n = normal.normalize_or(Vec3::Y);
    let v = view.normalize_or(Vec3::Y);
    let l = light.normalize_or(Vec3::Y);
    let ndl = n.dot(l).max(0.0);
    let ndv = n.dot(v).max(0.0);
    if ndl <= 0.0 || ndv <= 0.0 {
        return Vec3::ZERO;
    }
    let h = (v + l).normalize_or(n);
    let ndh = n.dot(h).max(0.0);
    let vdh = v.dot(h).max(0.0);
    let d = ggx_distribution(ndh, roughness);
    let g = smith_g(ndv, ndl, roughness);
    // Schlick with the f0 colour: the term stays a colour for a metal.
    let fresnel = f0 + (Vec3::ONE - f0) * (1.0 - vdh).powi(5);
    fresnel * (d * g / (4.0 * ndv * ndl).max(1e-6))
}

/// Shade one point: emission, then every light's diffuse and specular, then a
/// flat ambient term.
/// A light after the VEX light and shadow snippets ran, ready for shading.
#[derive(Clone, Copy, Debug)]
pub struct ShadeLight {
    pub direction: Vec3,
    pub color: Vec3,
    pub intensity: f32,
    /// Shadow strength: 0 fully lit, 1 fully dark.
    pub shadow: f32,
}

pub fn shade(shaded: &Shaded, surface: &Surface, lights: &[Light], ambient: Vec3) -> Vec3 {
    let lights: Vec<ShadeLight> = lights
        .iter()
        .map(|light| ShadeLight {
            direction: light.direction,
            color: light.color,
            intensity: light.intensity,
            shadow: 0.0,
        })
        .collect();
    shade_lit(shaded, surface, &lights, ambient)
}

/// Shade with per-light shadow factors. A shadow of 0 leaves the light at full
/// strength and 1 removes it.
pub fn shade_lit(shaded: &Shaded, surface: &Surface, lights: &[ShadeLight], ambient: Vec3) -> Vec3 {
    let mut normal = shaded.normal.normalize_or(surface.normal);
    let view = surface.view.normalize_or(Vec3::Y);
    if normal.dot(view) < 0.0 {
        // A surface is lit from both sides.
        normal = -normal;
    }
    let metal = shaded.metallic.clamp(0.0, 1.0);
    let diffuse_weight = 1.0 - metal;
    let mut color = shaded.emission + shaded.base_color * ambient * diffuse_weight;
    let f0 = shaded.f0();
    for light in lights {
        let strength = light.intensity * (1.0 - light.shadow.clamp(0.0, 1.0));
        if strength <= 0.0 {
            continue;
        }
        let direction = light.direction.normalize_or(Vec3::Y);
        let ndl = normal.dot(direction).max(0.0);
        if ndl <= 0.0 {
            continue;
        }
        let diffuse = shaded.base_color * (diffuse_weight * ndl * strength);
        let spec = specular(normal, view, direction, f0, shaded.roughness) * strength;
        color += (diffuse + spec) * light.color;
    }
    // Opacity mixes the surface with black, which is what a matte render does.
    color * shaded.opacity.clamp(0.0, 1.0)
}

// ---- values and the node set --------------------------------------------------

/// What a shading node gives: a float or a vector.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Float(f32),
    Vector(Vec3),
}

impl Value {
    pub fn as_float(self) -> f32 {
        match self {
            Value::Float(value) => value,
            Value::Vector(vector) => (vector.x + vector.y + vector.z) / 3.0,
        }
    }

    pub fn as_vector(self) -> Vec3 {
        match self {
            Value::Float(value) => Vec3::splat(value),
            Value::Vector(vector) => vector,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShaderKind {
    Constant,
    Parameter,
    Dot,
    Cross,
    Normalize,
    Mix,
    Multiply,
    Add,
    Pow,
    Noise,
    Checker,
    UvLookup,
    Fresnel,
    NormalMap,
    Bump,
    Principled,
    Output,
}

impl ShaderKind {
    pub const ALL: [ShaderKind; 17] = [
        ShaderKind::Constant,
        ShaderKind::Parameter,
        ShaderKind::Dot,
        ShaderKind::Cross,
        ShaderKind::Normalize,
        ShaderKind::Mix,
        ShaderKind::Multiply,
        ShaderKind::Add,
        ShaderKind::Pow,
        ShaderKind::Noise,
        ShaderKind::Checker,
        ShaderKind::UvLookup,
        ShaderKind::Fresnel,
        ShaderKind::NormalMap,
        ShaderKind::Bump,
        ShaderKind::Principled,
        ShaderKind::Output,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ShaderKind::Constant => "Constant",
            ShaderKind::Parameter => "Parameter",
            ShaderKind::Dot => "Dot",
            ShaderKind::Cross => "Cross",
            ShaderKind::Normalize => "Normalize",
            ShaderKind::Mix => "Mix",
            ShaderKind::Multiply => "Multiply",
            ShaderKind::Add => "Add",
            ShaderKind::Pow => "Pow",
            ShaderKind::Noise => "Noise",
            ShaderKind::Checker => "Checker",
            ShaderKind::UvLookup => "UV Lookup",
            ShaderKind::Fresnel => "Fresnel",
            ShaderKind::NormalMap => "Normal Map",
            ShaderKind::Bump => "Bump",
            ShaderKind::Principled => "Principled",
            ShaderKind::Output => "Output",
        }
    }

    pub fn from_name(name: &str) -> Option<ShaderKind> {
        ShaderKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.name().eq_ignore_ascii_case(name.trim()))
    }

    pub fn is_known(name: &str) -> bool {
        ShaderKind::from_name(name).is_some()
    }

    pub fn input_names(self) -> &'static [&'static str] {
        match self {
            ShaderKind::Dot | ShaderKind::Cross | ShaderKind::Multiply | ShaderKind::Add => {
                &["a", "b"]
            }
            ShaderKind::Pow => &["base", "exponent"],
            ShaderKind::Normalize => &["input"],
            ShaderKind::Mix => &["a", "b", "t"],
            ShaderKind::NormalMap => &["color"],
            ShaderKind::Bump => &["height"],
            ShaderKind::Principled => &[
                "Base Colour",
                "Roughness",
                "Metallic",
                "Specular",
                "Emission",
                "Opacity",
                "Shading Normal",
            ],
            ShaderKind::Output => &["surface"],
            ShaderKind::Constant
            | ShaderKind::Parameter
            | ShaderKind::Noise
            | ShaderKind::Checker
            | ShaderKind::UvLookup
            | ShaderKind::Fresnel => &[],
        }
    }

    /// The values a fresh node holds, which are also the defaults an unwired
    /// input takes.
    pub fn defaults(self) -> Vec<f32> {
        match self {
            ShaderKind::Constant => vec![0.8, 0.8, 0.8],
            // Which surface input: position, normal, view, uv, tangent.
            ShaderKind::Parameter => vec![1.0],
            ShaderKind::Dot | ShaderKind::Cross | ShaderKind::Normalize => Vec::new(),
            ShaderKind::Mix => vec![0.5],
            ShaderKind::Multiply => vec![1.0, 1.0, 1.0],
            ShaderKind::Add => vec![0.0, 0.0, 0.0],
            ShaderKind::Pow => vec![1.0, 1.0, 1.0],
            // Scale, seed, amplitude.
            ShaderKind::Noise => vec![4.0, 0.0, 1.0],
            // Scale U, scale V, colour A, colour B.
            ShaderKind::Checker => vec![8.0, 8.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            // Scale U, scale V, then the four corners.
            ShaderKind::UvLookup => vec![
                1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0,
            ],
            ShaderKind::Fresnel => vec![1.5],
            ShaderKind::NormalMap => Vec::new(),
            ShaderKind::Bump => vec![1.0],
            // Base, roughness, metallic, specular, emission, opacity.
            ShaderKind::Principled => {
                vec![0.8, 0.8, 0.8, 0.5, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]
            }
            ShaderKind::Output => Vec::new(),
        }
    }

    pub fn value_labels(self) -> &'static [&'static str] {
        match self {
            ShaderKind::Constant => &["Red", "Green", "Blue"],
            ShaderKind::Parameter => &["Which"],
            ShaderKind::Dot | ShaderKind::Cross | ShaderKind::Normalize => &[],
            ShaderKind::Mix => &["T"],
            ShaderKind::Multiply | ShaderKind::Add | ShaderKind::Pow => {
                &["B Red", "B Green", "B Blue"]
            }
            ShaderKind::Noise => &["Scale", "Seed", "Amplitude"],
            ShaderKind::Checker => &[
                "Scale U", "Scale V", "A Red", "A Green", "A Blue", "B Red", "B Green", "B Blue",
            ],
            ShaderKind::UvLookup => &[
                "Scale U", "Scale V", "00 Red", "00 Green", "00 Blue", "10 Red", "10 Green",
                "10 Blue", "01 Red", "01 Green", "01 Blue", "11 Red", "11 Green", "11 Blue",
            ],
            ShaderKind::Fresnel => &["IOR"],
            ShaderKind::NormalMap => &[],
            ShaderKind::Bump => &["Scale"],
            ShaderKind::Principled => &[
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
            ShaderKind::Output => &[],
        }
    }

    pub fn value_choice(self, index: usize) -> Option<&'static [&'static str]> {
        match (self, index) {
            (ShaderKind::Parameter, 0) => Some(&["Position", "Normal", "View", "UV", "Tangent"]),
            _ => None,
        }
    }

    pub fn default_name(self) -> &'static str {
        match self {
            ShaderKind::Constant => "constant",
            ShaderKind::Parameter => "parameter",
            ShaderKind::Dot => "dot",
            ShaderKind::Cross => "cross",
            ShaderKind::Normalize => "normalize",
            ShaderKind::Mix => "mix",
            ShaderKind::Multiply => "multiply",
            ShaderKind::Add => "add",
            ShaderKind::Pow => "pow",
            ShaderKind::Noise => "noise",
            ShaderKind::Checker => "checker",
            ShaderKind::UvLookup => "lookup",
            ShaderKind::Fresnel => "fresnel",
            ShaderKind::NormalMap => "normalmap",
            ShaderKind::Bump => "bump",
            ShaderKind::Principled => "surface",
            ShaderKind::Output => "output",
        }
    }
}

fn parameter(values: &[f32], index: usize, fallback: f32) -> f32 {
    values.get(index).copied().unwrap_or(fallback)
}

fn color_at(values: &[f32], start: usize, fallback: Vec3) -> Vec3 {
    if values.len() < start + 3 {
        return fallback;
    }
    Vec3::new(values[start], values[start + 1], values[start + 2])
}

// ---- the graph ----------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShaderNode {
    pub id: u32,
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub inputs: Vec<Option<u32>>,
    #[serde(default)]
    pub values: Vec<f32>,
}

impl ShaderNode {
    pub fn kind_of(&self) -> Option<ShaderKind> {
        ShaderKind::from_name(&self.kind)
    }

    pub fn input(&self, slot: usize) -> Option<u32> {
        self.inputs.get(slot).copied().flatten()
    }

    pub fn label(&self) -> String {
        let name = self.name.trim();
        if name.is_empty() {
            self.kind_of()
                .map(|kind| kind.default_name().to_string())
                .unwrap_or_else(|| "node".to_string())
        } else {
            name.to_string()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Graph {
    #[serde(default)]
    pub nodes: Vec<ShaderNode>,
    #[serde(default)]
    pub output: Option<u32>,
}

impl Graph {
    pub fn parse(text: &str) -> Result<Graph, String> {
        if text.trim().is_empty() {
            return Ok(Graph::default_graph());
        }
        let graph: Graph = serde_json::from_str(text)
            .map_err(|error| format!("Material could not read its graph: {error}"))?;
        for node in &graph.nodes {
            if !ShaderKind::is_known(&node.kind) {
                return Err(format!(
                    "Material has no node called {} (node {})",
                    node.kind, node.id
                ));
            }
        }
        Ok(graph)
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The graph a fresh node starts with: a checker into a surface, then an
    /// output.
    pub fn default_graph() -> Graph {
        Graph {
            nodes: vec![
                ShaderNode {
                    id: 1,
                    kind: "Checker".to_string(),
                    name: "checker".to_string(),
                    inputs: vec![],
                    values: vec![8.0, 8.0, 0.1, 0.1, 0.1, 0.9, 0.9, 0.9],
                },
                ShaderNode {
                    id: 2,
                    kind: "Principled".to_string(),
                    name: "surface".to_string(),
                    inputs: vec![Some(1), None, None, None, None, None, None],
                    values: vec![0.8, 0.8, 0.8, 0.35, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
                },
                ShaderNode {
                    id: 3,
                    kind: "Output".to_string(),
                    name: "output".to_string(),
                    inputs: vec![Some(2)],
                    values: vec![],
                },
            ],
            output: Some(3),
        }
    }

    pub fn node(&self, id: u32) -> Option<&ShaderNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn node_mut(&mut self, id: u32) -> Option<&mut ShaderNode> {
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

    /// Add a node, wired to the newest node, and make it the output.
    pub fn add(&mut self, kind: ShaderKind) -> u32 {
        let id = self.next_id();
        let mut node = ShaderNode {
            id,
            kind: kind.name().to_string(),
            name: String::new(),
            inputs: vec![None; kind.input_names().len()],
            values: kind.defaults(),
        };
        if let Some(previous) = self.nodes.last().map(|node| node.id) {
            for slot in 0..node.inputs.len() {
                node.inputs[slot] = Some(previous);
            }
        }
        self.nodes.push(node);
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
            return Err("Material has no nodes".to_string());
        }
        let mut order: Vec<u32> = Vec::with_capacity(self.nodes.len());
        let mut state: std::collections::BTreeMap<u32, u8> = std::collections::BTreeMap::new();
        for node in &self.nodes {
            self.visit(node.id, &mut state, &mut order)?;
        }
        let mut index: std::collections::BTreeMap<u32, usize> = std::collections::BTreeMap::new();
        for (slot, id) in order.iter().enumerate() {
            index.insert(*id, slot);
        }
        let mut steps = Vec::with_capacity(order.len());
        for id in &order {
            let node = self
                .node(*id)
                .ok_or_else(|| format!("Material lost node {id}"))?;
            let kind = node
                .kind_of()
                .ok_or_else(|| format!("Material has no node called {}", node.kind))?;
            let mut inputs = Vec::with_capacity(kind.input_names().len());
            for slot in 0..kind.input_names().len() {
                inputs.push(node.input(slot).map(|source| index[&source]));
            }
            steps.push(Step {
                id: *id,
                kind,
                values: node.values.clone(),
                inputs,
            });
        }
        let output = self
            .output_node()
            .and_then(|id| index.get(&id).copied())
            .ok_or_else(|| "Material has no output node".to_string())?;
        Ok(Program { steps, output })
    }

    fn visit(
        &self,
        id: u32,
        state: &mut std::collections::BTreeMap<u32, u8>,
        order: &mut Vec<u32>,
    ) -> Result<(), String> {
        match state.get(&id).copied() {
            Some(2) => return Ok(()),
            Some(_) => {
                return Err(format!(
                    "Material has a loop through node {id}; a wire cannot feed itself"
                ));
            }
            None => {}
        }
        let node = self
            .node(id)
            .ok_or_else(|| format!("Material is wired to node {id}, which is missing"))?;
        state.insert(id, 1);
        for source in node.inputs.iter().flatten().copied() {
            self.visit(source, state, order)?;
        }
        state.insert(id, 2);
        order.push(id);
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct Step {
    id: u32,
    kind: ShaderKind,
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

/// A compiled material: a graph, a VEX Surface snippet with optional VEX
/// Displacement, or one fixed answer.
#[derive(Clone, Debug)]
pub struct SurfaceShader {
    source: Source,
}

#[derive(Clone, Debug)]
enum Source {
    Graph(Program),
    Vex {
        surface: Option<SurfaceProgram>,
        displacement: Option<SurfaceProgram>,
        displacement_scale: f32,
    },
    Fixed(Shaded),
    /// A baked UV texture, sampled per surface with repeat wrapping.
    Baked(std::sync::Arc<crate::geometry::BakedTexture>),
}

impl SurfaceShader {
    pub fn compile(graph: &Graph) -> Result<SurfaceShader, String> {
        let program = graph.compile()?;
        // The output must be fed by a surface, so a wrong wire says so early.
        let output = &program.steps[program.output];
        if output.kind != ShaderKind::Output {
            return Err(format!(
                "Material's output node is a {}, but it must be an Output",
                output.kind.name()
            ));
        }
        let surface = output
            .inputs
            .first()
            .copied()
            .flatten()
            .ok_or_else(|| "Material's Output node has no surface on its input".to_string())?;
        if program.steps[surface].kind != ShaderKind::Principled {
            return Err(format!(
                "Material's Output is fed by a {}, but it needs a Principled",
                program.steps[surface].kind.name()
            ));
        }
        Ok(SurfaceShader {
            source: Source::Graph(program),
        })
    }

    /// A material that always answers the same, for a stage material that
    /// carries Principled inputs rather than a graph.
    pub fn fixed(shaded: Shaded) -> SurfaceShader {
        SurfaceShader {
            source: Source::Fixed(shaded),
        }
    }

    /// Preview and render the baked UV texture from a UV Bake node.
    pub fn baked(texture: std::sync::Arc<crate::geometry::BakedTexture>) -> SurfaceShader {
        SurfaceShader {
            source: Source::Baked(texture),
        }
    }

    /// Compile a VEX Surface snippet with an optional VEX Displacement
    /// snippet. An empty snippet is plain diffuse; an empty displacement
    /// snippet does not move the surface. The scale is clamped to the hard
    /// limit so a bad snippet cannot blow a mesh apart.
    pub fn compile_vex(
        surface: &str,
        displacement: &str,
        displacement_scale: f32,
    ) -> Result<SurfaceShader, String> {
        let surface = if surface.trim().is_empty() {
            ""
        } else {
            surface
        };
        let surface = if surface.trim().is_empty() {
            None
        } else {
            Some(
                SurfaceProgram::compile(surface, "VEX Surface")
                    .map_err(|error| error.to_string())?,
            )
        };
        let displacement = if displacement.trim().is_empty() {
            None
        } else {
            Some(
                SurfaceProgram::compile(displacement, "VEX Displacement")
                    .map_err(|error| error.to_string())?,
            )
        };
        let displacement_scale = if displacement_scale.is_finite() {
            displacement_scale.clamp(0.0, MAX_DISPLACEMENT_SCALE)
        } else {
            0.0
        };
        Ok(SurfaceShader {
            source: Source::Vex {
                surface,
                displacement,
                displacement_scale,
            },
        })
    }

    pub fn steps(&self) -> usize {
        match &self.source {
            Source::Graph(program) => program.steps(),
            Source::Vex { .. } => 1,
            Source::Fixed(_) => 0,
            Source::Baked(_) => 1,
        }
    }

    pub fn is_vex(&self) -> bool {
        matches!(self.source, Source::Vex { .. })
    }

    pub fn has_displacement(&self) -> bool {
        matches!(
            self.source,
            Source::Vex {
                displacement: Some(_),
                ..
            }
        )
    }

    /// The displaced point for a VEX Displacement snippet. The delta from the
    /// input point is clamped to the material's bounded scale; a runtime error
    /// or a non-finite result leaves the point where it was.
    pub fn displace(&self, input: &SurfaceInput) -> Vec3 {
        let Source::Vex {
            displacement: Some(program),
            displacement_scale,
            ..
        } = &self.source
        else {
            return input.position;
        };
        let scale = if displacement_scale.is_finite() {
            displacement_scale.clamp(0.0, MAX_DISPLACEMENT_SCALE)
        } else {
            0.0
        };
        if scale <= 0.0 {
            return input.position;
        }
        let Ok(sample) = program.run(input) else {
            return input.position;
        };
        let delta = sample.position - input.position;
        if !delta.is_finite() {
            return input.position;
        }
        let length = delta.length();
        if length > scale && length > 1e-8 {
            input.position + delta * (scale / length)
        } else {
            input.position + delta
        }
    }

    /// Evaluate the material at a point.
    pub fn eval(&self, surface: &Surface) -> Shaded {
        self.eval_with_light(surface, Vec3::new(0.45, 0.75, 0.55).normalize())
    }

    /// Evaluate the material at a point with the direction to one light.
    pub fn eval_with_light(&self, surface: &Surface, light: Vec3) -> Shaded {
        match &self.source {
            Source::Fixed(shaded) => Shaded {
                normal: surface.normal,
                ..*shaded
            },
            Source::Baked(texture) => Shaded {
                normal: surface.normal,
                base_color: texture.sample(surface.uv),
                roughness: 0.65,
                metallic: 0.0,
                specular: 0.25,
                emission: Vec3::ZERO,
                opacity: 1.0,
            },
            Source::Graph(program) => {
                let step = &program.steps[program.output];
                let Some(input) = step.inputs.first().copied().flatten() else {
                    return Shaded::default();
                };
                program.surface(input, surface, 0)
            }
            Source::Vex {
                surface: program, ..
            } => {
                let plain = Shaded {
                    normal: surface.normal,
                    ..Shaded::diffuse(Vec3::splat(0.8))
                };
                let Some(program) = program else {
                    return plain;
                };
                let input = SurfaceInput {
                    position: surface.position,
                    normal: surface.normal,
                    uv: surface.uv,
                    uv2: surface.uv2,
                    tangent: surface.tangent,
                    bitangent: surface.bitangent,
                    view: surface.view.normalize_or(Vec3::Y),
                    light: light.normalize_or(Vec3::Y),
                    color: Vec3::splat(0.8),
                };
                let Ok(sample) = program.run(&input) else {
                    return plain;
                };
                let finite_vec = |value: Vec3| {
                    Vec3::new(
                        if value.x.is_finite() { value.x } else { 0.0 },
                        if value.y.is_finite() { value.y } else { 0.0 },
                        if value.z.is_finite() { value.z } else { 0.0 },
                    )
                };
                let refl = if sample.refl.is_finite() {
                    sample.refl.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let rough = if sample.rough.is_finite() {
                    sample.rough.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let alpha = if sample.alpha.is_finite() {
                    sample.alpha.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                Shaded {
                    normal: finite_vec(sample.normal).normalize_or(surface.normal),
                    base_color: finite_vec(sample.color),
                    roughness: rough,
                    metallic: 0.0,
                    specular: refl,
                    emission: finite_vec(sample.emit),
                    opacity: alpha,
                }
            }
        }
    }

    /// The value one node gives at a point, which is how a test reads a Mix or
    /// a Fresnel node on its own.
    pub fn value_at(&self, id: u32, surface: &Surface) -> Option<Value> {
        let Source::Graph(program) = &self.source else {
            return None;
        };
        let index = program.steps.iter().position(|step| step.id == id)?;
        if program.steps[index].kind == ShaderKind::Output {
            return None;
        }
        Some(program.value(index, surface, 0))
    }
}

impl Program {
    /// A node's value at a point.
    fn value(&self, index: usize, surface: &Surface, depth: u32) -> Value {
        if depth > 32 {
            return Value::Float(0.0);
        }
        let step = &self.steps[index];
        let values = &step.values;
        let input = |slot: usize| step.inputs.get(slot).copied().flatten();
        let at = |slot: usize, fallback: Value| match input(slot) {
            Some(source) => self.value(source, surface, depth + 1),
            None => fallback,
        };
        match step.kind {
            ShaderKind::Constant => Value::Vector(color_at(values, 0, Vec3::ONE)),
            ShaderKind::Parameter => match parameter(values, 0, 1.0) as usize {
                0 => Value::Vector(surface.position),
                1 => Value::Vector(surface.normal),
                2 => Value::Vector(surface.view),
                3 => Value::Vector(Vec3::new(surface.uv.x, surface.uv.y, 0.0)),
                _ => Value::Vector(surface.tangent),
            },
            ShaderKind::Dot => {
                let a = at(0, Value::Vector(Vec3::ZERO)).as_vector();
                let b = at(1, Value::Vector(Vec3::ZERO)).as_vector();
                Value::Float(a.dot(b))
            }
            ShaderKind::Cross => {
                let a = at(0, Value::Vector(Vec3::ZERO)).as_vector();
                let b = at(1, Value::Vector(Vec3::ZERO)).as_vector();
                Value::Vector(a.cross(b))
            }
            ShaderKind::Normalize => Value::Vector(
                at(0, Value::Vector(Vec3::Y))
                    .as_vector()
                    .normalize_or(Vec3::Y),
            ),
            ShaderKind::Mix => {
                let a = at(0, Value::Vector(Vec3::ZERO)).as_vector();
                let b = at(1, Value::Vector(Vec3::ONE)).as_vector();
                let t = at(2, Value::Float(parameter(values, 0, 0.5)))
                    .as_float()
                    .clamp(0.0, 1.0);
                Value::Vector(a + (b - a) * t)
            }
            ShaderKind::Multiply => {
                let a = at(0, Value::Vector(Vec3::ONE)).as_vector();
                let b = at(1, Value::Vector(color_at(values, 0, Vec3::ONE))).as_vector();
                Value::Vector(a * b)
            }
            ShaderKind::Add => {
                let a = at(0, Value::Vector(Vec3::ZERO)).as_vector();
                let b = at(1, Value::Vector(color_at(values, 0, Vec3::ZERO))).as_vector();
                Value::Vector(a + b)
            }
            ShaderKind::Pow => {
                let a = at(0, Value::Vector(Vec3::ONE)).as_vector();
                let b = at(1, Value::Vector(color_at(values, 0, Vec3::ONE))).as_vector();
                Value::Vector(Vec3::new(
                    a.x.signum() * a.x.abs().powf(b.x),
                    a.y.signum() * a.y.abs().powf(b.y),
                    a.z.signum() * a.z.abs().powf(b.z),
                ))
            }
            ShaderKind::Noise => {
                let scale = parameter(values, 0, 4.0);
                let seed = parameter(values, 1, 0.0) as i32 as u32;
                let amplitude = parameter(values, 2, 1.0);
                let p = surface.position * scale;
                Value::Float(amplitude * value_noise(seed, p.x, p.y, p.z))
            }
            ShaderKind::Checker => {
                let su = parameter(values, 0, 8.0);
                let sv = parameter(values, 1, 8.0);
                let a = color_at(values, 2, Vec3::ZERO);
                let b = color_at(values, 5, Vec3::ONE);
                let cell = (surface.uv.x * su).floor() + (surface.uv.y * sv).floor();
                Value::Vector(if (cell as i64).rem_euclid(2) == 0 {
                    a
                } else {
                    b
                })
            }
            ShaderKind::UvLookup => {
                let su = parameter(values, 0, 1.0);
                let sv = parameter(values, 1, 1.0);
                let corners = [
                    color_at(values, 2, Vec3::ZERO),
                    color_at(values, 5, Vec3::X),
                    color_at(values, 8, Vec3::Y),
                    color_at(values, 11, Vec3::Z),
                ];
                let u = (surface.uv.x * su).rem_euclid(1.0);
                let v = (surface.uv.y * sv).rem_euclid(1.0);
                let top = corners[0] + (corners[1] - corners[0]) * u;
                let bottom = corners[2] + (corners[3] - corners[2]) * u;
                Value::Vector(top + (bottom - top) * v)
            }
            ShaderKind::Fresnel => {
                let ior = parameter(values, 0, 1.5);
                let cos = surface.normal.dot(surface.view).abs();
                Value::Float(fresnel(cos, ior))
            }
            ShaderKind::NormalMap => {
                let color = at(0, Value::Vector(Vec3::new(0.5, 0.5, 1.0))).as_vector();
                let tangent_space = color * 2.0 - Vec3::ONE;
                let normal = surface.tangent * tangent_space.x
                    + surface.bitangent * tangent_space.y
                    + surface.normal * tangent_space.z;
                Value::Vector(normal.normalize_or(surface.normal))
            }
            ShaderKind::Bump => {
                // The height's own gradient across the surface: the height is
                // read a small step along u and along v, and the difference
                // tilts the normal.
                let Some(height) = input(0) else {
                    return Value::Vector(surface.normal);
                };
                let step = 1e-3;
                let h0 = self.value(height, surface, depth + 1).as_float();
                let hu = self
                    .value(
                        height,
                        &surface.at_uv(surface.uv + Vec2::new(step, 0.0)),
                        depth + 1,
                    )
                    .as_float();
                let hv = self
                    .value(
                        height,
                        &surface.at_uv(surface.uv + Vec2::new(0.0, step)),
                        depth + 1,
                    )
                    .as_float();
                let scale = parameter(values, 0, 1.0);
                let slope_u = (hu - h0) / step * scale;
                let slope_v = (hv - h0) / step * scale;
                let normal =
                    surface.normal - surface.tangent * slope_u - surface.bitangent * slope_v;
                Value::Vector(normal.normalize_or(surface.normal))
            }
            ShaderKind::Principled => Value::Vector(self.surface(index, surface, depth).base_color),
            ShaderKind::Output => Value::Vector(Vec3::ZERO),
        }
    }

    /// A Principled node's answer.
    fn surface(&self, index: usize, surface: &Surface, depth: u32) -> Shaded {
        let step = &self.steps[index];
        let values = &step.values;
        let input = |slot: usize| step.inputs.get(slot).copied().flatten();
        let at = |slot: usize, fallback: Value| match input(slot) {
            Some(source) => self.value(source, surface, depth + 1),
            None => fallback,
        };
        let base_color = at(0, Value::Vector(color_at(values, 0, Vec3::splat(0.8)))).as_vector();
        let roughness = at(1, Value::Float(parameter(values, 3, 0.5))).as_float();
        let metallic = at(2, Value::Float(parameter(values, 4, 0.0))).as_float();
        let specular = at(3, Value::Float(parameter(values, 5, 1.0))).as_float();
        let emission = at(4, Value::Vector(color_at(values, 6, Vec3::ZERO))).as_vector();
        let opacity = at(5, Value::Float(parameter(values, 9, 1.0))).as_float();
        let normal = at(6, Value::Vector(surface.normal)).as_vector();
        Shaded {
            normal: normal.normalize_or(surface.normal),
            base_color,
            roughness: roughness.clamp(0.0, 1.0),
            metallic: metallic.clamp(0.0, 1.0),
            specular: specular.clamp(0.0, 1.0),
            emission,
            opacity: opacity.clamp(0.0, 1.0),
        }
    }
}

/// Value noise on a lattice, hashed from a seed.
fn value_noise(seed: u32, x: f32, y: f32, z: f32) -> f32 {
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let (fx, fy, fz) = (x - x0, y - y0, z - z0);
    let (x0, y0, z0) = (x0 as i32, y0 as i32, z0 as i32);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let sz = fz * fz * (3.0 - 2.0 * fz);
    let corner = |i: i32, j: i32, k: i32| hash_lattice(seed, i, j, k);
    let mut total = 0.0;
    for (i, wi) in [(0, 1.0 - sx), (1, sx)] {
        for (j, wj) in [(0, 1.0 - sy), (1, sy)] {
            for (k, wk) in [(0, 1.0 - sz), (1, sz)] {
                total += corner(x0 + i, y0 + j, z0 + k) * wi * wj * wk;
            }
        }
    }
    total
}

fn hash_lattice(seed: u32, x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(0x8DA6_B343)
        .wrapping_add((y as u32).wrapping_mul(0xD816_3841))
        .wrapping_add((z as u32).wrapping_mul(0xCB1A_B31F))
        .wrapping_add(seed.wrapping_mul(0x9E37_79B9));
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0x00FF_FFFF) as f32 / 16_777_215.0
}

/// A graph of one Principled surface, which is what a stage material with no
/// shading graph means.
pub fn principled_graph(color: Vec3, roughness: f32, metallic: f32, specular: f32) -> Graph {
    Graph {
        nodes: vec![
            ShaderNode {
                id: 1,
                kind: "Constant".to_string(),
                name: "base".to_string(),
                inputs: vec![],
                values: vec![color.x, color.y, color.z],
            },
            ShaderNode {
                id: 2,
                kind: "Principled".to_string(),
                name: "surface".to_string(),
                inputs: vec![Some(1), None, None, None, None, None, None],
                values: vec![
                    color.x, color.y, color.z, roughness, metallic, specular, 0.0, 0.0, 0.0, 1.0,
                ],
            },
            ShaderNode {
                id: 3,
                kind: "Output".to_string(),
                name: "output".to_string(),
                inputs: vec![Some(2)],
                values: vec![],
            },
        ],
        output: Some(3),
    }
}

// ---- the node parameter side --------------------------------------------------

pub const P_GRAPH: usize = 1;
pub const P_TYPE: usize = 2;
pub const P_VEXPRESSION: usize = 3;
pub const P_DISPLACE: usize = 4;
pub const P_DISPLACEMENT: usize = 5;
pub const P_DISPLACEMENT_SCALE: usize = 6;
pub const MAX_DISPLACEMENT_SCALE: f32 = 1.0;
pub const DEFAULT_DISPLACEMENT_SCALE: f32 = 0.25;

/// The VEX Surface snippet a fresh material starts with. It uses `@P`, `@N`,
/// `@uv`, `@I` and the interpreter's `noise`, and sets every output.
pub const DEFAULT_VEX_SURFACE: &str = r#"// Surface colour varies with UV and 3D noise.
float n = noise(@P * 2.2);
float rim = pow(1.0 - clamp(dot(@N, @I), 0.0, 1.0), 2.0);
@Cd = { 0.18 + 0.35 * @uv.x, 0.3 + 0.4 * n, 0.72 - 0.3 * @N.y };
@refl = 0.75;   // specular strength
@rough = 0.2;   // roughness
@emit = { 0.35, 0.12, 0.04 } * rim;
@alpha = 1.0;
"#;

/// The VEX Displacement snippet a fresh material carries. It writes `@P`
/// along `@N`; the material's scale clamps how far it can move a point.
pub const DEFAULT_VEX_DISPLACEMENT: &str = r#"// Push the point along its normal.
float bumps = sin(@P.x * 4.0) * cos(@P.z * 4.0);
@P += @N * 0.12 * bumps;
"#;

/// Compile the graph of a node.
pub fn graph_from_values(values: &Values) -> Graph {
    Graph::parse(&values.string(P_GRAPH)).unwrap_or_default()
}

pub fn store_graph(values: &mut Values, graph: &Graph) {
    if let Some(slot) = values.0.get_mut(P_GRAPH) {
        *slot = crate::nodes::Value::Text(graph.to_text());
    }
}

/// The material a node's parameters hold: a graph, a VEX Surface or a VOP
/// Network compiled to surface VEX, each with optional VEX Displacement. Old
/// nodes have no type slot and stay graphs.
pub fn compile(values: &Values) -> Result<SurfaceShader, String> {
    compile_values(values)
}

pub fn compile_values(values: &Values) -> Result<SurfaceShader, String> {
    let material_type = values.iv(P_TYPE);
    if material_type == 1 || material_type == 2 {
        let scale = if values.len() > P_DISPLACEMENT_SCALE {
            values.f(P_DISPLACEMENT_SCALE)
        } else {
            DEFAULT_DISPLACEMENT_SCALE
        };
        let displacement = if values.iv(P_DISPLACE) == 1 {
            values.string(P_DISPLACEMENT)
        } else {
            ""
        };
        if material_type == 2 {
            // The same VOP graph that a wrangle uses compiles to surface VEX:
            // Output target "Cd" and "rough" write @Cd and @rough.
            let graph = crate::vop::Graph::parse(&values.string(P_GRAPH))
                .unwrap_or_else(|_| crate::vop::Graph::default_graph());
            let program = graph
                .compile_vex(crate::vop::Target::Surface, "")
                .map_err(|error| error.message)?;
            SurfaceShader::compile_vex(program.source(), displacement, scale)
        } else {
            SurfaceShader::compile_vex(values.string(P_VEXPRESSION), displacement, scale)
        }
    } else {
        SurfaceShader::compile(&graph_from_values(values))
    }
}

/// Compile a node's material, falling back to plain diffuse when anything is
/// wrong. The error is returned once so the material pane can show it; a VEX
/// compile error never runs.
pub fn compile_material(values: &Values) -> (SurfaceShader, Option<String>) {
    let texture_error = if values.iv(P_TYPE) == 2 {
        crate::vop::Graph::parse(&values.string(P_GRAPH))
            .ok()
            .and_then(|graph| graph.texture_problems().into_iter().next())
    } else {
        None
    };
    match compile_values(values) {
        Ok(material) => (material, texture_error),
        Err(error) => (
            SurfaceShader::fixed(Shaded::diffuse(Vec3::splat(0.8))),
            Some(error),
        ),
    }
}

/// A cache key for the full material parameter list, so the preview and scene
/// rebuild when the snippet, type, displacement or graph changes.
pub fn material_key(values: &Values) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for value in &values.0 {
        match value {
            crate::nodes::Value::Float(value) => {
                0u8.hash(&mut hasher);
                value.to_bits().hash(&mut hasher);
            }
            crate::nodes::Value::Int(value) => {
                1u8.hash(&mut hasher);
                value.hash(&mut hasher);
            }
            crate::nodes::Value::Bool(value) => {
                2u8.hash(&mut hasher);
                value.hash(&mut hasher);
            }
            crate::nodes::Value::Vec3(value) | crate::nodes::Value::Color(value) => {
                3u8.hash(&mut hasher);
                value.x.to_bits().hash(&mut hasher);
                value.y.to_bits().hash(&mut hasher);
                value.z.to_bits().hash(&mut hasher);
            }
            crate::nodes::Value::Enum(value) => {
                4u8.hash(&mut hasher);
                value.hash(&mut hasher);
            }
            crate::nodes::Value::Text(value) => {
                5u8.hash(&mut hasher);
                value.hash(&mut hasher);
            }
            crate::nodes::Value::Ramp(stops) => {
                6u8.hash(&mut hasher);
                for (position, value) in stops {
                    position.to_bits().hash(&mut hasher);
                    value.to_bits().hash(&mut hasher);
                }
            }
        }
    }
    hasher.finish()
}

/// Two lights shared by the material preview, the scene view and headless
/// VEX material renders so the same material gives the same picture.
pub fn preview_lights() -> [Light; 2] {
    [
        Light::new(Vec3::new(0.45, 0.75, 0.55).normalize(), Vec3::ONE, 1.1),
        Light::new(Vec3::new(-0.6, 0.2, 0.2).normalize(), Vec3::ONE, 0.35),
    ]
}

/// The standard preview camera for a unit sphere at the origin.
pub fn preview_camera() -> crate::matrender::Camera {
    crate::matrender::Camera {
        eye: Vec3::new(0.0, 0.0, 3.4),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_y: 40f32.to_radians(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vex_surface_reads_inputs_and_sets_outputs() {
        let source = r#"
@Cd = @P * 0.05 + @N * 0.1 + @uv * 0.2 + @I * 0.3 + @L * 0.4;
@refl = 0.7;
@rough = 0.25;
@emit = { 0.1, 0.2, 0.3 };
@alpha = 0.6;
"#;
        let material = SurfaceShader::compile_vex(source, "", 0.25).expect("compile");
        let surface = Surface::facing(
            Vec3::new(0.3, 0.5, -0.2),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.2, 0.3, 0.9),
            Vec2::new(0.25, 0.75),
        );
        let light = Vec3::new(0.0, 0.0, 1.0);
        let shaded = material.eval_with_light(&surface, light);
        let expected = surface.position * 0.05
            + surface.normal * 0.1
            + Vec3::new(surface.uv.x, surface.uv.y, 0.0) * 0.2
            + surface.view * 0.3
            + light * 0.4;
        assert!((shaded.base_color - expected).length() < 1e-4);
        assert!((shaded.specular - 0.7).abs() < 1e-5);
        assert!((shaded.roughness - 0.25).abs() < 1e-5);
        assert!((shaded.emission - Vec3::new(0.1, 0.2, 0.3)).length() < 1e-5);
        assert!((shaded.opacity - 0.6).abs() < 1e-5);
        assert_eq!(shaded.metallic, 0.0);
        assert_eq!(shaded.normal, surface.normal);

        // @L is the light direction passed to the shading call.
        let light_material =
            SurfaceShader::compile_vex("@Cd = @L * 0.5;", "", 0.25).expect("compile");
        let from_z = light_material.eval_with_light(&surface, Vec3::Z);
        assert!((from_z.base_color - Vec3::new(0.0, 0.0, 0.5)).length() < 1e-5);
        let from_x = light_material.eval_with_light(&surface, Vec3::X);
        assert!((from_x.base_color - Vec3::new(0.5, 0.0, 0.0)).length() < 1e-5);
    }

    #[test]
    fn vex_surface_that_sets_nothing_is_plain_diffuse() {
        let surface = Surface::facing(
            Vec3::new(0.2, 0.1, 0.4),
            Vec3::Y,
            Vec3::Z,
            Vec2::new(0.5, 0.5),
        );
        for source in ["", "float unused = 2.0 + 3.0;"] {
            let material = SurfaceShader::compile_vex(source, "", 0.25).expect("compile");
            let shaded = material.eval(&surface);
            let plain = Shaded::diffuse(Vec3::splat(0.8));
            assert_eq!(shaded.base_color, plain.base_color);
            assert_eq!(shaded.specular, 0.0);
            assert_eq!(shaded.roughness, 1.0);
            assert_eq!(shaded.metallic, 0.0);
            assert_eq!(shaded.emission, Vec3::ZERO);
            assert_eq!(shaded.opacity, 1.0);
            assert_eq!(shaded.normal, surface.normal);
        }
    }

    #[test]
    fn vex_surface_has_noise_math_and_clamps_outputs() {
        let source = r#"
float n = noise(@P * 3.0);
@Cd = { n, sin(@P.x * 5.0) * 0.5 + 0.5, pow(clamp(@uv.x, 0.0, 1.0), 2.0) };
@refl = 5.0;
@rough = -2.0;
@emit = @Cd * 0.25;
@alpha = 4.0;
"#;
        let material = SurfaceShader::compile_vex(source, "", 0.25).expect("compile");
        let a = Surface::facing(
            Vec3::new(0.1, 0.2, 0.3),
            Vec3::Y,
            Vec3::Z,
            Vec2::new(0.4, 0.5),
        );
        let b = Surface::facing(
            Vec3::new(1.7, -0.4, 0.8),
            Vec3::Y,
            Vec3::Z,
            Vec2::new(0.8, 0.2),
        );
        let first = material.eval(&a);
        let second = material.eval(&b);
        assert!(first.base_color.is_finite());
        assert!(first.emission.is_finite());
        assert!((first.base_color - second.base_color).length() > 1e-4);
        assert!((first.base_color.z - 0.16).abs() < 1e-5);
        assert_eq!(first.specular, 1.0);
        assert_eq!(first.roughness, 0.0);
        assert_eq!(first.opacity, 1.0);
    }

    #[test]
    fn vop_network_material_sets_colour_and_roughness() {
        use crate::nodes::{NodeKind, Value};
        use crate::vop::{Graph, VopNode};
        let make =
            |id: u32, kind: &str, inputs: Vec<Option<u32>>, values: Vec<f32>, text: Vec<&str>| {
                VopNode {
                    id,
                    kind: kind.to_string(),
                    inputs,
                    values,
                    text: text.into_iter().map(str::to_string).collect(),
                    pos: [0.0, 0.0],
                    name: String::new(),
                    subnet: None,
                }
            };
        let graph = Graph {
            nodes: vec![
                make(1, "Global", vec![], vec![1.0], vec!["N"]),
                make(2, "Output", vec![Some(1)], vec![], vec!["Cd"]),
                make(3, "Float Parameter", vec![], vec![0.35], vec![]),
                make(4, "Output", vec![Some(3)], vec![], vec!["rough"]),
            ],
            outputs: vec![],
        };
        let mut values = crate::nodes::defaults(NodeKind::MatNetwork);
        values.0[P_TYPE] = Value::Enum(2);
        values.0[P_GRAPH] = Value::Text(graph.to_text());
        let material = compile_values(&values).expect("VOP material compiles");
        let surface = Surface::facing(Vec3::ZERO, Vec3::Y, Vec3::Z, Vec2::new(0.5, 0.5));
        let shaded = material.eval(&surface);
        assert!((shaded.base_color - Vec3::Y).length() < 1e-5);
        assert!((shaded.roughness - 0.35).abs() < 1e-5);
        assert_eq!(shaded.specular, 0.0);
    }

    #[test]
    fn vex_compile_error_falls_back_to_plain_diffuse_and_reports_once() {
        use crate::nodes::{NodeKind, Value};
        let mut values = crate::nodes::defaults(NodeKind::MatNetwork);
        values.0[P_TYPE] = Value::Enum(1);
        values.0[P_VEXPRESSION] = Value::Text("this is not valid vex !!!".to_string());
        let error = compile_values(&values).expect_err("bad snippet must not compile");
        assert!(error.contains("line"), "{error}");
        let (material, reported) = compile_material(&values);
        assert_eq!(reported.as_deref(), Some(error.as_str()));
        let surface = Surface::facing(Vec3::ZERO, Vec3::Y, Vec3::Z, Vec2::ZERO);
        let shaded = material.eval(&surface);
        let plain = Shaded::diffuse(Vec3::splat(0.8));
        assert_eq!(shaded.base_color, plain.base_color);
        assert_eq!(shaded.specular, 0.0);
        assert_eq!(shaded.roughness, 1.0);
        // A valid snippet reports no error.
        values.0[P_VEXPRESSION] = Value::Text("@Cd = { 1.0, 0.0, 0.0 };".to_string());
        let (material, reported) = compile_material(&values);
        assert!(reported.is_none());
        assert_eq!(material.eval(&surface).base_color, Vec3::X);
    }

    #[test]
    fn vex_displacement_clamps_delta_and_scale() {
        let huge = SurfaceShader::compile_vex("", "@P += @N * 100.0;", 5.0).expect("compile");
        let input = SurfaceInput {
            position: Vec3::new(1.0, 2.0, 3.0),
            normal: Vec3::Y,
            ..SurfaceInput::default()
        };
        let moved = huge.displace(&input);
        assert!((moved - input.position).length() <= MAX_DISPLACEMENT_SCALE + 1e-5);
        assert!((moved - input.position).length() > MAX_DISPLACEMENT_SCALE - 1e-4);
        let capped = SurfaceShader::compile_vex("", "@P += @N * 100.0;", 0.25).expect("compile");
        assert!((capped.displace(&input) - (input.position + Vec3::Y * 0.25)).length() < 1e-5);
        let zero = SurfaceShader::compile_vex("", "@P += @N * 100.0;", 0.0).expect("compile");
        assert_eq!(zero.displace(&input), input.position);
        // A snippet that does not write @P leaves the point alone.
        let quiet = SurfaceShader::compile_vex("", "float x = 1.0;", 0.5).expect("compile");
        assert_eq!(quiet.displace(&input), input.position);
        // A runtime error leaves the point alone too.
        let broken = SurfaceShader::compile_vex("", "@P += @N * v@;", 0.5);
        assert!(broken.is_err());
        let empty = SurfaceShader::compile_vex("", "", 0.5).expect("compile");
        assert!(!empty.has_displacement());
        assert!(capped.has_displacement());
        assert_eq!(
            huge.eval(&Surface::facing(Vec3::ZERO, Vec3::Y, Vec3::Z, Vec2::ZERO))
                .base_color,
            Vec3::splat(0.8)
        );
    }

    fn graph(nodes: Vec<ShaderNode>, output: u32) -> Graph {
        Graph {
            nodes,
            output: Some(output),
        }
    }

    fn node(id: u32, kind: ShaderKind, inputs: Vec<Option<u32>>, values: Vec<f32>) -> ShaderNode {
        ShaderNode {
            id,
            kind: kind.name().to_string(),
            name: String::new(),
            inputs,
            values: if values.is_empty() {
                kind.defaults()
            } else {
                values
            },
        }
    }

    /// A material whose Principled node takes one base colour.
    fn colour_material(color: Vec3, roughness: f32, metallic: f32, specular: f32) -> SurfaceShader {
        let mut principled = node(
            2,
            ShaderKind::Principled,
            vec![Some(1), None, None, None, None, None, None],
            vec![],
        );
        principled.values = vec![
            color.x, color.y, color.z, roughness, metallic, specular, 0.0, 0.0, 0.0, 1.0,
        ];
        SurfaceShader::compile(&graph(
            vec![
                node(
                    1,
                    ShaderKind::Constant,
                    vec![],
                    vec![color.x, color.y, color.z],
                ),
                principled,
                node(3, ShaderKind::Output, vec![Some(2)], vec![]),
            ],
            3,
        ))
        .expect("the material compiles")
    }

    fn facing() -> Surface {
        Surface::facing(Vec3::ZERO, Vec3::Y, Vec3::Y, Vec2::new(0.5, 0.5))
    }

    #[test]
    fn a_diffuse_surface_lit_head_on_gives_the_expected_value() {
        let material = colour_material(Vec3::splat(0.5), 1.0, 0.0, 0.0);
        let surface = facing();
        let shaded = material.eval(&surface);
        let light = Light::white(Vec3::Y, 1.0);
        let color = shade(&shaded, &surface, &[light], Vec3::ZERO);
        assert!(
            (color - Vec3::splat(0.5)).abs().max_element() < 1e-6,
            "{color:?}"
        );
        // A white surface returns exactly the light's intensity.
        let white = colour_material(Vec3::ONE, 1.0, 0.0, 0.0);
        let lit = shade(&white.eval(&surface), &surface, &[light], Vec3::ZERO);
        assert!((lit.x - 1.0).abs() < 1e-6, "{lit:?}");
    }

    #[test]
    fn lambert_falls_off_with_the_cosine() {
        let material = colour_material(Vec3::ONE, 1.0, 0.0, 0.0);
        let surface = facing();
        let head_on = shade(
            &material.eval(&surface),
            &surface,
            &[Light::white(Vec3::Y, 1.0)],
            Vec3::ZERO,
        );
        // Sixty degrees off the normal is exactly half of head on.
        let sixty = Vec3::new(60f32.to_radians().sin(), 60f32.to_radians().cos(), 0.0);
        let off = shade(
            &material.eval(&surface),
            &surface,
            &[Light::white(sixty, 1.0)],
            Vec3::ZERO,
        );
        // A white surface under a unit light gives one, and the light sixty
        // degrees off gives exactly half. The tolerance is 1e-4 because the f32
        // sine and cosine of sixty degrees are a hair off unit length.
        assert!((head_on.x - 1.0).abs() < 1e-6, "{head_on:?}");
        assert!((off.x - 0.5).abs() < 1e-4, "{off:?}");
        assert!((off.x / head_on.x - 0.5).abs() < 1e-4);
    }

    #[test]
    fn fresnel_gives_the_two_ends() {
        let f0 = 0.04;
        assert!((fresnel(1.0, 1.5) - f0).abs() < 1e-6);
        // At 89 degrees the cosine is 0.017452 and Schlick gives
        // 0.04 + 0.96 * (1 - 0.017452)^5.
        let cos = 89f32.to_radians().cos();
        let wanted = f0 + (1.0 - f0) * (1.0 - cos).powi(5);
        assert!((fresnel(cos, 1.5) - wanted).abs() < 1e-6);
        assert!(wanted > 0.9, "{wanted}");
        // The Fresnel node reads the surface the same way.
        let shader = SurfaceShader::compile(&graph(
            vec![
                node(1, ShaderKind::Fresnel, vec![], vec![1.5]),
                node(
                    2,
                    ShaderKind::Principled,
                    vec![None, None, None, None, None, None, None],
                    vec![],
                ),
                node(3, ShaderKind::Output, vec![Some(2)], vec![]),
            ],
            3,
        ))
        .expect("compiles");
        let value = shader.value_at(1, &facing()).expect("a fresnel value");
        assert!((value.as_float() - f0).abs() < 1e-6);
    }

    #[test]
    fn a_metallic_highlight_is_sharp_then_broad() {
        let n = Vec3::Y;
        let v = Vec3::Y;
        let f0 = Vec3::splat(0.9);
        let peak = |roughness: f32| specular(n, v, n, f0, roughness) * (4.0 * std::f32::consts::PI);
        let off = |roughness: f32, degrees: f32| {
            let angle = degrees.to_radians();
            specular(
                n,
                v,
                Vec3::new(angle.sin(), angle.cos(), 0.0),
                f0,
                roughness,
            ) * (4.0 * std::f32::consts::PI)
        };
        // A tight roughness keeps the highlight in the mirror direction.
        let sharp = off(0.02, 15.0).x / peak(0.02).x.max(1e-9);
        // A rough surface spreads it.
        let broad = off(1.0, 15.0).x / peak(1.0).x.max(1e-9);
        assert!(sharp < 0.01, "the sharp lobe leaks: {sharp}");
        assert!(broad > 0.1, "the broad lobe is too narrow: {broad}");
        assert!(
            peak(0.02).x > peak(1.0).x * 10.0,
            "the sharp peak is not taller"
        );
    }

    #[test]
    fn a_mix_gives_both_ends_and_the_middle() {
        let shader = SurfaceShader::compile(&graph(
            vec![
                node(1, ShaderKind::Constant, vec![], vec![0.0, 0.0, 0.0]),
                node(2, ShaderKind::Constant, vec![], vec![1.0, 0.5, 0.25]),
                node(3, ShaderKind::Mix, vec![Some(1), Some(2), None], vec![0.5]),
                node(
                    4,
                    ShaderKind::Principled,
                    vec![Some(3), None, None, None, None, None, None],
                    vec![],
                ),
                node(5, ShaderKind::Output, vec![Some(4)], vec![]),
            ],
            5,
        ))
        .expect("compiles");
        let surface = facing();
        // The T value comes from the node's own value when the wire is empty.
        let middle = shader
            .value_at(3, &surface)
            .expect("a mix value")
            .as_vector();
        assert!((middle - Vec3::new(0.5, 0.25, 0.125)).abs().max_element() < 1e-6);
        // The two ends, by wiring T to a constant.
        for (t, wanted) in [
            (0.0f32, Vec3::new(0.0, 0.0, 0.0)),
            (1.0f32, Vec3::new(1.0, 0.5, 0.25)),
        ] {
            let shader = SurfaceShader::compile(&graph(
                vec![
                    node(1, ShaderKind::Constant, vec![], vec![0.0, 0.0, 0.0]),
                    node(2, ShaderKind::Constant, vec![], vec![1.0, 0.5, 0.25]),
                    node(3, ShaderKind::Constant, vec![], vec![t, t, t]),
                    node(4, ShaderKind::Mix, vec![Some(1), Some(2), Some(3)], vec![]),
                    node(
                        5,
                        ShaderKind::Principled,
                        vec![Some(4), None, None, None, None, None, None],
                        vec![],
                    ),
                    node(6, ShaderKind::Output, vec![Some(5)], vec![]),
                ],
                6,
            ))
            .expect("compiles");
            let value = shader
                .value_at(4, &surface)
                .expect("a mix value")
                .as_vector();
            assert!(
                (value - wanted).abs().max_element() < 1e-6,
                "t {t}: {value:?}"
            );
        }
    }

    #[test]
    fn a_checker_gives_the_two_colours_at_two_uvs() {
        let shader = SurfaceShader::compile(&graph(
            vec![
                node(
                    1,
                    ShaderKind::Checker,
                    vec![],
                    vec![8.0, 8.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                ),
                node(
                    2,
                    ShaderKind::Principled,
                    vec![Some(1), None, None, None, None, None, None],
                    vec![],
                ),
                node(3, ShaderKind::Output, vec![Some(2)], vec![]),
            ],
            3,
        ))
        .expect("compiles");
        // Cell 0,0 is the first colour; one cell right is the second.
        let first = shader.value_at(1, &facing()).expect("a colour");
        let second = shader
            .value_at(
                1,
                &Surface::facing(Vec3::ZERO, Vec3::Y, Vec3::Y, Vec2::new(0.2, 0.05)),
            )
            .expect("a colour");
        assert!((first.as_vector() - Vec3::ZERO).abs().max_element() < 1e-6);
        assert!((second.as_vector() - Vec3::ONE).abs().max_element() < 1e-6);
        // The same two colours land on the surface's base colour.
        let a = shader.eval(&facing()).base_color;
        let b = shader
            .eval(&Surface::facing(
                Vec3::ZERO,
                Vec3::Y,
                Vec3::Y,
                Vec2::new(0.2, 0.05),
            ))
            .base_color;
        assert!((a - Vec3::ZERO).abs().max_element() < 1e-6);
        assert!((b - Vec3::ONE).abs().max_element() < 1e-6);
    }

    #[test]
    fn a_bump_tilts_the_normal_from_the_height_gradient() {
        // Height is u, so the slope along u is one and the normal tilts 45
        // degrees towards the tangent.
        let shader = SurfaceShader::compile(&graph(
            vec![
                node(1, ShaderKind::Parameter, vec![], vec![3.0]),
                node(2, ShaderKind::Constant, vec![], vec![1.0, 0.0, 0.0]),
                node(3, ShaderKind::Dot, vec![Some(1), Some(2)], vec![]),
                node(4, ShaderKind::Bump, vec![Some(3)], vec![1.0]),
                node(
                    5,
                    ShaderKind::Principled,
                    vec![None, None, None, None, None, None, Some(4)],
                    vec![],
                ),
                node(6, ShaderKind::Output, vec![Some(5)], vec![]),
            ],
            6,
        ))
        .expect("compiles");
        let surface = Surface::facing(Vec3::ZERO, Vec3::Y, Vec3::Y, Vec2::ZERO);
        let shaded = shader.eval(&surface);
        let expected = (surface.normal - surface.tangent).normalize();
        assert!(
            (shaded.normal - expected).abs().max_element() < 1e-4,
            "{:?} is not {:?}",
            shaded.normal,
            expected
        );
        assert!(
            (shaded.normal.dot(surface.tangent) + std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4
        );
    }

    #[test]
    fn a_normal_map_turns_a_tangent_normal_into_a_world_one() {
        // A flat tangent space normal (0.5, 0.5, 1) is the surface normal.
        let shader = SurfaceShader::compile(&graph(
            vec![
                node(1, ShaderKind::Constant, vec![], vec![0.5, 0.5, 1.0]),
                node(2, ShaderKind::NormalMap, vec![Some(1)], vec![]),
                node(
                    3,
                    ShaderKind::Principled,
                    vec![None, None, None, None, None, None, Some(2)],
                    vec![],
                ),
                node(4, ShaderKind::Output, vec![Some(3)], vec![]),
            ],
            4,
        ))
        .expect("compiles");
        let surface = Surface::facing(Vec3::ZERO, Vec3::Y, Vec3::Y, Vec2::ZERO);
        assert!(
            (shader.eval(&surface).normal - surface.normal)
                .abs()
                .max_element()
                < 1e-6
        );
        // A normal that points along +u in tangent space becomes the tangent.
        let shader = SurfaceShader::compile(&graph(
            vec![
                node(1, ShaderKind::Constant, vec![], vec![1.0, 0.5, 0.5]),
                node(2, ShaderKind::NormalMap, vec![Some(1)], vec![]),
                node(
                    3,
                    ShaderKind::Principled,
                    vec![None, None, None, None, None, None, Some(2)],
                    vec![],
                ),
                node(4, ShaderKind::Output, vec![Some(3)], vec![]),
            ],
            4,
        ))
        .expect("compiles");
        assert!(
            (shader.eval(&surface).normal - surface.tangent)
                .abs()
                .max_element()
                < 1e-5
        );
    }

    #[test]
    fn a_uv_lookup_reads_its_four_corners() {
        let values = vec![
            1.0, 1.0, // scale
            1.0, 0.0, 0.0, // 00
            0.0, 1.0, 0.0, // 10
            0.0, 0.0, 1.0, // 01
            1.0, 1.0, 1.0, // 11
        ];
        let shader = SurfaceShader::compile(&graph(
            vec![
                node(1, ShaderKind::UvLookup, vec![], values),
                node(
                    2,
                    ShaderKind::Principled,
                    vec![Some(1), None, None, None, None, None, None],
                    vec![],
                ),
                node(3, ShaderKind::Output, vec![Some(2)], vec![]),
            ],
            3,
        ))
        .expect("compiles");
        let corner = |u: f32, v: f32| {
            shader
                .value_at(
                    1,
                    &Surface::facing(Vec3::ZERO, Vec3::Y, Vec3::Y, Vec2::new(u, v)),
                )
                .expect("a colour")
                .as_vector()
        };
        // The lookup tiles: a uv of exactly one wraps to zero, so the corners
        // are read inside the tile.
        assert!((corner(0.0, 0.0) - Vec3::X).abs().max_element() < 1e-6);
        assert!((corner(1.0, 0.0) - Vec3::X).abs().max_element() < 1e-6);
        // Halfway along an edge is halfway between its two corners.
        assert!(
            (corner(0.5, 0.0) - Vec3::new(0.5, 0.5, 0.0))
                .abs()
                .max_element()
                < 1e-6
        );
        assert!(
            (corner(0.0, 0.5) - Vec3::new(0.5, 0.0, 0.5))
                .abs()
                .max_element()
                < 1e-6
        );
        // The middle is the average of the four.
        let middle = corner(0.5, 0.5);
        assert!((middle - Vec3::new(0.5, 0.5, 0.5)).abs().max_element() < 1e-6);
        // A general point is the bilinear blend of the four corners.
        let point = corner(0.25, 0.75);
        assert!(
            (point - Vec3::new(0.375, 0.25, 0.75)).abs().max_element() < 1e-6,
            "{point:?}"
        );
    }

    #[test]
    fn the_vector_nodes_do_the_maths() {
        let shader = SurfaceShader::compile(&graph(
            vec![
                node(1, ShaderKind::Constant, vec![], vec![1.0, 2.0, 3.0]),
                node(2, ShaderKind::Constant, vec![], vec![4.0, 5.0, 6.0]),
                node(3, ShaderKind::Dot, vec![Some(1), Some(2)], vec![]),
                node(4, ShaderKind::Cross, vec![Some(1), Some(2)], vec![]),
                node(5, ShaderKind::Add, vec![Some(1), Some(2)], vec![]),
                node(6, ShaderKind::Multiply, vec![Some(1), Some(2)], vec![]),
                node(7, ShaderKind::Pow, vec![Some(1), Some(2)], vec![]),
                node(8, ShaderKind::Normalize, vec![Some(1)], vec![]),
                node(
                    9,
                    ShaderKind::Principled,
                    vec![None, None, None, None, None, None, None],
                    vec![],
                ),
                node(10, ShaderKind::Output, vec![Some(9)], vec![]),
            ],
            10,
        ))
        .expect("compiles");
        let surface = facing();
        // 1*4 + 2*5 + 3*6 = 32.
        assert!((shader.value_at(3, &surface).unwrap().as_float() - 32.0).abs() < 1e-5);
        // (1,2,3) x (4,5,6) = (-3, 6, -3).
        let cross = shader.value_at(4, &surface).unwrap().as_vector();
        assert!((cross - Vec3::new(-3.0, 6.0, -3.0)).abs().max_element() < 1e-5);
        assert!(
            (shader.value_at(5, &surface).unwrap().as_vector() - Vec3::new(5.0, 7.0, 9.0))
                .abs()
                .max_element()
                < 1e-5
        );
        assert!(
            (shader.value_at(6, &surface).unwrap().as_vector() - Vec3::new(4.0, 10.0, 18.0))
                .abs()
                .max_element()
                < 1e-5
        );
        // 1^4, 2^5, 3^6.
        assert!(
            (shader.value_at(7, &surface).unwrap().as_vector() - Vec3::new(1.0, 32.0, 729.0))
                .abs()
                .max_element()
                < 1e-3
        );
        let unit = shader.value_at(8, &surface).unwrap().as_vector();
        assert!((unit.length() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_loop_and_a_bad_output_are_reported() {
        let error = SurfaceShader::compile(&graph(
            vec![
                node(1, ShaderKind::Normalize, vec![Some(2)], vec![]),
                node(2, ShaderKind::Normalize, vec![Some(1)], vec![]),
                node(3, ShaderKind::Output, vec![Some(2)], vec![]),
            ],
            3,
        ))
        .err()
        .expect("a loop must not compile");
        assert!(error.contains("loop"), "{error}");

        let error = SurfaceShader::compile(&graph(
            vec![
                node(1, ShaderKind::Constant, vec![], vec![]),
                node(2, ShaderKind::Output, vec![Some(1)], vec![]),
            ],
            2,
        ))
        .err()
        .expect("an Output on a Constant must not compile");
        assert!(error.contains("Principled"), "{error}");

        let mut broken = node(1, ShaderKind::Constant, vec![], vec![]);
        broken.kind = "Wrangle".to_string();
        let error = Graph::parse(&graph(vec![broken], 1).to_text())
            .err()
            .expect("an unknown node must not parse");
        assert!(error.contains("Wrangle"), "{error}");
    }

    #[test]
    fn a_noise_node_is_deterministic_and_inside_its_amplitude() {
        let material = SurfaceShader::compile(&graph(
            vec![
                node(1, ShaderKind::Noise, vec![], vec![4.0, 7.0, 0.5]),
                node(
                    2,
                    ShaderKind::Principled,
                    vec![Some(1), None, None, None, None, None, None],
                    vec![],
                ),
                node(3, ShaderKind::Output, vec![Some(2)], vec![]),
            ],
            3,
        ))
        .expect("compiles");
        let mut previous = None;
        for step in 0..8 {
            let surface =
                Surface::facing(Vec3::splat(step as f32 * 0.3), Vec3::Y, Vec3::Y, Vec2::ZERO);
            let value = material.eval(&surface).base_color.x;
            assert!((0.0..=0.5).contains(&value), "noise {value} is outside");
            if let Some(previous) = previous {
                let previous: f32 = previous;
                assert!((value - previous).abs() < 0.5, "noise jumped");
            }
            previous = Some(value);
            assert_eq!(value, material.eval(&surface).base_color.x);
        }
    }
}
