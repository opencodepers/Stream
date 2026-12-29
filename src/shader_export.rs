//! MaterialX export and the material summary used by glTF/GLB export.
//!
//! The MaterialX writer is pure text XML: every node kind the shader graph
//! uses is written with its inputs, image references become `<image>` nodes
//! with wrap/tiling/offset, the Principled or Output surface becomes a
//! `<standard_surface>` under a `<surfacematerial>`, and the root `<output>`
//! names it. `parse_mtlx` reads the document back into nodes and connections so
//! tests (and round-trip checks) can validate it.

use glam::{Vec2, Vec3};
use std::collections::{BTreeMap, BTreeSet};

use crate::nodes::Values;
use crate::shader::{self, ShaderKind};
use crate::texture::WrapMode;
use crate::vop::{self, VopKind};

#[derive(Clone, Debug, PartialEq)]
pub struct TextureChoice {
    pub reference: String,
    pub tiling: Vec2,
    pub offset: Vec2,
    pub uv_set: u32,
    pub wrap: WrapMode,
    pub normal: bool,
    pub strength: f32,
}

impl TextureChoice {
    pub fn from_vop(node: &vop::VopNode) -> TextureChoice {
        let value = |slot: usize, fallback: f32| node.values.get(slot).copied().unwrap_or(fallback);
        TextureChoice {
            reference: node.text_field(0).trim().to_string(),
            tiling: Vec2::new(value(0, 1.0), value(1, 1.0)),
            offset: Vec2::new(value(2, 0.0), value(3, 0.0)),
            uv_set: if value(4, 0.0) > 0.5 { 1 } else { 0 },
            wrap: WrapMode::from_u8(value(5, 0.0).clamp(0.0, 2.0) as u8),
            normal: value(6, 0.0) > 0.5,
            strength: value(7, 1.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportMaterial {
    pub base_color: Vec3,
    pub roughness: f32,
    pub metallic: f32,
    pub base: Option<TextureChoice>,
    pub normal: Option<TextureChoice>,
}

impl ExportMaterial {
    pub fn new() -> ExportMaterial {
        ExportMaterial {
            base_color: Vec3::splat(0.8),
            roughness: 0.5,
            metallic: 0.0,
            base: None,
            normal: None,
        }
    }
}

/// Load texture pixels and convert an exported material to the glTF summary.
/// A missing or unreadable texture is a clear export error.
pub fn gltf_material(
    material: &ExportMaterial,
) -> Result<crate::geometry_types::GltfMaterial, String> {
    let convert = |choice: &TextureChoice| -> Result<crate::geometry_types::GltfTexture, String> {
        let texture = crate::texture::Texture::load_reference(&choice.reference)
            .map_err(|error| format!("glTF export: {error}"))?;
        Ok(crate::geometry_types::GltfTexture {
            png: texture.png_bytes(),
            uri: None,
            tiling: choice.tiling,
            offset: choice.offset,
            uv_set: choice.uv_set,
            wrap: choice.wrap as u8,
            strength: choice.strength,
        })
    };
    Ok(crate::geometry_types::GltfMaterial {
        base_color: material.base_color,
        roughness: material.roughness,
        metallic: material.metallic,
        base: material.base.as_ref().map(convert).transpose()?,
        normal: material.normal.as_ref().map(convert).transpose()?,
        tiles: Vec::new(),
    })
}

fn reachable(graph: &vop::Graph, from: u32) -> BTreeSet<u32> {
    let mut seen = BTreeSet::new();
    let mut stack = vec![from];
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(node) = graph.node(id) {
            stack.extend(node.inputs.iter().flatten().copied());
        }
    }
    seen
}

fn output_source(graph: &vop::Graph, target: &str) -> Option<u32> {
    graph.nodes.iter().find_map(|node| {
        if node.kind_of() == Some(VopKind::Output)
            && node.text_field(0).trim().eq_ignore_ascii_case(target)
        {
            node.input(0)
        } else {
            None
        }
    })
}

fn first_texture(graph: &vop::Graph, from: u32, normal: bool) -> Option<TextureChoice> {
    let mut best: Option<(usize, TextureChoice)> = None;
    for id in reachable(graph, from) {
        let Some(node) = graph.node(id) else {
            continue;
        };
        if node.kind_of() == Some(VopKind::Texture) {
            let choice = TextureChoice::from_vop(node);
            if choice.normal == normal {
                let distance = graph.node(from).map(|_| 0usize).unwrap_or(0);
                let _ = distance;
                if best.is_none() {
                    best = Some((id as usize, choice));
                }
            }
        }
    }
    best.map(|(_, choice)| choice)
}

fn constant_value(graph: &vop::Graph, from: u32) -> Option<Vec3> {
    for id in reachable(graph, from) {
        let node = graph.node(id)?;
        if node.kind_of() == Some(VopKind::Constant) {
            let mode = node.values.first().copied().unwrap_or(0.0) as i32;
            if mode == 0 {
                return Some(Vec3::splat(node.values.get(1).copied().unwrap_or(0.8)));
            }
            return Some(Vec3::new(
                node.values.get(1).copied().unwrap_or(0.8),
                node.values.get(2).copied().unwrap_or(0.8),
                node.values.get(3).copied().unwrap_or(0.8),
            ));
        }
    }
    None
}

/// Build the material summary from a MatNetwork parameter list.
pub fn material_from_values(values: &Values) -> ExportMaterial {
    let mut material = ExportMaterial::new();
    if values.iv(shader::P_TYPE) == 2 {
        let Ok(graph) = vop::Graph::parse(&values.string(shader::P_GRAPH)) else {
            return material;
        };
        if let Some(source) = output_source(&graph, "Cd") {
            if let Some(texture) = first_texture(&graph, source, false) {
                material.base = Some(texture);
            }
            if let Some(color) = constant_value(&graph, source) {
                material.base_color = color;
            } else if material.base.is_some() {
                material.base_color = Vec3::ONE;
            }
        }
        if let Some(source) = output_source(&graph, "N") {
            material.normal = first_texture(&graph, source, true);
        }
        if material.normal.is_none() {
            material.normal = graph.nodes.iter().find_map(|node| {
                if node.kind_of() == Some(VopKind::Texture) {
                    let choice = TextureChoice::from_vop(node);
                    choice.normal.then_some(choice)
                } else {
                    None
                }
            });
        }
        if let Some(source) = output_source(&graph, "rough") {
            for id in reachable(&graph, source) {
                if let Some(node) = graph.node(id)
                    && node.kind_of() == Some(VopKind::FloatParameter)
                {
                    material.roughness =
                        node.values.first().copied().unwrap_or(0.5).clamp(0.0, 1.0);
                }
            }
        }
    } else {
        let graph = shader::graph_from_values(values);
        if let Some(output) = graph.output_node()
            && let Some(node) = graph.node(output)
            && let Some(surface) = node.input(0).and_then(|id| graph.node(id))
        {
            if let Some(source) = surface.input(0).and_then(|id| graph.node(id)) {
                if let Some(ShaderKind::Constant) = source.kind_of() {
                    material.base_color = Vec3::new(
                        source.values.first().copied().unwrap_or(0.8),
                        source.values.get(1).copied().unwrap_or(0.8),
                        source.values.get(2).copied().unwrap_or(0.8),
                    );
                }
            }
            material.roughness = surface.values.get(3).copied().unwrap_or(0.5);
            material.metallic = surface.values.get(4).copied().unwrap_or(0.0);
        }
    }
    material
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn vec3_text(value: Vec3) -> String {
    format!("{}, {}, {}", value.x, value.y, value.z)
}

fn vec2_text(value: Vec2) -> String {
    format!("{}, {}", value.x, value.y)
}

fn float_text(value: f32) -> String {
    format!("{value}")
}

fn vop_node_name(id: u32) -> String {
    format!("node_{id}")
}

fn input_line(name: &str, kind: &str, source: Option<(u32, &str)>, value: Option<&str>) -> String {
    match (source, value) {
        (Some((id, prefix)), _) => {
            format!("    <input name=\"{name}\" type=\"{kind}\" nodename=\"{prefix}{id}\"/>\n")
        }
        (None, Some(value)) => format!(
            "    <input name=\"{name}\" type=\"{kind}\" value=\"{}\"/>\n",
            xml_escape(value)
        ),
        (None, None) => String::new(),
    }
}

fn write_image_file(base_dir: Option<&std::path::Path>, id: u32, reference: &str) -> String {
    if let Some(dir) = base_dir {
        let trimmed = reference.trim();
        let inline = trimmed.starts_with("data:")
            || trimmed.starts_with("base64:")
            || trimmed.starts_with("b64:")
            || (trimmed.len() > 64
                && !trimmed.contains('/')
                && !trimmed.contains('\\')
                && !std::path::Path::new(trimmed).exists());
        if inline && let Ok(texture) = crate::texture::Texture::load_reference(trimmed) {
            let file = format!("texture_{id}.png");
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(dir.join(&file), texture.png_bytes());
            return file;
        }
    }
    reference.to_string()
}

/// Export the Material Network parameters to a MaterialX document. When
/// `base_dir` is given, inline base64 image references are written beside the
/// `.mtlx` file as PNGs and referenced by relative file name.
pub fn export_mtlx(values: &Values, base_dir: Option<&std::path::Path>) -> Result<String, String> {
    if values.iv(shader::P_TYPE) == 2 {
        let graph = vop::Graph::parse(&values.string(shader::P_GRAPH))?;
        export_vop_mtlx(&graph, base_dir)
    } else if values.iv(shader::P_TYPE) == 1 {
        let source = values.string(shader::P_VEXPRESSION);
        Err(format!(
            "MaterialX export supports Graph and VOP Network materials; VEX Surface '{source}' is not a node graph"
        ))
    } else {
        let graph = shader::graph_from_values(values);
        export_shading_mtlx(&graph)
    }
}

fn export_vop_mtlx(
    graph: &vop::Graph,
    base_dir: Option<&std::path::Path>,
) -> Result<String, String> {
    let outputs: Vec<(String, u32)> = graph
        .nodes
        .iter()
        .filter(|node| node.kind_of() == Some(VopKind::Output))
        .filter_map(|node| {
            node.input(0)
                .map(|source| (node.text_field(0).trim().to_string(), source))
        })
        .collect();
    let mut used = BTreeSet::new();
    for (_, source) in &outputs {
        used.extend(reachable(graph, *source));
    }
    if used.is_empty() {
        return Err("MaterialX export: the shader graph has no Output wired to a node".to_string());
    }
    let mut nodes_xml = String::new();
    let mut textures: BTreeMap<u32, TextureChoice> = BTreeMap::new();
    for node in &graph.nodes {
        if !used.contains(&node.id) {
            continue;
        }
        let Some(kind) = node.kind_of() else {
            continue;
        };
        let name = vop_node_name(node.id);
        let input = |slot: usize| node.input(slot);
        let val = |index: usize, fallback: f32| node.values.get(index).copied().unwrap_or(fallback);
        match kind {
            VopKind::Output => {}
            VopKind::Uv => {
                let index = if node.text_field(0).trim().eq_ignore_ascii_case("uv2") {
                    1
                } else {
                    0
                };
                nodes_xml.push_str(&format!(
                    "  <texcoord name=\"{name}\" type=\"vector2\">\n    <input name=\"index\" type=\"integer\" value=\"{index}\"/>\n  </texcoord>\n"
                ));
            }
            VopKind::Texture => {
                let choice = TextureChoice::from_vop(node);
                let file = write_image_file(base_dir, node.id, &choice.reference);
                let address = |wrap: WrapMode| match wrap {
                    WrapMode::Repeat => "periodic",
                    WrapMode::Clamp => "clamp",
                    WrapMode::Mirror => "mirror",
                };
                let ty = if choice.normal { "vector3" } else { "color3" };
                nodes_xml.push_str(&format!(
                    "  <image name=\"{name}\" type=\"{ty}\">\n    <input name=\"file\" type=\"filename\" value=\"{}\"/>\n    <input name=\"uaddressmode\" type=\"string\" value=\"{}\"/>\n    <input name=\"vaddressmode\" type=\"string\" value=\"{}\"/>\n    <input name=\"scale\" type=\"vector2\" value=\"{}\"/>\n    <input name=\"offset\" type=\"vector2\" value=\"{}\"/>\n",
                    xml_escape(&file),
                    address(choice.wrap),
                    address(choice.wrap),
                    vec2_text(choice.tiling),
                    vec2_text(choice.offset),
                ));
                if let Some(uv_source) = input(0)
                    && let Some(uv_node) = graph.node(uv_source)
                    && uv_node.kind_of() == Some(VopKind::Uv)
                {
                    nodes_xml.push_str(&format!(
                        "    <input name=\"texcoord\" type=\"vector2\" nodename=\"{}\"/>\n",
                        vop_node_name(uv_source)
                    ));
                } else {
                    nodes_xml.push_str(&format!(
                        "    <input name=\"texcoord\" type=\"vector2\" nodename=\"uv_index_{}\"/>\n",
                        choice.uv_set
                    ));
                }
                nodes_xml.push_str("  </image>\n");
                if choice.normal {
                    let nm = format!("normal_{}", node.id);
                    nodes_xml.push_str(&format!(
                        "  <normalmap name=\"{nm}\" type=\"vector3\">\n    <input name=\"in\" type=\"vector3\" nodename=\"{name}\"/>\n    <input name=\"scale\" type=\"float\" value=\"{}\"/>\n  </normalmap>\n",
                        float_text(choice.strength)
                    ));
                }
                textures.insert(node.id, choice);
            }
            VopKind::Constant => {
                let mode = val(0, 0.0) as i32;
                match mode {
                    1 => nodes_xml.push_str(&format!(
                        "  <constant name=\"{name}\" type=\"vector3\">\n{}\n  </constant>\n",
                        input_line(
                            "value",
                            "vector3",
                            None,
                            Some(&vec3_text(Vec3::new(val(1, 0.0), val(2, 0.0), val(3, 0.0))))
                        )
                    )),
                    2 => nodes_xml.push_str(&format!(
                        "  <constant name=\"{name}\" type=\"color3\">\n{}\n  </constant>\n",
                        input_line(
                            "value",
                            "color3",
                            None,
                            Some(&vec3_text(Vec3::new(val(1, 0.8), val(2, 0.8), val(3, 0.8))))
                        )
                    )),
                    _ => nodes_xml.push_str(&format!(
                        "  <constant name=\"{name}\" type=\"float\">\n{}\n  </constant>\n",
                        input_line("value", "float", None, Some(&float_text(val(1, 0.0))))
                    )),
                }
            }
            VopKind::FloatParameter | VopKind::IntParameter => {
                nodes_xml.push_str(&format!(
                    "  <constant name=\"{name}\" type=\"float\">\n{}\n  </constant>\n",
                    input_line("value", "float", None, Some(&float_text(val(0, 0.0))))
                ));
            }
            VopKind::VectorParameter => {
                nodes_xml.push_str(&format!(
                    "  <constant name=\"{name}\" type=\"vector3\">\n{}\n  </constant>\n",
                    input_line(
                        "value",
                        "vector3",
                        None,
                        Some(&vec3_text(Vec3::new(val(0, 0.0), val(1, 0.0), val(2, 0.0))))
                    )
                ));
            }
            VopKind::Add
            | VopKind::Subtract
            | VopKind::Multiply
            | VopKind::Divide
            | VopKind::Pow
            | VopKind::Clamp
            | VopKind::Mix
            | VopKind::Dot
            | VopKind::Cross
            | VopKind::Normalize
            | VopKind::Length
            | VopKind::Sin
            | VopKind::Cos
            | VopKind::Compare
            | VopKind::Switch
            | VopKind::Choose
            | VopKind::Noise
            | VopKind::Ramp
            | VopKind::Fresnel
            | VopKind::Bump
            | VopKind::Displace
            | VopKind::Subnetwork
            | VopKind::SubInput
            | VopKind::SubOutput => {
                let (tag, ty, ins) = match kind {
                    VopKind::Add => ("add", "float", vec!["in1", "in2"]),
                    VopKind::Subtract => ("subtract", "float", vec!["in1", "in2"]),
                    VopKind::Multiply => ("multiply", "float", vec!["in1", "in2"]),
                    VopKind::Divide => ("divide", "float", vec!["in1", "in2"]),
                    VopKind::Pow => ("power", "float", vec!["in1", "in2"]),
                    VopKind::Clamp => ("clamp", "float", vec!["in", "low", "high"]),
                    VopKind::Mix => ("mix", "color3", vec!["bg", "fg", "mix"]),
                    VopKind::Dot => ("dotproduct", "float", vec!["in1", "in2"]),
                    VopKind::Cross => ("crossproduct", "vector3", vec!["in1", "in2"]),
                    VopKind::Normalize => ("normalize", "vector3", vec!["in"]),
                    VopKind::Length => ("magnitude", "float", vec!["in"]),
                    VopKind::Sin => ("sin", "float", vec!["in"]),
                    VopKind::Cos => ("cos", "float", vec!["in"]),
                    VopKind::Compare => ("ifgreater", "float", vec!["value1", "value2"]),
                    VopKind::Switch => ("switch", "float", vec!["in1", "in2"]),
                    VopKind::Choose => ("ifgreater", "float", vec!["value1", "value2"]),
                    VopKind::Noise => ("noise3d", "float", vec!["position"]),
                    VopKind::Ramp => ("ramp", "color3", vec!["in"]),
                    VopKind::Fresnel => ("fresnel", "float", vec!["in"]),
                    VopKind::Bump => ("bump", "vector3", vec!["height"]),
                    VopKind::Displace => ("displacement", "vector3", vec!["displacement"]),
                    _ => ("constant", "color3", vec![]),
                };
                nodes_xml.push_str(&format!("  <{tag} name=\"{name}\" type=\"{ty}\">\n"));
                for (slot, input_name) in ins.iter().enumerate() {
                    if let Some(source) = input(slot) {
                        let prefix = if source_id_is_normal(graph, source) {
                            "normal_"
                        } else {
                            "node_"
                        };
                        nodes_xml.push_str(&format!(
                            "    <input name=\"{input_name}\" type=\"{ty}\" nodename=\"{prefix}{source}\"/>\n"
                        ));
                    }
                }
                if tag == "constant" {
                    nodes_xml.push_str(
                        "    <input name=\"value\" type=\"color3\" value=\"0.8, 0.8, 0.8\"/>\n",
                    );
                }
                nodes_xml.push_str(&format!("  </{tag}>\n"));
            }
            _ => {
                nodes_xml.push_str(&format!(
                    "  <constant name=\"{name}\" type=\"color3\">\n    <input name=\"value\" type=\"color3\" value=\"0.8, 0.8, 0.8\"/>\n  </constant>\n"
                ));
            }
        }
    }
    // Texture nodes that choose uv2 without a UV node use an indexed texcoord.
    for (id, choice) in &textures {
        let has_uv_node = graph
            .node(*id)
            .and_then(|node| node.input(0))
            .and_then(|source| graph.node(source))
            .is_some_and(|node| {
                node.kind_of() == Some(VopKind::Uv) || node.kind_of() == Some(VopKind::Global)
            });
        if has_uv_node {
            continue;
        }
        let uv_name = format!("uv_index_{}", choice.uv_set);
        if !nodes_xml.contains(&format!("name=\"{uv_name}\"")) {
            nodes_xml.push_str(&format!(
                "  <texcoord name=\"{uv_name}\" type=\"vector2\">\n    <input name=\"index\" type=\"integer\" value=\"{}\"/>\n  </texcoord>\n",
                choice.uv_set
            ));
        }
    }

    let surface_source = |target: &str| -> Option<u32> {
        outputs
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(target))
            .map(|(_, source)| *source)
    };
    let source_ref = |source: u32, normal: bool| -> String {
        if normal {
            format!("normal_{source}")
        } else {
            vop_node_name(source)
        }
    };
    let mut surface = String::new();
    surface.push_str("  <standard_surface name=\"surface\" type=\"surfaceshader\">\n");
    if let Some(source) = surface_source("Cd").or_else(|| surface_source("base_color")) {
        let is_texture = matches!(textures.get(&source), Some(choice) if !choice.normal);
        if is_texture || graph.node(source).is_some() {
            surface.push_str(&format!(
                "    <input name=\"base_color\" type=\"color3\" nodename=\"{}\"/>\n",
                source_ref(source, false)
            ));
        }
    } else {
        surface
            .push_str("    <input name=\"base_color\" type=\"color3\" value=\"0.8, 0.8, 0.8\"/>\n");
    }
    if let Some(source) = surface_source("N").or_else(|| surface_source("normal")) {
        let is_normal_tex = matches!(textures.get(&source), Some(choice) if choice.normal);
        if is_normal_tex {
            surface.push_str(&format!(
                "    <input name=\"normal\" type=\"vector3\" nodename=\"normal_{source}\"/>\n"
            ));
        } else if graph.node(source).is_some() {
            surface.push_str(&format!(
                "    <input name=\"normal\" type=\"vector3\" nodename=\"{}\"/>\n",
                source_ref(source, false)
            ));
        }
    }
    if let Some(source) = surface_source("rough") {
        surface.push_str(&format!(
            "    <input name=\"specular_roughness\" type=\"float\" nodename=\"{}\"/>\n",
            source_ref(source, false)
        ));
    }
    if let Some(source) = surface_source("refl") {
        surface.push_str(&format!(
            "    <input name=\"specular\" type=\"float\" nodename=\"{}\"/>\n",
            source_ref(source, false)
        ));
    }
    if let Some(source) = surface_source("emit") {
        surface.push_str(&format!(
            "    <input name=\"emission_color\" type=\"color3\" nodename=\"{}\"/>\n",
            source_ref(source, false)
        ));
    }
    surface.push_str("  </standard_surface>\n");
    let document = format!(
        "<?xml version=\"1.0\"?>\n<materialx version=\"1.38\">\n{nodes_xml}{surface}  <surfacematerial name=\"material\" type=\"material\">\n    <input name=\"surfaceshader\" type=\"surfaceshader\" nodename=\"surface\"/>\n  </surfacematerial>\n  <output name=\"out\" type=\"material\" nodename=\"material\"/>\n</materialx>\n"
    );
    parse_mtlx(&document)?;
    Ok(document)
}

fn source_id_is_normal(graph: &vop::Graph, source: u32) -> bool {
    graph
        .node(source)
        .filter(|node| node.kind_of() == Some(VopKind::Texture))
        .map(TextureChoice::from_vop)
        .is_some_and(|choice| choice.normal)
}

fn export_shading_mtlx(graph: &shader::Graph) -> Result<String, String> {
    if graph.nodes.is_empty() {
        return Err("MaterialX export: the shader graph has no nodes".to_string());
    }
    let output = graph
        .output_node()
        .ok_or_else(|| "MaterialX export: the shader graph has no output node".to_string())?;
    let output_node = graph
        .node(output)
        .ok_or_else(|| "MaterialX export: the output node is missing".to_string())?;
    let surface_id = output_node.input(0).ok_or_else(|| {
        "MaterialX export: the Output node is not wired to a Principled node".to_string()
    })?;
    let surface = graph
        .node(surface_id)
        .ok_or_else(|| "MaterialX export: the Principled node is missing".to_string())?;
    let mut reach = BTreeSet::new();
    let mut stack = vec![output];
    while let Some(id) = stack.pop() {
        if !reach.insert(id) {
            continue;
        }
        if let Some(node) = graph.node(id) {
            stack.extend(node.inputs.iter().flatten().copied());
        }
    }
    let mut nodes_xml = String::new();
    for node in &graph.nodes {
        if !reach.contains(&node.id) || node.id == surface_id {
            continue;
        }
        let Some(kind) = node.kind_of() else {
            continue;
        };
        let name = format!("node_{}", node.id);
        let val = |index: usize, fallback: f32| node.values.get(index).copied().unwrap_or(fallback);
        match kind {
            shader::ShaderKind::Output => {}
            ShaderKind::Constant => {
                nodes_xml.push_str(&format!(
                    "  <constant name=\"{name}\" type=\"color3\">\n    <input name=\"value\" type=\"color3\" value=\"{}\"/>\n  </constant>\n",
                    vec3_text(Vec3::new(val(0, 0.8), val(1, 0.8), val(2, 0.8)))
                ));
            }
            ShaderKind::Noise => {
                nodes_xml.push_str(&format!(
                    "  <noise3d name=\"{name}\" type=\"float\">\n    <input name=\"amplitude\" type=\"float\" value=\"{}\"/>\n  </noise3d>\n",
                    float_text(val(2, 1.0))
                ));
            }
            ShaderKind::Mix => {
                nodes_xml.push_str(&format!("  <mix name=\"{name}\" type=\"color3\">\n"));
                for (slot, input_name) in ["bg", "fg", "mix"].iter().enumerate() {
                    if let Some(source) = node.input(slot) {
                        nodes_xml.push_str(&format!("    <input name=\"{input_name}\" type=\"color3\" nodename=\"node_{source}\"/>\n"));
                    }
                }
                nodes_xml.push_str("  </mix>\n");
            }
            ShaderKind::Multiply => {
                nodes_xml.push_str(&format!("  <multiply name=\"{name}\" type=\"color3\">\n"));
                if let Some(source) = node.input(0) {
                    nodes_xml.push_str(&format!(
                        "    <input name=\"in1\" type=\"color3\" nodename=\"node_{source}\"/>\n"
                    ));
                }
                nodes_xml.push_str(&format!(
                    "    <input name=\"in2\" type=\"color3\" value=\"{}\"/>\n  </multiply>\n",
                    vec3_text(Vec3::new(val(0, 1.0), val(1, 1.0), val(2, 1.0)))
                ));
            }
            ShaderKind::Add => {
                nodes_xml.push_str(&format!("  <add name=\"{name}\" type=\"color3\">\n"));
                if let Some(source) = node.input(0) {
                    nodes_xml.push_str(&format!(
                        "    <input name=\"in1\" type=\"color3\" nodename=\"node_{source}\"/>\n"
                    ));
                }
                nodes_xml.push_str(&format!(
                    "    <input name=\"in2\" type=\"color3\" value=\"{}\"/>\n  </add>\n",
                    vec3_text(Vec3::new(val(0, 0.0), val(1, 0.0), val(2, 0.0)))
                ));
            }
            ShaderKind::NormalMap => {
                nodes_xml.push_str(&format!("  <normalmap name=\"{name}\" type=\"vector3\">\n"));
                if let Some(source) = node.input(0) {
                    nodes_xml.push_str(&format!(
                        "    <input name=\"in\" type=\"vector3\" nodename=\"node_{source}\"/>\n"
                    ));
                }
                nodes_xml.push_str("  </normalmap>\n");
            }
            ShaderKind::UvLookup => {
                nodes_xml.push_str(&format!("  <constant name=\"{name}\" type=\"color3\">\n    <input name=\"value\" type=\"color3\" value=\"{}\"/>\n  </constant>\n", vec3_text(Vec3::new(val(2, 0.0), val(3, 0.0), val(4, 0.0)))));
            }
            other => {
                let tag = match other {
                    ShaderKind::Parameter => "texcoord",
                    ShaderKind::Fresnel => "fresnel",
                    ShaderKind::Bump => "bump",
                    _ => "constant",
                };
                nodes_xml.push_str(&format!("  <{tag} name=\"{name}\" type=\"float\">\n"));
                if tag == "constant" {
                    nodes_xml.push_str(&format!(
                        "    <input name=\"value\" type=\"float\" value=\"{}\"/>\n",
                        float_text(val(0, 0.0))
                    ));
                }
                for (slot, input_name) in ["in1", "in2", "in"]
                    .iter()
                    .enumerate()
                    .take(node.inputs.len())
                {
                    if let Some(source) = node.input(slot) {
                        nodes_xml.push_str(&format!("    <input name=\"{input_name}\" type=\"float\" nodename=\"node_{source}\"/>\n"));
                    }
                }
                nodes_xml.push_str(&format!("  </{tag}>\n"));
            }
        }
    }
    let mut surface_xml =
        String::from("  <standard_surface name=\"surface\" type=\"surfaceshader\">\n");
    let inputs = [
        (0usize, "base_color", "color3"),
        (1, "specular_roughness", "float"),
        (2, "metalness", "float"),
        (3, "specular", "float"),
        (4, "emission_color", "color3"),
        (6, "normal", "vector3"),
    ];
    for (slot, name, ty) in inputs {
        if let Some(source) = surface.input(slot) {
            let prefix = if graph.node(source).and_then(|node| node.kind_of())
                == Some(ShaderKind::NormalMap)
            {
                "node_"
            } else {
                "node_"
            };
            surface_xml.push_str(&format!(
                "    <input name=\"{name}\" type=\"{ty}\" nodename=\"{prefix}{source}\"/>\n"
            ));
        } else if name == "base_color" {
            let base = Vec3::new(
                surface.values.first().copied().unwrap_or(0.8),
                surface.values.get(1).copied().unwrap_or(0.8),
                surface.values.get(2).copied().unwrap_or(0.8),
            );
            surface_xml.push_str(&format!(
                "    <input name=\"base_color\" type=\"color3\" value=\"{}\"/>\n",
                vec3_text(base)
            ));
        } else if name == "specular_roughness" {
            surface_xml.push_str(&format!(
                "    <input name=\"specular_roughness\" type=\"float\" value=\"{}\"/>\n",
                float_text(surface.values.get(3).copied().unwrap_or(0.5))
            ));
        }
    }
    surface_xml.push_str("  </standard_surface>\n");
    let document = format!(
        "<?xml version=\"1.0\"?>\n<materialx version=\"1.38\">\n{nodes_xml}{surface_xml}  <surfacematerial name=\"material\" type=\"material\">\n    <input name=\"surfaceshader\" type=\"surfaceshader\" nodename=\"surface\"/>\n  </surfacematerial>\n  <output name=\"out\" type=\"material\" nodename=\"material\"/>\n</materialx>\n"
    );
    parse_mtlx(&document)?;
    Ok(document)
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MtlxNode {
    pub tag: String,
    pub name: String,
    pub ty: String,
    pub file: Option<String>,
    pub connections: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MtlxDocument {
    pub version: String,
    pub nodes: Vec<MtlxNode>,
    pub images: Vec<String>,
    pub output: Option<String>,
    pub output_type: Option<String>,
    pub surface: Option<String>,
}

/// A small XML reader for MaterialX documents: it validates matching tags,
/// reads attributes, and resolves every `nodename` to an existing node.
pub fn parse_mtlx(text: &str) -> Result<MtlxDocument, String> {
    let mut doc = MtlxDocument::default();
    let mut stack: Vec<String> = Vec::new();
    let mut index = 0usize;
    let bytes = text.as_bytes();
    while let Some(open) = text[index..].find('<') {
        let start = index + open;
        let Some(close_rel) = text[start..].find('>') else {
            return Err("MaterialX XML has an unclosed tag".to_string());
        };
        let close = start + close_rel;
        let token = text[start + 1..close].trim();
        index = close + 1;
        if token.is_empty() || token.starts_with('?') || token.starts_with('!') {
            continue;
        }
        if let Some(closing) = token.strip_prefix('/') {
            let name = closing.trim().to_string();
            match stack.pop() {
                Some(open_name) if open_name == name => {}
                Some(open_name) => {
                    return Err(format!(
                        "MaterialX XML closes </{name}> while <{open_name}> is open"
                    ));
                }
                None => return Err(format!("MaterialX XML closes </{name}> with no open tag")),
            }
            continue;
        }
        let self_closing = token.ends_with('/');
        let body = token.trim_end_matches('/').trim();
        let mut parts = body.splitn(2, char::is_whitespace);
        let tag = parts.next().unwrap_or("").to_string();
        let attrs_text = parts.next().unwrap_or("");
        let attrs = parse_attributes(attrs_text)?;
        if tag == "materialx" {
            doc.version = attrs.get("version").cloned().unwrap_or_default();
        } else if tag == "output" {
            doc.output = attrs.get("nodename").cloned();
            doc.output_type = attrs.get("type").cloned();
        } else if tag == "input" {
            if let Some(parent) = stack.last()
                && parent == "surfacematerial"
                && attrs.get("name").map(String::as_str) == Some("surfaceshader")
            {
                doc.surface = attrs.get("nodename").cloned();
            }
            if let (Some(parent), Some(nodename)) = (stack.last(), attrs.get("nodename"))
                && let Some(node) = doc.nodes.iter_mut().rev().find(|node| &node.name == parent)
            {
                node.connections.push((
                    attrs.get("name").cloned().unwrap_or_default(),
                    nodename.clone(),
                ));
            }
            if stack.last().map(String::as_str) == Some("image")
                && attrs.get("name").map(String::as_str) == Some("file")
            {
                if let Some(file) = attrs.get("value") {
                    doc.images.push(file.clone());
                }
                if let Some(file) = attrs.get("value")
                    && let Some(node) = doc.nodes.iter_mut().rev().find(|node| node.tag == "image")
                {
                    node.file = Some(file.clone());
                }
            }
        } else if attrs.contains_key("name") && tag != "materialx" {
            let name = attrs.get("name").cloned().unwrap_or_default();
            let node = MtlxNode {
                tag: tag.clone(),
                name: name.clone(),
                ty: attrs.get("type").cloned().unwrap_or_default(),
                file: attrs.get("file").cloned(),
                connections: Vec::new(),
            };
            if tag == "image"
                && let Some(file) = &node.file
            {
                doc.images.push(file.clone());
            }
            doc.nodes.push(node);
        }
        if !self_closing {
            stack.push(tag);
        }
        if index >= bytes.len() {
            break;
        }
    }
    if !stack.is_empty() {
        return Err(format!("MaterialX XML left <{}> open", stack.join("><")));
    }
    if doc.version.is_empty() {
        return Err("MaterialX XML has no <materialx version=...> root".to_string());
    }
    let names: BTreeSet<String> = doc.nodes.iter().map(|node| node.name.clone()).collect();
    let mut all_connections: Vec<(String, String)> = Vec::new();
    for node in &doc.nodes {
        for (_, target) in &node.connections {
            all_connections.push((node.name.clone(), target.clone()));
        }
    }
    if let Some(target) = &doc.output {
        all_connections.push(("output".to_string(), target.clone()));
    }
    if let Some(target) = &doc.surface {
        all_connections.push(("material".to_string(), target.clone()));
    }
    for (from, target) in all_connections {
        if !names.contains(&target) {
            return Err(format!(
                "MaterialX node '{from}' connects to missing node '{target}'"
            ));
        }
    }
    let Some(output) = &doc.output else {
        return Err("MaterialX XML has no <output>".to_string());
    };
    if !names.contains(output) {
        return Err(format!("MaterialX output names missing node '{output}'"));
    }
    Ok(doc)
}

fn parse_attributes(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut attrs = BTreeMap::new();
    let mut chars = text.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let Some(first) = chars.peek().copied() else {
            break;
        };
        let mut key = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' || c.is_whitespace() {
                break;
            }
            key.push(c);
            chars.next();
        }
        if key.is_empty() {
            return Err("MaterialX XML attribute has no name".to_string());
        }
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        if chars.next() != Some('=') {
            return Err(format!("MaterialX XML attribute '{key}' has no '='"));
        }
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let Some(quote) = chars.next() else {
            return Err(format!("MaterialX XML attribute '{key}' has no value"));
        };
        if quote != '"' && quote != '\'' {
            return Err(format!("MaterialX XML attribute '{key}' is not quoted"));
        }
        let mut value = String::new();
        let mut closed = false;
        for c in chars.by_ref() {
            if c == quote {
                closed = true;
                break;
            }
            value.push(c);
        }
        if !closed {
            return Err(format!("MaterialX XML attribute '{key}' is not closed"));
        }
        let value = value
            .replace("&quot;", "\"")
            .replace("&gt;", ">")
            .replace("&lt;", "<")
            .replace("&amp;", "&");
        attrs.insert(key, value);
    }
    Ok(attrs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing_rejects_a_broken_connection() {
        let xml = "<?xml version=\"1.0\"?><materialx version=\"1.38\"><output name=\"out\" type=\"material\" nodename=\"missing\"/></materialx>";
        assert!(parse_mtlx(xml).is_err());
    }

    #[test]
    fn constant_and_surface_round_trip_through_parse() {
        let values = crate::nodes::defaults(crate::nodes::NodeKind::MatNetwork);
        let xml = export_mtlx(&values, None).expect("export default material");
        let doc = parse_mtlx(&xml).expect("parse MaterialX");
        assert_eq!(doc.version, "1.38");
        assert!(doc.nodes.iter().any(|node| node.tag == "standard_surface"));
        assert!(doc.output.is_some());
        assert_eq!(doc.surface.as_deref(), Some("surface"));
    }
}
