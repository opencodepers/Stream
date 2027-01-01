//! Model importers for the File SOP and drag-and-drop.
//!
//! Supports Wavefront OBJ, ASCII and binary STL, glTF 2.0 (embedded, external
//! or GLB), ASCII/binary FBX mesh exports, ASCII USD (`.usda`) meshes, and
//! Houdini `.bgeo` / gzip `.bgeo.sc` polygon geometry.
//! Everything is converted to the same `Geometry` the procedural operators
//! produce, so imported models flow through Transform, Subdivide, Merge and
//! the rest of the SOP network.
//!
//! The importers intentionally ignore materials, textures, cameras, skinning and
//! animation: Stream's SOP preview renders one geometry detail, and silently
//! inventing materials would be worse than leaving the model at its `Cd` colour.

use std::collections::HashMap;
use std::path::Path;

use glam::{EulerRot, Mat4, Quat, Vec3};
use serde_json::Value;

use crate::geometry::{self, Geometry};

pub const FORMAT_HINT: &str = "OBJ · STL · GLB · glTF · FBX · USDA · BGEO · VDB · PLY · PCF";

/// Refuse gigantic assets before `std::fs::read` can exhaust memory.
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;
/// Cap a single decompressed FBX array; a compressed file cannot inflate past
/// this even if its compressed payload is tiny.
const MAX_ARRAY_BYTES: usize = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Obj,
    Stl,
    Gltf,
    Fbx,
    /// ASCII USD (`.usda`); binary usd crate files are not readable here.
    Usd,
    /// Houdini binary JSON geometry (`.bgeo`).
    Bgeo,
    /// Gzip-wrapped Houdini binary JSON geometry (`.bgeo.sc`).
    BgeoSc,
    /// OpenVDB sparse float volumes (`.vdb`).
    Vdb,
    /// Stanford polygon/point file (`.ply`); point clouds and meshes.
    Ply,
    /// Stream point cloud file (`.pcf`).
    Pcf,
}

impl Format {
    pub fn from_path(path: &str) -> Option<Self> {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".bgeo.sc") {
            return Some(Format::BgeoSc);
        }
        let extension = Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)?;
        match extension.as_str() {
            "obj" => Some(Format::Obj),
            "stl" => Some(Format::Stl),
            "glb" | "gltf" => Some(Format::Gltf),
            "fbx" => Some(Format::Fbx),
            "usda" | "usd" => Some(Format::Usd),
            "bgeo" => Some(Format::Bgeo),
            "vdb" => Some(Format::Vdb),
            "ply" => Some(Format::Ply),
            "pcf" => Some(Format::Pcf),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Obj => "OBJ",
            Format::Stl => "STL",
            Format::Gltf => "glTF",
            Format::Fbx => "FBX",
            Format::Usd => "USD",
            Format::Bgeo | Format::BgeoSc => "BGEO",
            Format::Vdb => "VDB",
            Format::Ply => "PLY",
            Format::Pcf => "PCF",
        }
    }
}

/// Detect a model by extension and load it. The error string is written for the
/// parameter pane, so it names the file and what went wrong.
pub fn load_path(path: &str) -> Result<Geometry, String> {
    let path = path.trim();
    if path.starts_with("data:") {
        let (format, bytes) = decode_inline_model(path)?;
        return load(&bytes, format, None);
    }
    let format = Format::from_path(path)
        .ok_or_else(|| format!("unsupported model format · use one of {FORMAT_HINT}"))?;
    let metadata =
        std::fs::metadata(path).map_err(|error| format!("could not read the file: {error}"))?;
    if metadata.len() > MAX_FILE_BYTES {
        return Err(format!(
            "the file is {:.1} MB · the importer limit is {} MB",
            metadata.len() as f64 / (1024.0 * 1024.0),
            MAX_FILE_BYTES / (1024 * 1024)
        ));
    }
    let bytes = std::fs::read(path).map_err(|error| format!("could not read the file: {error}"))?;
    let base = Path::new(path).parent().map(Path::to_path_buf);
    load(&bytes, format, base.as_deref())
}

/// Load an in-memory model. `base` resolves external glTF buffers.
pub fn load(bytes: &[u8], format: Format, base: Option<&Path>) -> Result<Geometry, String> {
    let geometry = match format {
        Format::Obj => {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| "the OBJ file is not valid UTF-8 text".to_string())?;
            geometry::parse_obj(text)?
        }
        Format::Stl => parse_stl(bytes)?,
        Format::Gltf => parse_gltf(bytes, base)?,
        Format::Fbx => parse_fbx(bytes)?,
        Format::Usd => parse_usda(bytes)?,
        Format::Bgeo => crate::bgeo::decode(bytes, false)?,
        Format::BgeoSc => crate::bgeo::decode(bytes, true)?,
        Format::Vdb => {
            let grids = crate::vdb_io::read_bytes(bytes)?;
            if grids.is_empty() {
                return Err("the VDB file contains no float grids".to_string());
            }
            let mut geometry = crate::vdb::vdb_geometry(grids[0].clone());
            geometry.vdbs = grids;
            return Ok(geometry);
        }
        Format::Ply => crate::pointcloud::read_ply(bytes)?.to_geometry(),
        Format::Pcf => crate::pointcloud::read_pcf(bytes)?.to_geometry(),
    };
    let point_cloud = matches!(format, Format::Ply | Format::Pcf);
    if geometry.point_count() == 0 || (!point_cloud && geometry.tri_count() == 0) {
        return Err(if point_cloud {
            "the file contains no points".to_string()
        } else {
            "the file contains no drawable triangles".to_string()
        });
    }
    Ok(geometry)
}

// ---- STL -------------------------------------------------------------------

fn parse_stl(bytes: &[u8]) -> Result<Geometry, String> {
    let binary_count = bytes
        .get(80..84)
        .and_then(|count| count.try_into().ok())
        .map(u32::from_le_bytes)
        .unwrap_or(0);
    let binary_size = 84u64 + binary_count as u64 * 50;
    if bytes.len() as u64 == binary_size && binary_count > 0 {
        return parse_stl_binary(bytes, binary_count as usize);
    }

    if let Ok(text) = std::str::from_utf8(bytes) {
        if text.trim_start().starts_with("solid") && text.contains("facet") {
            return parse_stl_ascii(text);
        }
    }
    if binary_count > 0 && bytes.len() >= binary_size as usize {
        return parse_stl_binary(bytes, binary_count as usize);
    }
    Err("not a readable STL file".to_string())
}

fn parse_stl_binary(bytes: &[u8], count: usize) -> Result<Geometry, String> {
    let mut geometry = Geometry::with_capacity(count * 3, count);
    for triangle in 0..count {
        let offset = 84 + triangle * 50;
        let read = |component: usize| -> f32 {
            let start = offset + component * 4;
            f32::from_le_bytes(bytes[start..start + 4].try_into().unwrap_or([0; 4]))
        };
        let file_normal = Vec3::new(read(0), read(1), read(2)).normalize_or_zero();
        let points = [
            Vec3::new(read(3), read(4), read(5)),
            Vec3::new(read(6), read(7), read(8)),
            Vec3::new(read(9), read(10), read(11)),
        ];
        add_flat_triangle(&mut geometry, points, file_normal);
    }
    Ok(geometry)
}

fn parse_stl_ascii(text: &str) -> Result<Geometry, String> {
    let mut geometry = Geometry::new();
    let mut normal = Vec3::ZERO;
    let mut points: Vec<Vec3> = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("facet") => {
                if parts.next() == Some("normal") {
                    let values: Vec<f32> = parts.filter_map(|value| value.parse().ok()).collect();
                    if values.len() >= 3 {
                        normal = Vec3::new(values[0], values[1], values[2]);
                    }
                }
                points.clear();
            }
            Some("vertex") => {
                let values: Vec<f32> = parts.filter_map(|value| value.parse().ok()).collect();
                if values.len() >= 3 {
                    points.push(Vec3::new(values[0], values[1], values[2]));
                }
            }
            Some("endfacet") => {
                if points.len() >= 3 {
                    add_flat_triangle(&mut geometry, [points[0], points[1], points[2]], normal);
                }
                points.clear();
            }
            _ => {}
        }
    }
    Ok(geometry)
}

fn add_flat_triangle(geometry: &mut Geometry, points: [Vec3; 3], normal: Vec3) {
    let face = (points[1] - points[0])
        .cross(points[2] - points[0])
        .normalize_or_zero();
    if face == Vec3::ZERO {
        return;
    }
    let normal = if normal.length_squared() > 1e-8 {
        normal.normalize()
    } else {
        face
    };
    // Keep the triangle winding consistent with the stored normal so smooth
    // normal recomputation and back-face lighting both agree with the file.
    let (b, c) = if face.dot(normal) >= 0.0 {
        (points[1], points[2])
    } else {
        (points[2], points[1])
    };
    let base = geometry.point_count() as u32;
    geometry.add_point(points[0], normal, Vec3::ONE, 1.0);
    geometry.add_point(b, normal, Vec3::ONE, 1.0);
    geometry.add_point(c, normal, Vec3::ONE, 1.0);
    geometry.add_tri(base, base + 1, base + 2);
}

// ---- glTF / GLB ------------------------------------------------------------

fn parse_gltf(bytes: &[u8], base: Option<&Path>) -> Result<Geometry, String> {
    let (json, binary): (Value, Option<Vec<u8>>) = if bytes.starts_with(b"glTF") {
        parse_glb(bytes)?
    } else {
        let json =
            serde_json::from_slice(bytes).map_err(|error| format!("invalid glTF JSON: {error}"))?;
        (json, None)
    };

    let version = json
        .pointer("/asset/version")
        .and_then(Value::as_str)
        .unwrap_or("2.0");
    if !version.starts_with('2') {
        return Err(format!(
            "glTF {version} is not supported · re-export as glTF 2.0"
        ));
    }

    let buffers = load_gltf_buffers(&json, binary, base)?;
    let buffer_views = json
        .get("bufferViews")
        .and_then(Value::as_array)
        .ok_or_else(|| "glTF has no bufferViews".to_string())?;
    let accessors = json
        .get("accessors")
        .and_then(Value::as_array)
        .ok_or_else(|| "glTF has no accessors".to_string())?;
    let meshes = json.get("meshes").and_then(Value::as_array);
    let nodes = json.get("nodes").and_then(Value::as_array);

    let mut roots: Vec<usize> = Vec::new();
    if let Some(scenes) = json.get("scenes").and_then(Value::as_array) {
        let index = json.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
        if let Some(scene) = scenes.get(index) {
            if let Some(list) = scene.get("nodes").and_then(Value::as_array) {
                roots.extend(list.iter().filter_map(Value::as_u64).map(|id| id as usize));
            }
        }
    }
    if roots.is_empty() {
        if let Some(nodes) = nodes {
            roots.extend(
                nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, node)| node.get("mesh").is_some())
                    .map(|(index, _)| index),
            );
        }
    }

    let mut geometry = Geometry::new();
    let mut visited = vec![false; nodes.map(Vec::len).unwrap_or(0)];
    for root in roots {
        import_gltf_node(
            root,
            Mat4::IDENTITY,
            nodes,
            meshes,
            accessors,
            buffer_views,
            &buffers,
            &mut visited,
            &mut geometry,
        )?;
    }
    if geometry.tri_count() == 0 {
        // Some exporters omit the scene graph entirely but still provide meshes.
        if let Some(nodes) = nodes {
            for index in 0..nodes.len() {
                if !visited.get(index).copied().unwrap_or(false) {
                    import_gltf_node(
                        index,
                        Mat4::IDENTITY,
                        Some(nodes),
                        meshes,
                        accessors,
                        buffer_views,
                        &buffers,
                        &mut visited,
                        &mut geometry,
                    )?;
                }
            }
        }
    }
    Ok(geometry)
}

fn parse_glb(bytes: &[u8]) -> Result<(Value, Option<Vec<u8>>), String> {
    if bytes.len() < 12 {
        return Err("the GLB file is truncated".to_string());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap_or([0; 4]));
    if version != 2 {
        return Err(format!(
            "GLB version {version} is not supported · use GLB 2"
        ));
    }
    let mut json = None;
    let mut binary = None;
    let mut offset = 12;
    while offset + 8 <= bytes.len() {
        let length =
            u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap_or([0; 4])) as usize;
        let kind = &bytes[offset + 4..offset + 8];
        let start = offset + 8;
        let end = start.saturating_add(length).min(bytes.len());
        if kind == b"JSON" {
            json = Some(
                serde_json::from_slice::<Value>(&bytes[start..end])
                    .map_err(|error| format!("invalid GLB JSON: {error}"))?,
            );
        } else if kind == b"BIN\0" {
            binary = Some(bytes[start..end].to_vec());
        }
        offset = start + length;
    }
    let json = json.ok_or_else(|| "the GLB file has no JSON chunk".to_string())?;
    Ok((json, binary))
}

fn load_gltf_buffers(
    json: &Value,
    glb_binary: Option<Vec<u8>>,
    base: Option<&Path>,
) -> Result<Vec<Vec<u8>>, String> {
    let Some(buffers) = json.get("buffers").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut loaded = Vec::with_capacity(buffers.len());
    for (index, buffer) in buffers.iter().enumerate() {
        let uri = buffer.get("uri").and_then(Value::as_str);
        let bytes = match uri {
            Some(uri) if uri.starts_with("data:") => decode_data_uri(uri)?,
            Some(uri) => {
                let path = match base {
                    Some(base) => base.join(uri),
                    None => Path::new(uri).to_path_buf(),
                };
                let metadata = std::fs::metadata(&path).map_err(|error| {
                    format!("could not read glTF buffer {}: {error}", path.display())
                })?;
                if metadata.len() > MAX_FILE_BYTES {
                    return Err(format!(
                        "glTF buffer {} is larger than {} MB",
                        path.display(),
                        MAX_FILE_BYTES / (1024 * 1024)
                    ));
                }
                std::fs::read(&path).map_err(|error| {
                    format!("could not read glTF buffer {}: {error}", path.display())
                })?
            }
            None => glb_binary
                .clone()
                .ok_or_else(|| format!("glTF buffer {index} has no uri and no GLB BIN chunk"))?,
        };
        loaded.push(bytes);
    }
    Ok(loaded)
}

#[allow(clippy::too_many_arguments)]
fn import_gltf_node(
    index: usize,
    parent: Mat4,
    nodes: Option<&Vec<Value>>,
    meshes: Option<&Vec<Value>>,
    accessors: &[Value],
    buffer_views: &[Value],
    buffers: &[Vec<u8>],
    visited: &mut [bool],
    out: &mut Geometry,
) -> Result<(), String> {
    let Some(nodes) = nodes else {
        return Ok(());
    };
    let Some(node) = nodes.get(index) else {
        return Ok(());
    };
    if visited.get(index).copied().unwrap_or(false) {
        return Ok(());
    }
    if let Some(flag) = visited.get_mut(index) {
        *flag = true;
    }

    let local = gltf_node_matrix(node);
    let world = parent * local;

    if let Some(mesh_index) = node.get("mesh").and_then(Value::as_u64) {
        if let Some(mesh) = meshes.and_then(|meshes| meshes.get(mesh_index as usize)) {
            if let Some(primitives) = mesh.get("primitives").and_then(Value::as_array) {
                for primitive in primitives {
                    import_gltf_primitive(primitive, world, accessors, buffer_views, buffers, out)?;
                }
            }
        }
    }

    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children.iter().filter_map(Value::as_u64) {
            import_gltf_node(
                child as usize,
                world,
                Some(nodes),
                meshes,
                accessors,
                buffer_views,
                buffers,
                visited,
                out,
            )?;
        }
    }
    Ok(())
}

fn gltf_node_matrix(node: &Value) -> Mat4 {
    if let Some(matrix) = node.get("matrix").and_then(Value::as_array) {
        if matrix.len() == 16 {
            let mut values = [0.0f32; 16];
            for (slot, value) in values.iter_mut().zip(matrix) {
                *slot = value.as_f64().unwrap_or(0.0) as f32;
            }
            if values.iter().all(|value| value.is_finite()) {
                return Mat4::from_cols_array(&values);
            }
            return Mat4::IDENTITY;
        }
    }
    let translation = gltf_vec3(node.get("translation")).unwrap_or(Vec3::ZERO);
    let rotation = node
        .get("rotation")
        .and_then(Value::as_array)
        .filter(|rotation| rotation.len() == 4)
        .map(|rotation| {
            let values: Vec<f32> = rotation
                .iter()
                .map(|value| value.as_f64().unwrap_or(0.0) as f32)
                .collect();
            let quaternion = Quat::from_xyzw(values[0], values[1], values[2], values[3]);
            if quaternion.is_finite() && quaternion.length_squared() > 1e-12 {
                quaternion.normalize()
            } else {
                Quat::IDENTITY
            }
        })
        .unwrap_or(Quat::IDENTITY);
    let scale = gltf_vec3(node.get("scale")).unwrap_or(Vec3::ONE);
    Mat4::from_scale_rotation_translation(scale, rotation, translation)
}

fn gltf_vec3(value: Option<&Value>) -> Option<Vec3> {
    let values = value?.as_array()?;
    if values.len() < 3 {
        return None;
    }
    let vector = Vec3::new(
        values[0].as_f64()? as f32,
        values[1].as_f64()? as f32,
        values[2].as_f64()? as f32,
    );
    vector.is_finite().then_some(vector)
}

fn import_gltf_primitive(
    primitive: &Value,
    world: Mat4,
    accessors: &[Value],
    buffer_views: &[Value],
    buffers: &[Vec<u8>],
    out: &mut Geometry,
) -> Result<(), String> {
    let mode = primitive.get("mode").and_then(Value::as_u64).unwrap_or(4) as u32;
    if !matches!(mode, 4 | 5 | 6) {
        // Points and lines have no surface for the SOP preview; skipping them
        // is better than pretending they are triangles.
        return Ok(());
    }
    let Some(attributes) = primitive.get("attributes") else {
        return Ok(());
    };
    let Some(position_accessor) = attributes.get("POSITION").and_then(Value::as_u64) else {
        return Ok(());
    };
    let positions =
        read_gltf_accessor(accessors, buffer_views, buffers, position_accessor as usize)?;
    if positions.len() < 3 {
        return Ok(());
    }
    if positions.iter().any(|position| {
        !position[0].is_finite() || !position[1].is_finite() || !position[2].is_finite()
    }) {
        return Err("glTF positions contain non-finite values".to_string());
    }

    let indices = if let Some(index_accessor) = primitive.get("indices").and_then(Value::as_u64) {
        gltf_indices(&read_gltf_accessor(
            accessors,
            buffer_views,
            buffers,
            index_accessor as usize,
        )?)
    } else {
        (0..positions.len() as u32).collect()
    };

    let mut normals = attributes
        .get("NORMAL")
        .and_then(Value::as_u64)
        .map(|accessor| read_gltf_accessor(accessors, buffer_views, buffers, accessor as usize))
        .transpose()?;
    // A malformed NORMAL stream must not reach the shader: normalize() of a
    // zero or NaN row poisons the lighting. Drop the whole stream and rebuild
    // smooth normals from the triangles instead.
    if normals.as_ref().is_some_and(|normals| {
        normals.len() != positions.len()
            || normals.iter().any(|normal| {
                !normal[0].is_finite()
                    || !normal[1].is_finite()
                    || !normal[2].is_finite()
                    || normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2] < 1e-12
            })
    }) {
        normals = None;
    }
    let colors = attributes
        .get("COLOR_0")
        .and_then(Value::as_u64)
        .map(|accessor| read_gltf_accessor(accessors, buffer_views, buffers, accessor as usize))
        .transpose()?;

    let mut geometry = Geometry::with_capacity(positions.len(), indices.len() / 3);
    for (index, position) in positions.iter().enumerate() {
        let position = Vec3::new(position[0], position[1], position[2]);
        let normal = normals
            .as_ref()
            .and_then(|normals| normals.get(index))
            .map(|normal| Vec3::new(normal[0], normal[1], normal[2]))
            .unwrap_or(Vec3::ZERO);
        let color = colors
            .as_ref()
            .and_then(|colors| colors.get(index))
            .map(|color| Vec3::new(color[0], color[1], color[2]))
            .filter(|color| color.is_finite())
            .map(|color| color.clamp(Vec3::ZERO, Vec3::ONE))
            .unwrap_or(Vec3::ONE);
        geometry.add_point(position, normal, color, 1.0);
    }

    let triangles = match mode {
        4 => indices
            .chunks_exact(3)
            .map(|tri| (tri[0], tri[1], tri[2]))
            .collect(),
        5 => {
            let mut triangles = Vec::new();
            for i in 2..indices.len() {
                if i % 2 == 0 {
                    triangles.push((indices[i - 2], indices[i - 1], indices[i]));
                } else {
                    triangles.push((indices[i - 1], indices[i - 2], indices[i]));
                }
            }
            triangles
        }
        _ => (1..indices.len().saturating_sub(1))
            .map(|i| (indices[0], indices[i], indices[i + 1]))
            .collect(),
    };
    for (a, b, c) in triangles {
        if (a as usize) < geometry.point_count()
            && (b as usize) < geometry.point_count()
            && (c as usize) < geometry.point_count()
        {
            geometry.add_tri(a, b, c);
        }
    }
    if geometry.tri_count() == 0 {
        return Ok(());
    }

    let mut geometry = geometry.transformed(world, Vec3::ONE);
    if geometry
        .positions
        .iter()
        .any(|position| !position.is_finite())
    {
        return Err("a glTF node transform produced non-finite positions".to_string());
    }
    if normals.is_none() {
        geometry.compute_normals();
    }
    out.append(&geometry);
    Ok(())
}

fn gltf_indices(values: &[[f32; 4]]) -> Vec<u32> {
    values
        .iter()
        .map(|value| value[0].max(0.0) as u32)
        .collect()
}

/// Read a glTF accessor into `[f32; 4]` rows, one per element.
fn read_gltf_accessor(
    accessors: &[Value],
    buffer_views: &[Value],
    buffers: &[Vec<u8>],
    index: usize,
) -> Result<Vec<[f32; 4]>, String> {
    let accessor = accessors
        .get(index)
        .ok_or_else(|| format!("glTF accessor {index} is missing"))?;
    if accessor.get("sparse").is_some() {
        return Err(format!(
            "glTF accessor {index} is sparse · sparse accessors are not supported"
        ));
    }
    let count = accessor.get("count").and_then(Value::as_u64).unwrap_or(0);
    if count > 4_000_000 {
        return Err(format!(
            "glTF accessor {index} has {count} rows · the limit is 4000000"
        ));
    }
    let count = count as usize;
    let kind = accessor
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("SCALAR");
    let components = match kind {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        other => return Err(format!("unknown glTF accessor type {other}")),
    };
    let component_type = accessor
        .get("componentType")
        .and_then(Value::as_u64)
        .unwrap_or(5126) as u32;
    let normalized = accessor
        .get("normalized")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let Some(view_index) = accessor.get("bufferView").and_then(Value::as_u64) else {
        return Err(format!(
            "glTF accessor {index} has no bufferView · sparse or implicit data is not supported"
        ));
    };
    let view = buffer_views
        .get(view_index as usize)
        .ok_or_else(|| format!("glTF bufferView {view_index} is missing"))?;
    let buffer_index = view.get("buffer").and_then(Value::as_u64).unwrap_or(0) as usize;
    let buffer = buffers
        .get(buffer_index)
        .ok_or_else(|| format!("glTF buffer {buffer_index} is missing"))?;
    let view_offset = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let view_length = view
        .get("byteLength")
        .and_then(Value::as_u64)
        .map(|length| length as usize)
        .unwrap_or_else(|| buffer.len().saturating_sub(view_offset));
    let view_end = view_offset
        .checked_add(view_length)
        .map(|end| end.min(buffer.len()))
        .unwrap_or(buffer.len());
    let accessor_offset = accessor
        .get("byteOffset")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let element_size = component_size(component_type) * components as usize;
    let stride = view
        .get("byteStride")
        .and_then(Value::as_u64)
        .map(|stride| stride as usize)
        .unwrap_or(element_size)
        .max(element_size);
    let start = view_offset
        .checked_add(accessor_offset)
        .ok_or_else(|| format!("glTF accessor {index} has an invalid byte offset"))?;
    if count > 0 {
        let span = (count - 1)
            .checked_mul(stride)
            .and_then(|last| last.checked_add(element_size))
            .ok_or_else(|| format!("glTF accessor {index} overflows its buffer view"))?;
        let end = start
            .checked_add(span)
            .ok_or_else(|| format!("glTF accessor {index} overflows its buffer view"))?;
        if end > view_end {
            return Err(format!(
                "glTF accessor {index} reads past the end of its buffer view"
            ));
        }
    } else if start > view_end {
        return Err(format!(
            "glTF accessor {index} starts past the end of its buffer view"
        ));
    }

    let mut rows = Vec::with_capacity(count);
    for element in 0..count {
        let base = start + element * stride;
        let mut row = [0.0f32; 4];
        for component in 0..components.min(4) {
            let offset = base + component * component_size(component_type);
            row[component] = read_component(buffer, offset, component_type, normalized);
        }
        if kind == "MAT4" {
            // Matrices are not geometry attributes here; expose the translation
            // so an unexpected use still has a sane value.
            row = [0.0, 0.0, 0.0, 1.0];
        }
        rows.push(row);
    }
    Ok(rows)
}

fn component_size(component_type: u32) -> usize {
    match component_type {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => 4,
    }
}

fn read_component(buffer: &[u8], offset: usize, component_type: u32, normalized: bool) -> f32 {
    let Some(bytes) = buffer.get(offset..offset + component_size(component_type)) else {
        return 0.0;
    };
    let value = match component_type {
        5120 => i8::from_le_bytes([bytes[0]]) as f32,
        5121 => bytes[0] as f32,
        5122 => i16::from_le_bytes(bytes.try_into().unwrap_or([0; 2])) as f32,
        5123 => u16::from_le_bytes(bytes.try_into().unwrap_or([0; 2])) as f32,
        5125 => u32::from_le_bytes(bytes.try_into().unwrap_or([0; 4])) as f32,
        _ => f32::from_le_bytes(bytes.try_into().unwrap_or([0; 4])),
    };
    if !normalized {
        return value;
    }
    match component_type {
        5120 => (value / 127.0).max(-1.0),
        5121 => value / 255.0,
        5122 => (value / 32767.0).max(-1.0),
        5123 => value / 65535.0,
        _ => value,
    }
}

// ---- FBX -------------------------------------------------------------------

#[derive(Clone, Debug)]
enum FbxProp {
    Bool(bool),
    I(i64),
    F(f64),
    S(String),
    IArray(Vec<i64>),
    FArray(Vec<f64>),
}

impl FbxProp {
    fn as_i64(&self) -> Option<i64> {
        match self {
            FbxProp::Bool(value) => Some(i64::from(*value)),
            FbxProp::I(value) => Some(*value),
            FbxProp::F(value) => Some(*value as i64),
            _ => None,
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match self {
            FbxProp::I(value) => Some(*value as f64),
            FbxProp::F(value) => Some(*value),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            FbxProp::S(value) => Some(value),
            _ => None,
        }
    }

    fn numbers(&self) -> Option<Vec<f64>> {
        match self {
            FbxProp::IArray(values) => Some(values.iter().map(|value| *value as f64).collect()),
            FbxProp::FArray(values) => Some(values.clone()),
            _ => None,
        }
    }
}

#[derive(Default, Clone, Debug)]
struct FbxNode {
    name: String,
    props: Vec<FbxProp>,
    children: Vec<FbxNode>,
}

impl FbxNode {
    fn child(&self, name: &str) -> Option<&FbxNode> {
        self.children.iter().find(|child| child.name == name)
    }

    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a FbxNode> {
        self.children.iter().filter(move |child| child.name == name)
    }
}

fn parse_fbx(bytes: &[u8]) -> Result<Geometry, String> {
    let root = if bytes.starts_with(b"Kaydara FBX Binary") {
        parse_fbx_binary(bytes)?
    } else {
        parse_fbx_ascii(bytes)?
    };
    fbx_geometry(&root)
}

fn parse_fbx_binary(bytes: &[u8]) -> Result<FbxNode, String> {
    if bytes.len() < 27 {
        return Err("the FBX file is truncated".to_string());
    }
    let version = u32::from_le_bytes(bytes[23..27].try_into().unwrap_or([0; 4]));
    if version < 7000 {
        return Err(format!(
            "FBX {version} is not supported · export FBX 7.x or use glTF/OBJ"
        ));
    }
    let mut root = FbxNode::default();
    let mut offset = 27;
    while offset + 13 <= bytes.len() {
        let end = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap_or([0; 4]));
        if end == 0 {
            break;
        }
        let (node, next) = read_fbx_binary_node(bytes, offset)?;
        root.children.push(node);
        if next <= offset {
            break;
        }
        offset = next;
    }
    Ok(root)
}

fn read_fbx_binary_node(bytes: &[u8], start: usize) -> Result<(FbxNode, usize), String> {
    if start + 13 > bytes.len() {
        return Err("the FBX node header is truncated".to_string());
    }
    let end = u32::from_le_bytes(bytes[start..start + 4].try_into().unwrap_or([0; 4])) as usize;
    let property_count =
        u32::from_le_bytes(bytes[start + 4..start + 8].try_into().unwrap_or([0; 4])) as usize;
    let property_bytes =
        u32::from_le_bytes(bytes[start + 8..start + 12].try_into().unwrap_or([0; 4])) as usize;
    let name_length = bytes[start + 12] as usize;
    if end <= start || end > bytes.len() {
        return Err("the FBX node has an invalid length".to_string());
    }
    let name_start = start + 13;
    let name_end = name_start + name_length;
    if name_end > end {
        return Err("the FBX node name is truncated".to_string());
    }
    let name = String::from_utf8_lossy(&bytes[name_start..name_end]).into_owned();

    let mut props = Vec::with_capacity(property_count);
    let mut cursor = name_end;
    for _ in 0..property_count {
        let (prop, next) = read_fbx_binary_property(bytes, cursor)?;
        if next > end || next <= cursor {
            return Err("the FBX property overruns its node".to_string());
        }
        props.push(prop);
        cursor = next;
    }
    let properties_end = (name_end + property_bytes).min(end);
    if cursor > properties_end {
        return Err("the FBX properties overrun their declared block".to_string());
    }
    let mut children = Vec::new();
    let mut offset = properties_end;
    while offset + 13 <= end {
        let child_end =
            u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap_or([0; 4])) as usize;
        if child_end == 0 {
            break;
        }
        let (child, next) = read_fbx_binary_node(bytes, offset)?;
        children.push(child);
        offset = next;
        if next > end {
            break;
        }
    }
    Ok((
        FbxNode {
            name,
            props,
            children,
        },
        end,
    ))
}

fn read_fbx_binary_property(bytes: &[u8], offset: usize) -> Result<(FbxProp, usize), String> {
    let Some(&kind) = bytes.get(offset) else {
        return Err("the FBX property is truncated".to_string());
    };
    let start = offset + 1;
    let read_u32 = |at: usize| -> Result<usize, String> {
        bytes
            .get(at..at + 4)
            .and_then(|value| value.try_into().ok())
            .map(u32::from_le_bytes)
            .map(|value| value as usize)
            .ok_or_else(|| "the FBX property is truncated".to_string())
    };
    match kind {
        b'Y' => {
            let value = bytes
                .get(start..start + 2)
                .map(|value| i16::from_le_bytes(value.try_into().unwrap_or([0; 2])))
                .ok_or_else(|| "the FBX property is truncated".to_string())?;
            Ok((FbxProp::I(value as i64), start + 2))
        }
        b'C' => {
            let value = *bytes
                .get(start)
                .ok_or_else(|| "the FBX property is truncated".to_string())?;
            Ok((FbxProp::Bool(value != 0), start + 1))
        }
        b'I' => {
            let value = bytes
                .get(start..start + 4)
                .map(|value| i32::from_le_bytes(value.try_into().unwrap_or([0; 4])))
                .ok_or_else(|| "the FBX property is truncated".to_string())?;
            Ok((FbxProp::I(value as i64), start + 4))
        }
        b'L' => {
            let value = bytes
                .get(start..start + 8)
                .map(|value| i64::from_le_bytes(value.try_into().unwrap_or([0; 8])))
                .ok_or_else(|| "the FBX property is truncated".to_string())?;
            Ok((FbxProp::I(value), start + 8))
        }
        b'F' => {
            let value = bytes
                .get(start..start + 4)
                .map(|value| f32::from_le_bytes(value.try_into().unwrap_or([0; 4])))
                .ok_or_else(|| "the FBX property is truncated".to_string())?;
            Ok((FbxProp::F(value as f64), start + 4))
        }
        b'D' => {
            let value = bytes
                .get(start..start + 8)
                .map(|value| f64::from_le_bytes(value.try_into().unwrap_or([0; 8])))
                .ok_or_else(|| "the FBX property is truncated".to_string())?;
            Ok((FbxProp::F(value), start + 8))
        }
        b'S' | b'R' => {
            let length = read_u32(start)?;
            let data_start = start + 4;
            let data_end = data_start + length;
            let value = bytes
                .get(data_start..data_end)
                .ok_or_else(|| "the FBX string is truncated".to_string())?;
            let text = String::from_utf8_lossy(value).into_owned();
            Ok((FbxProp::S(text), data_end))
        }
        b'f' | b'd' | b'l' | b'i' | b'b' | b'c' => {
            let length = read_u32(start)?;
            let encoding = read_u32(start + 4)?;
            let compressed_length = read_u32(start + 8)?;
            let data_start = start + 12;
            let element_size = match kind {
                b'f' | b'i' => 4,
                b'd' | b'l' => 8,
                _ => 1,
            };
            let raw_length = length
                .checked_mul(element_size)
                .ok_or_else(|| "the FBX array is too large".to_string())?;
            if raw_length > MAX_ARRAY_BYTES {
                return Err(format!(
                    "an FBX array declares {} MB · the limit is {} MB",
                    raw_length / (1024 * 1024),
                    MAX_ARRAY_BYTES / (1024 * 1024)
                ));
            }
            let payload = if encoding == 1 {
                let end = data_start + compressed_length;
                let compressed = bytes
                    .get(data_start..end)
                    .ok_or_else(|| "the FBX array is truncated".to_string())?;
                let payload =
                    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(compressed, raw_length)
                        .map_err(|error| format!("could not decompress an FBX array: {error:?}"))?;
                if payload.len() != raw_length {
                    return Err(format!(
                        "an FBX array decoded to {} bytes but declares {raw_length}",
                        payload.len()
                    ));
                }
                payload
            } else {
                let end = data_start + raw_length;
                bytes
                    .get(data_start..end)
                    .ok_or_else(|| "the FBX array is truncated".to_string())?
                    .to_vec()
            };
            let next = data_start
                + if encoding == 1 {
                    compressed_length
                } else {
                    raw_length
                };
            let prop = match kind {
                b'f' => FbxProp::FArray(
                    payload
                        .chunks_exact(4)
                        .map(|value| f32::from_le_bytes(value.try_into().unwrap_or([0; 4])) as f64)
                        .collect(),
                ),
                b'd' => FbxProp::FArray(
                    payload
                        .chunks_exact(8)
                        .map(|value| f64::from_le_bytes(value.try_into().unwrap_or([0; 8])))
                        .collect(),
                ),
                b'l' => FbxProp::IArray(
                    payload
                        .chunks_exact(8)
                        .map(|value| i64::from_le_bytes(value.try_into().unwrap_or([0; 8])))
                        .collect(),
                ),
                b'i' => FbxProp::IArray(
                    payload
                        .chunks_exact(4)
                        .map(|value| i32::from_le_bytes(value.try_into().unwrap_or([0; 4])) as i64)
                        .collect(),
                ),
                _ => FbxProp::IArray(payload.into_iter().map(i64::from).collect()),
            };
            Ok((prop, next))
        }
        other => Err(format!("unknown FBX property type '{}'", other as char)),
    }
}

// ---- ASCII FBX -------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum AsciiToken {
    Ident(String),
    Number(f64),
    String(String),
    Colon,
    Comma,
    Open,
    Close,
    Star,
    Newline,
}

fn parse_fbx_ascii(bytes: &[u8]) -> Result<FbxNode, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "the FBX file is neither binary FBX nor UTF-8 ASCII FBX".to_string())?;
    let tokens = tokenize_fbx_ascii(text)?;
    let mut parser = AsciiParser { tokens, index: 0 };
    parser.parse_block(false).map(|nodes| FbxNode {
        name: String::new(),
        props: Vec::new(),
        children: nodes,
    })
}

struct AsciiParser {
    tokens: Vec<AsciiToken>,
    index: usize,
}

impl AsciiParser {
    fn peek(&self) -> Option<&AsciiToken> {
        self.tokens.get(self.index)
    }

    fn next(&mut self) -> Option<AsciiToken> {
        let token = self.tokens.get(self.index).cloned();
        if token.is_some() {
            self.index += 1;
        }
        token
    }

    fn parse_block(&mut self, in_brace: bool) -> Result<Vec<FbxNode>, String> {
        let mut nodes = Vec::new();
        loop {
            match self.peek() {
                None => break,
                Some(AsciiToken::Newline) => {
                    self.index += 1;
                }
                Some(AsciiToken::Close) => {
                    self.index += 1;
                    if in_brace {
                        break;
                    }
                }
                Some(AsciiToken::Ident(_)) => {
                    let Some(AsciiToken::Ident(name)) = self.next() else {
                        break;
                    };
                    // A stray word without a colon is not a node; skip it.
                    if self.peek() != Some(&AsciiToken::Colon) {
                        continue;
                    }
                    self.index += 1;
                    nodes.push(self.parse_node(name)?);
                }
                Some(_) => {
                    self.index += 1;
                }
            }
        }
        Ok(nodes)
    }

    fn parse_node(&mut self, name: String) -> Result<FbxNode, String> {
        let mut node = FbxNode {
            name,
            props: Vec::new(),
            children: Vec::new(),
        };
        loop {
            match self.peek().cloned() {
                None | Some(AsciiToken::Newline) | Some(AsciiToken::Close) => break,
                Some(AsciiToken::Open) => {
                    self.index += 1;
                    node.children = self.parse_block(true)?;
                    break;
                }
                Some(AsciiToken::Star) => {
                    self.index += 1;
                    let _count = self.next();
                    if self.peek() == Some(&AsciiToken::Open) {
                        self.index += 1;
                        node.props.push(self.parse_ascii_array()?);
                    }
                }
                Some(AsciiToken::Comma) | Some(AsciiToken::Colon) => self.index += 1,
                Some(AsciiToken::Ident(value)) => {
                    self.index += 1;
                    // `a:` inside an array block, or an unquoted string.
                    if self.peek() == Some(&AsciiToken::Colon) {
                        self.index += 1;
                    }
                    node.props.push(FbxProp::S(value));
                }
                Some(AsciiToken::String(value)) => {
                    self.index += 1;
                    node.props.push(FbxProp::S(value));
                }
                Some(AsciiToken::Number(value)) => {
                    self.index += 1;
                    if value.fract() == 0.0 && value.abs() < 9e15 {
                        node.props.push(FbxProp::I(value as i64));
                    } else {
                        node.props.push(FbxProp::F(value));
                    }
                }
            }
        }
        Ok(node)
    }

    fn parse_ascii_array(&mut self) -> Result<FbxProp, String> {
        let mut integers = Vec::new();
        let mut floats = Vec::new();
        let mut all_integers = true;
        loop {
            match self.next() {
                None => break,
                Some(AsciiToken::Close) => break,
                Some(AsciiToken::Number(value)) => {
                    if value.fract() != 0.0 || value.abs() >= 9e15 {
                        all_integers = false;
                    }
                    integers.push(value as i64);
                    floats.push(value);
                }
                Some(AsciiToken::Ident(_)) | Some(AsciiToken::Colon) | Some(AsciiToken::Comma) => {}
                Some(AsciiToken::Newline) => {}
                Some(AsciiToken::Open) => {}
                Some(AsciiToken::Star) => {}
                Some(AsciiToken::String(_)) => {}
            }
        }
        Ok(if all_integers {
            FbxProp::IArray(integers)
        } else {
            FbxProp::FArray(floats)
        })
    }
}

fn tokenize_fbx_ascii(text: &str) -> Result<Vec<AsciiToken>, String> {
    let characters: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        match character {
            ';' => {
                while index < characters.len() && characters[index] != '\n' {
                    index += 1;
                }
            }
            '\r' => index += 1,
            '\n' => {
                tokens.push(AsciiToken::Newline);
                index += 1;
            }
            ' ' | '\t' => index += 1,
            ':' => {
                tokens.push(AsciiToken::Colon);
                index += 1;
            }
            ',' => {
                tokens.push(AsciiToken::Comma);
                index += 1;
            }
            '{' => {
                tokens.push(AsciiToken::Open);
                index += 1;
            }
            '}' => {
                tokens.push(AsciiToken::Close);
                index += 1;
            }
            '*' => {
                tokens.push(AsciiToken::Star);
                index += 1;
            }
            '"' => {
                index += 1;
                let mut value = String::new();
                while index < characters.len() {
                    let current = characters[index];
                    index += 1;
                    if current == '"' {
                        break;
                    }
                    if current == '\\' && index < characters.len() {
                        value.push(characters[index]);
                        index += 1;
                    } else {
                        value.push(current);
                    }
                }
                tokens.push(AsciiToken::String(value));
            }
            '-' | '+' | '0'..='9' | '.' => {
                let start = index;
                index += 1;
                while index < characters.len()
                    && (characters[index].is_ascii_digit()
                        || matches!(characters[index], '.' | 'e' | 'E' | '-' | '+'))
                {
                    // Stop at a minus that is not part of the exponent.
                    if matches!(characters[index], '-' | '+')
                        && !matches!(characters[index - 1], 'e' | 'E')
                    {
                        break;
                    }
                    index += 1;
                }
                let value: String = characters[start..index].iter().collect();
                let parsed = value
                    .parse::<f64>()
                    .map_err(|_| format!("invalid number `{value}` in the FBX file"))?;
                tokens.push(AsciiToken::Number(parsed));
            }
            _ => {
                let start = index;
                while index < characters.len()
                    && (characters[index].is_ascii_alphanumeric()
                        || matches!(characters[index], '_' | '-' | '.' | '|'))
                {
                    index += 1;
                }
                let value: String = characters[start..index].iter().collect();
                if value.is_empty() {
                    index += 1;
                } else {
                    tokens.push(AsciiToken::Ident(value));
                }
            }
        }
    }
    Ok(tokens)
}

// ---- FBX mesh extraction ---------------------------------------------------

fn fbx_geometry(root: &FbxNode) -> Result<Geometry, String> {
    let objects = root.child("Objects");
    let Some(objects) = objects else {
        return Err("the FBX file has no Objects section".to_string());
    };

    let geometries: Vec<&FbxNode> = objects.children_named("Geometry").collect();
    if geometries.is_empty() {
        return Err("the FBX file has no mesh geometry".to_string());
    }

    // Model transforms, resolved through the Connections section.
    let mut models: HashMap<i64, &FbxNode> = HashMap::new();
    for model in objects.children_named("Model") {
        if let Some(id) = model.props.first().and_then(FbxProp::as_i64) {
            models.insert(id, model);
        }
    }
    let mut parents: HashMap<i64, i64> = HashMap::new();
    let mut geometry_models: HashMap<i64, Vec<i64>> = HashMap::new();
    if let Some(connections) = root.child("Connections") {
        for connection in connections.children_named("C") {
            if connection.props.len() < 3 {
                continue;
            }
            let kind = connection.props[0].as_str().unwrap_or_default();
            if kind != "OO" {
                continue;
            }
            let (Some(child), Some(parent)) =
                (connection.props[1].as_i64(), connection.props[2].as_i64())
            else {
                continue;
            };
            if !models.contains_key(&parent) {
                continue;
            }
            if models.contains_key(&child) {
                parents.insert(child, parent);
            } else {
                // A mesh can be instanced by several models. Keep every parent
                // so the mesh is emitted once per instance instead of silently
                // collapsing to the first transform.
                let instances = geometry_models.entry(child).or_default();
                if !instances.contains(&parent) {
                    instances.push(parent);
                }
            }
        }
    }

    let world = |model_id: i64| -> Mat4 {
        let mut matrix = Mat4::IDENTITY;
        let mut current = Some(model_id);
        let mut depth = 0;
        while let Some(id) = current {
            if depth > 32 {
                break;
            }
            depth += 1;
            if let Some(model) = models.get(&id) {
                matrix = fbx_model_transform(model) * matrix;
            }
            current = parents.get(&id).copied();
        }
        matrix
    };

    let mut out = Geometry::new();
    for geometry in geometries {
        let id = geometry.props.first().and_then(FbxProp::as_i64);
        let instances: Vec<Mat4> = id
            .and_then(|id| geometry_models.get(&id))
            .map(|models| models.iter().map(|model| world(*model)).collect())
            .unwrap_or_default();
        if instances.is_empty() {
            out.append(&fbx_mesh(geometry, Mat4::IDENTITY)?);
        } else {
            for transform in instances {
                out.append(&fbx_mesh(geometry, transform)?);
            }
        }
    }
    if out.tri_count() == 0 {
        return Err("the FBX file has no polygon faces".to_string());
    }
    Ok(out)
}

fn fbx_model_transform(model: &FbxNode) -> Mat4 {
    let translation = fbx_property_vec3(model, "Lcl Translation").unwrap_or(Vec3::ZERO);
    let rotation = fbx_property_vec3(model, "Lcl Rotation").unwrap_or(Vec3::ZERO);
    let scaling = fbx_property_vec3(model, "Lcl Scaling").unwrap_or(Vec3::ONE);
    // A false (or absent) RotationActive means the rotation order and
    // pre/post rotations are stale data and must not affect the node. This
    // matches the FBX SDK default and Blender's importer.
    let rotation_active = fbx_property_bool(model, "RotationActive").unwrap_or(false);
    let pre_rotation = if rotation_active {
        fbx_property_vec3(model, "PreRotation").unwrap_or(Vec3::ZERO)
    } else {
        Vec3::ZERO
    };
    let post_rotation = if rotation_active {
        fbx_property_vec3(model, "PostRotation").unwrap_or(Vec3::ZERO)
    } else {
        Vec3::ZERO
    };
    let rotation_order = if rotation_active {
        fbx_property_i(model, "RotationOrder").unwrap_or(0)
    } else {
        0
    };
    let rotation_pivot = fbx_property_vec3(model, "RotationPivot").unwrap_or(Vec3::ZERO);
    let rotation_offset = fbx_property_vec3(model, "RotationOffset").unwrap_or(Vec3::ZERO);
    let scaling_pivot = fbx_property_vec3(model, "ScalingPivot").unwrap_or(Vec3::ZERO);
    let scaling_offset = fbx_property_vec3(model, "ScalingOffset").unwrap_or(Vec3::ZERO);
    let geometric_translation =
        fbx_property_vec3(model, "GeometricTranslation").unwrap_or(Vec3::ZERO);
    let geometric_rotation = fbx_property_vec3(model, "GeometricRotation").unwrap_or(Vec3::ZERO);
    let geometric_scaling = fbx_property_vec3(model, "GeometricScaling").unwrap_or(Vec3::ONE);

    let degrees = |value: Vec3| {
        Vec3::new(
            value.x.to_radians(),
            value.y.to_radians(),
            value.z.to_radians(),
        )
    };
    // FBX Euler orders are extrinsic (Rz * Ry * Rx for XYZ); glam's plain
    // variants are intrinsic and would flip multi-axis models.
    let order = match rotation_order {
        1 => EulerRot::XZYEx,
        2 => EulerRot::YZXEx,
        3 => EulerRot::YXZEx,
        4 => EulerRot::ZXYEx,
        5 => EulerRot::ZYXEx,
        _ => EulerRot::XYZEx,
    };
    let quat = |value: Vec3| {
        let value = degrees(value);
        Quat::from_euler(order, value.x, value.y, value.z)
    };
    let xyz = |value: Vec3| {
        let value = degrees(value);
        Quat::from_euler(EulerRot::XYZEx, value.x, value.y, value.z)
    };
    let rotation = quat(rotation);
    let pre = xyz(pre_rotation);
    let post = xyz(post_rotation);
    // FBX's object transform is the pivot/offset sandwich, then the
    // geometric transform that moves the mesh inside the model.
    let geometric = Mat4::from_translation(geometric_translation)
        * Mat4::from_quat(xyz(geometric_rotation))
        * Mat4::from_scale(geometric_scaling);
    Mat4::from_translation(translation)
        * Mat4::from_translation(rotation_offset)
        * Mat4::from_translation(rotation_pivot)
        * Mat4::from_quat(pre)
        * Mat4::from_quat(rotation)
        * Mat4::from_quat(post.inverse())
        * Mat4::from_translation(-rotation_pivot)
        * Mat4::from_translation(scaling_offset)
        * Mat4::from_translation(scaling_pivot)
        * Mat4::from_scale(scaling)
        * Mat4::from_translation(-scaling_pivot)
        * geometric
}

fn fbx_property_bool(node: &FbxNode, name: &str) -> Option<bool> {
    if let Some(properties) = node.child("Properties70") {
        for property in properties.children_named("P") {
            if property.props.first().and_then(FbxProp::as_str) != Some(name) {
                continue;
            }
            if let Some(value) = property.props.iter().rev().find_map(FbxProp::as_i64) {
                return Some(value != 0);
            }
        }
    }
    fbx_node_numbers(node.child(name)?)?
        .first()
        .map(|value| *value != 0.0)
}

fn fbx_property_i(node: &FbxNode, name: &str) -> Option<i64> {
    if let Some(properties) = node.child("Properties70") {
        for property in properties.children_named("P") {
            if property.props.first().and_then(FbxProp::as_str) != Some(name) {
                continue;
            }
            if let Some(value) = property.props.iter().rev().find_map(FbxProp::as_i64) {
                return Some(value);
            }
        }
    }
    fbx_node_numbers(node.child(name)?)?
        .first()
        .map(|value| *value as i64)
}

/// FBX writes transforms in `Properties70` (`P: "Lcl Translation", ..., x,y,z`),
/// and some exporters also include a direct `Lcl Translation: *3 {}` node.
fn fbx_property_vec3(node: &FbxNode, name: &str) -> Option<Vec3> {
    if let Some(properties) = node.child("Properties70") {
        for property in properties.children_named("P") {
            if property.props.first().and_then(FbxProp::as_str) != Some(name) {
                continue;
            }
            let values: Vec<f64> = property.props.iter().filter_map(FbxProp::as_f64).collect();
            if values.len() >= 3 {
                let vector = Vec3::new(
                    values[values.len() - 3] as f32,
                    values[values.len() - 2] as f32,
                    values[values.len() - 1] as f32,
                );
                if vector.is_finite() {
                    return Some(vector);
                }
            }
        }
    }
    let direct = node.child(name)?;
    let numbers = fbx_node_numbers(direct)?;
    if numbers.len() < 3 {
        return None;
    }
    let vector = Vec3::new(numbers[0] as f32, numbers[1] as f32, numbers[2] as f32);
    vector.is_finite().then_some(vector)
}

/// An array can be a binary property on the node itself or an `a:` child node
/// in ASCII FBX.
fn fbx_node_numbers(node: &FbxNode) -> Option<Vec<f64>> {
    if let Some(values) = node.props.iter().find_map(FbxProp::numbers) {
        return Some(values);
    }
    node.children
        .iter()
        .find_map(|child| child.props.iter().find_map(FbxProp::numbers))
}

fn fbx_node_string(node: &FbxNode, name: &str) -> Option<String> {
    if let Some(value) = node
        .props
        .iter()
        .find_map(FbxProp::as_str)
        .filter(|_| node.name == name)
    {
        return Some(value.to_string());
    }
    node.child(name).and_then(|child| {
        child
            .props
            .iter()
            .find_map(FbxProp::as_str)
            .map(str::to_string)
    })
}

fn fbx_mesh(node: &FbxNode, transform: Mat4) -> Result<Geometry, String> {
    let vertices = fbx_array(node, "Vertices")
        .ok_or_else(|| "an FBX mesh has no Vertices array".to_string())?;
    let polygons: Vec<i64> = fbx_array(node, "PolygonVertexIndex")
        .ok_or_else(|| "an FBX mesh has no PolygonVertexIndex array".to_string())?
        .into_iter()
        .map(|value| value as i64)
        .collect();
    if vertices.len() % 3 != 0 {
        return Err("the FBX Vertices array is not a multiple of three".to_string());
    }
    let points: Vec<Vec3> = vertices
        .chunks_exact(3)
        .map(|point| Vec3::new(point[0] as f32, point[1] as f32, point[2] as f32))
        .collect();

    let normals = node
        .child("LayerElementNormal")
        .and_then(|layer| fbx_array(layer, "Normals"));
    let normal_mapping = node
        .child("LayerElementNormal")
        .and_then(|layer| fbx_node_string(layer, "MappingInformationType"))
        .unwrap_or_else(|| "ByPolygonVertex".to_string());
    let normal_reference = node
        .child("LayerElementNormal")
        .and_then(|layer| fbx_node_string(layer, "ReferenceInformationType"))
        .unwrap_or_else(|| "Direct".to_string());
    let normal_indices = node
        .child("LayerElementNormal")
        .and_then(|layer| fbx_array(layer, "NormalsIndex"));

    let normal_at = |corner: usize, vertex: usize, polygon: usize| -> Option<Vec3> {
        let normals = normals.as_ref()?;
        let index = match normal_mapping.as_str() {
            "ByVertice" | "ByVertex" => vertex,
            "ByPolygon" => polygon,
            "AllSame" => 0,
            _ => corner,
        };
        let index = if normal_reference == "IndexToDirect" {
            *normal_indices.as_ref()?.get(index)? as usize
        } else {
            index
        };
        let values = normals.get(index * 3..index * 3 + 3)?;
        Some(Vec3::new(
            values[0] as f32,
            values[1] as f32,
            values[2] as f32,
        ))
    };

    let mut geometry = Geometry::with_capacity(points.len(), polygons.len());
    let mut polygon: Vec<u32> = Vec::new();
    let mut corner = 0usize;
    let mut polygon_index = 0usize;
    for &encoded in &polygons {
        let last = encoded < 0;
        let index = if last {
            (-encoded - 1) as usize
        } else {
            encoded as usize
        };
        if index >= points.len() {
            return Err("the FBX PolygonVertexIndex points past the vertex list".to_string());
        }
        polygon.push(index as u32);
        if last {
            if polygon.len() >= 3 {
                let first_corner = corner;
                corner += polygon.len();
                for i in 1..polygon.len() - 1 {
                    let corners = [polygon[0], polygon[i], polygon[i + 1]];
                    add_fbx_triangle(
                        &mut geometry,
                        &points,
                        corners,
                        [first_corner, first_corner + i, first_corner + i + 1],
                        polygon_index,
                        &normal_at,
                    );
                }
            }
            polygon.clear();
            polygon_index += 1;
        }
    }

    if geometry.tri_count() == 0 {
        return Err("the FBX mesh has no triangles".to_string());
    }
    let mut geometry = geometry.transformed(transform, Vec3::ONE);
    if normals.is_none() {
        geometry.compute_normals();
    }
    Ok(geometry)
}

fn add_fbx_triangle(
    geometry: &mut Geometry,
    points: &[Vec3],
    corners: [u32; 3],
    corner_indices: [usize; 3],
    polygon: usize,
    normal_at: &impl Fn(usize, usize, usize) -> Option<Vec3>,
) {
    let positions = [
        points[corners[0] as usize],
        points[corners[1] as usize],
        points[corners[2] as usize],
    ];
    let face = (positions[1] - positions[0])
        .cross(positions[2] - positions[0])
        .normalize_or_zero();
    if face == Vec3::ZERO {
        return;
    }
    let mut normals = [
        normal_at(corner_indices[0], corners[0] as usize, polygon)
            .unwrap_or(face)
            .normalize_or(face),
        normal_at(corner_indices[1], corners[1] as usize, polygon)
            .unwrap_or(face)
            .normalize_or(face),
        normal_at(corner_indices[2], corners[2] as usize, polygon)
            .unwrap_or(face)
            .normalize_or(face),
    ];
    // FBX exports occasionally carry normals with the opposite orientation to
    // the polygon order. Keep both in agreement so lighting stays predictable.
    if face.dot(normals[0] + normals[1] + normals[2]) < 0.0 {
        normals[0] = -normals[0];
        normals[1] = -normals[1];
        normals[2] = -normals[2];
    }
    let base = geometry.point_count() as u32;
    for (position, normal) in positions.into_iter().zip(normals) {
        geometry.add_point(position, normal, Vec3::ONE, 1.0);
    }
    geometry.add_tri(base, base + 1, base + 2);
}

/// Find an array stored either as a binary property or as an ASCII `a:` child.
fn fbx_array(node: &FbxNode, name: &str) -> Option<Vec<f64>> {
    if let Some(child) = node.child(name) {
        return fbx_node_numbers(child);
    }
    // Binary FBX stores `Vertices` and `PolygonVertexIndex` as unnamed
    // properties on the Geometry node itself. Vertices are doubles and the
    // polygon index array is 32-bit integers, which identifies them reliably.
    match name {
        "Vertices" => node.props.iter().find_map(|prop| match prop {
            FbxProp::FArray(values) => Some(values.clone()),
            _ => None,
        }),
        "PolygonVertexIndex" => node.props.iter().find_map(|prop| match prop {
            FbxProp::IArray(values) => Some(values.iter().map(|value| *value as f64).collect()),
            _ => None,
        }),
        _ => node.props.iter().find_map(FbxProp::numbers),
    }
}

// ---- base64 and inline model references ------------------------------------

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Decode a browser model reference: `data:application/octet-stream;name=mesh.bgeo.sc;base64,...`.
/// The optional `name` parameter supplies the extension so the right importer
/// is chosen; without it the magic bytes identify a bgeo payload.
fn decode_inline_model(reference: &str) -> Result<(Format, Vec<u8>), String> {
    let rest = reference
        .strip_prefix("data:")
        .ok_or_else(|| "an inline model reference must start with data:".to_string())?;
    let (meta, payload) = rest
        .split_once(',')
        .ok_or_else(|| "an inline model reference has no payload".to_string())?;
    let mut name = String::new();
    let mut base64 = false;
    for part in meta.split(';') {
        if part.eq_ignore_ascii_case("base64") {
            base64 = true;
        } else if let Some(value) = part.strip_prefix("name=") {
            name = percent_decode(value);
        }
    }
    if !base64 {
        return Err("an inline model reference must be base64 encoded".to_string());
    }
    let bytes = decode_base64(payload)
        .ok_or_else(|| "the inline model base64 payload is invalid".to_string())?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!(
            "the inline model is {:.1} MB · the importer limit is {} MB",
            bytes.len() as f64 / (1024.0 * 1024.0),
            MAX_FILE_BYTES / (1024 * 1024)
        ));
    }
    let format = Format::from_path(&name).or_else(|| {
        if bytes.starts_with(&[0x1f, 0x8b]) {
            Some(Format::BgeoSc)
        } else if bytes.starts_with(&crate::bgeo::MAGIC) {
            Some(Format::Bgeo)
        } else if bytes.starts_with(crate::pointcloud::PCF_MAGIC) {
            Some(Format::Pcf)
        } else if bytes.starts_with(b"ply\n") || bytes.starts_with(b"ply\r\n") {
            Some(Format::Ply)
        } else {
            None
        }
    });
    let format = format.ok_or_else(|| {
        format!(
            "inline model {} has no supported extension · use {FORMAT_HINT}",
            if name.is_empty() { "(unnamed)" } else { &name }
        )
    })?;
    Ok((format, bytes))
}

fn decode_data_uri(uri: &str) -> Result<Vec<u8>, String> {
    let payload = uri
        .split_once(',')
        .map(|(_, payload)| payload)
        .ok_or_else(|| "a glTF data URI has no payload".to_string())?;
    if !uri.contains(";base64") {
        return Ok(payload.as_bytes().to_vec());
    }
    decode_base64(payload).ok_or_else(|| "a glTF data URI has invalid base64".to_string())
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut output = Vec::with_capacity(text.len() * 3 / 4);
    let mut accumulator = 0u32;
    let mut bits = 0u8;
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        accumulator = (accumulator << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((accumulator >> bits) as u8);
        }
    }
    Some(output)
}

/// Parse ASCII USD. Every `def Mesh` with a `points` array and
/// `faceVertexIndices` becomes part of one detail; `faceVertexCounts` fans the
/// polygons into triangles. Transforms, materials and the prim hierarchy are
/// ignored, as with the other importers.
fn parse_usda(bytes: &[u8]) -> Result<Geometry, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "the USD file is not ASCII (.usda) text".to_string())?;
    let mut out = Geometry::new();
    let mut found = false;
    for (start, _) in text.match_indices("def Mesh") {
        let Some(block) = text[start..].split("def Mesh").nth(1) else {
            continue;
        };
        let Some(points) = usda_points(block, "points") else {
            continue;
        };
        let Some(indices) = usda_ints(block, "faceVertexIndices") else {
            continue;
        };
        if points.is_empty() || indices.is_empty() {
            continue;
        }
        found = true;
        let base = out.point_count() as u32;
        for position in &points {
            out.add_point(*position, Vec3::Y, Vec3::ONE, 1.0);
        }
        let counts = usda_ints(block, "faceVertexCounts")
            .filter(|counts| !counts.is_empty())
            .unwrap_or_else(|| vec![3; indices.len() / 3]);
        let mut cursor = 0usize;
        for count in counts {
            let count = count.max(0) as usize;
            let Some(face) = indices.get(cursor..cursor + count) else {
                break;
            };
            if count >= 3 {
                for corner in 1..count - 1 {
                    out.add_tri(
                        base + face[0] as u32,
                        base + face[corner] as u32,
                        base + face[corner + 1] as u32,
                    );
                }
            }
            cursor += count;
        }
    }
    if !found {
        return Err("no UsdGeom Mesh with points and faceVertexIndices was found".to_string());
    }
    out.compute_normals();
    Ok(out)
}

/// The text between the `[` after `key` and its matching `]`.
fn usda_array<'a>(block: &'a str, key: &str) -> Option<&'a str> {
    let start = block.find(key)?;
    let rest = &block[start + key.len()..];
    let open = rest.find('[')?;
    let body = &rest[open + 1..];
    let mut depth = 0usize;
    for (index, character) in body.char_indices() {
        match character {
            '[' | '(' => depth += 1,
            ']' if depth == 0 => return Some(&body[..index]),
            ']' | ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

fn usda_numbers(body: &str) -> Vec<f32> {
    body.split(|character: char| {
        character == ',' || character == '(' || character == ')' || character.is_whitespace()
    })
    .filter(|token| !token.is_empty())
    .filter_map(|token| token.parse::<f32>().ok())
    .collect()
}

fn usda_points(block: &str, key: &str) -> Option<Vec<Vec3>> {
    let numbers = usda_numbers(usda_array(block, key)?);
    Some(
        numbers
            .chunks_exact(3)
            .map(|triple| Vec3::new(triple[0], triple[1], triple[2]))
            .collect(),
    )
}

fn usda_ints(block: &str, key: &str) -> Option<Vec<i32>> {
    let body = usda_array(block, key)?;
    Some(
        body.split(|character: char| character == ',' || character.is_whitespace())
            .filter(|token| !token.is_empty())
            .filter_map(|token| token.parse::<i32>().ok())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_usd_meshes_import_and_fan_triangulate() {
        let text = r#"#usda 1.0
(
    defaultPrim = "Root"
)

def Xform "Root"
{
    def Mesh "Plane"
    {
        int[] faceVertexCounts = [4, 3]
        int[] faceVertexIndices = [0, 1, 3, 2, 0, 2, 1]
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0), (1, 1, 0)]
    }
}
"#;
        let geometry = load(text.as_bytes(), Format::Usd, None).expect("parse usda");
        assert_eq!(geometry.point_count(), 4);
        assert_eq!(geometry.tri_count(), 3, "a quad becomes two triangles");
        assert!(geometry.positions.contains(&Vec3::new(1.0, 1.0, 0.0)));
        assert_eq!(Format::from_path("model.usda"), Some(Format::Usd));
        assert!(load(b"#usda 1.0", Format::Usd, None).is_err());
    }

    fn base64(bytes: &[u8]) -> String {
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b = [
                chunk[0],
                chunk.get(1).copied().unwrap_or(0),
                chunk.get(2).copied().unwrap_or(0),
            ];
            let value = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            out.push(ALPHABET[(value >> 18) as usize & 63] as char);
            out.push(ALPHABET[(value >> 12) as usize & 63] as char);
            out.push(if chunk.len() > 1 {
                ALPHABET[(value >> 6) as usize & 63] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                ALPHABET[value as usize & 63] as char
            } else {
                '='
            });
        }
        out
    }

    fn triangle_buffer() -> Vec<u8> {
        let mut bytes = Vec::new();
        for value in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for index in [0u16, 1, 2] {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
        bytes
    }

    fn gltf_json(buffer_uri: Option<String>, buffer_length: usize) -> String {
        let uri = buffer_uri
            .map(|uri| format!(",\"uri\":\"{uri}\""))
            .unwrap_or_default();
        format!(
            r#"{{"asset":{{"version":"2.0"}},
            "scene":0,"scenes":[{{"nodes":[0]}}],
            "nodes":[{{"mesh":0,"translation":[1.0,2.0,3.0]}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
            "accessors":[
              {{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
              {{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}}
            ],
            "bufferViews":[
              {{"buffer":0,"byteOffset":0,"byteLength":36}},
              {{"buffer":0,"byteOffset":36,"byteLength":6}}
            ],
            "buffers":[{{"byteLength":{buffer_length}{uri}}}]}}"#
        )
    }

    #[test]
    fn reads_stl_ascii_and_binary() {
        let ascii = "solid t\nfacet normal 0 0 1\n outer loop\n  vertex 0 0 0\n  vertex 1 0 0\n  vertex 0 1 0\n endloop\nendfacet\nendsolid t\n";
        let geometry = parse_stl(ascii.as_bytes()).expect("ascii STL");
        assert_eq!(geometry.tri_count(), 1);
        assert_eq!(geometry.point_count(), 3);
        assert!((geometry.normals[0] - Vec3::Z).length() < 1e-5);

        let mut binary = vec![0u8; 80];
        binary.extend_from_slice(&1u32.to_le_bytes());
        for value in [0.0f32, 0.0, 1.0] {
            binary.extend_from_slice(&value.to_le_bytes());
        }
        for point in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for value in point {
                binary.extend_from_slice(&value.to_le_bytes());
            }
        }
        binary.extend_from_slice(&0u16.to_le_bytes());
        let geometry = parse_stl(&binary).expect("binary STL");
        assert_eq!(geometry.tri_count(), 1);
        assert_eq!(geometry.bounds().max, Vec3::new(1.0, 1.0, 0.0));
    }

    #[test]
    fn reads_gltf_with_embedded_buffer_and_node_transform() {
        let buffer = triangle_buffer();
        let uri = format!("data:application/octet-stream;base64,{}", base64(&buffer));
        let json = gltf_json(Some(uri), buffer.len());
        let geometry = parse_gltf(json.as_bytes(), None).expect("embedded glTF");
        assert_eq!(geometry.tri_count(), 1);
        assert_eq!(geometry.point_count(), 3);
        assert_eq!(geometry.bounds().max, Vec3::new(2.0, 3.0, 3.0));
        assert_eq!(geometry.normals[0], Vec3::Z);
    }

    #[test]
    fn reads_glb_and_gltf_without_normals() {
        let buffer = triangle_buffer();
        let json = gltf_json(None, buffer.len());
        let mut json_bytes = json.into_bytes();
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let mut bin = buffer;
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut glb = b"glTF".to_vec();
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&bin);
        let geometry = parse_gltf(&glb, None).expect("GLB");
        assert_eq!(geometry.tri_count(), 1);
        assert!((geometry.normals[0] - Vec3::Z).length() < 1e-5);
    }

    #[test]
    fn rejects_a_gltf_accessor_that_overruns_its_buffer() {
        let buffer = triangle_buffer();
        let uri = format!("data:application/octet-stream;base64,{}", base64(&buffer));
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
            "nodes":[{{"mesh":0}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":1000000,"type":"VEC3"}}],
            "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}}],
            "buffers":[{{"byteLength":{},"uri":"{uri}"}}]}}"#,
            buffer.len()
        );
        let error = parse_gltf(json.as_bytes(), None).expect_err("overrun accessor");
        assert!(
            error.contains("past the end") || error.contains("too large"),
            "{error}"
        );
    }

    #[test]
    fn repairs_zero_gltf_normals() {
        let mut buffer = triangle_buffer();
        buffer.extend_from_slice(&[0u8; 36]); // three zero NORMAL rows
        let uri = format!("data:application/octet-stream;base64,{}", base64(&buffer));
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
            "nodes":[{{"mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":2}},"indices":1}}]}}],
            "accessors":[
              {{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
              {{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}},
              {{"bufferView":2,"componentType":5126,"count":3,"type":"VEC3"}}
            ],
            "bufferViews":[
              {{"buffer":0,"byteOffset":0,"byteLength":36}},
              {{"buffer":0,"byteOffset":36,"byteLength":6}},
              {{"buffer":0,"byteOffset":42,"byteLength":36}}
            ],
            "buffers":[{{"byteLength":{},"uri":"{uri}"}}]}}"#,
            buffer.len()
        );
        let geometry = parse_gltf(json.as_bytes(), None).expect("zero normals");
        assert_eq!(geometry.tri_count(), 1);
        assert!(geometry.normals.iter().all(|normal| normal.is_finite()));
        assert!(geometry.normals.iter().all(|normal| normal.length() > 0.9));
    }

    #[test]
    fn reads_ascii_fbx_mesh_with_normals_and_model_offset() {
        let fbx = r#"
; FBX 7.4.0 project file
Objects:  {
    Geometry: 100, "Geometry::Quad", "Mesh" {
        Vertices: *12 { a: 0,0,0,1,0,0,1,1,0,0,1,0 }
        PolygonVertexIndex: *4 { a: 0,1,2,-4 }
        LayerElementNormal: 0 {
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "Direct"
            Normals: *12 { a: 0,0,1,0,0,1,0,0,1,0,0,1 }
        }
    }
    Model: 200, "Model::Quad", "Mesh" {
        Properties70:  {
            P: "Lcl Translation", "Lcl Translation", "", "A",0,2,0
        }
    }
}
Connections:  {
    C: "OO",100,200
}
"#;
        let geometry = parse_fbx(fbx.as_bytes()).expect("ASCII FBX");
        assert_eq!(geometry.tri_count(), 2);
        assert_eq!(geometry.point_count(), 6);
        assert_eq!(geometry.bounds().min, Vec3::new(0.0, 2.0, 0.0));
        assert_eq!(geometry.bounds().max, Vec3::new(1.0, 3.0, 0.0));
    }

    #[test]
    fn applies_fbx_rotation_order_and_pivot() {
        let rotate = |order: i64, pivot: &str, rotation: &str| {
            format!(
                r#"
Objects:  {{
    Geometry: 100, "Geometry::Tri", "Mesh" {{
        Vertices: *9 {{ a: 1,0,0,2,0,0,1,1,0 }}
        PolygonVertexIndex: *3 {{ a: 0,1,-3 }}
    }}
    Model: 200, "Model::Tri", "Mesh" {{
        Properties70:  {{
            P: "Lcl Rotation", "Lcl Rotation", "", "A",{rotation}
            P: "RotationOrder", "enum", "", "", {order}
            P: "RotationActive", "bool", "", "", 1
            {pivot}
        }}
    }}
}}
Connections:  {{
    C: "OO",100,200
}}
"#
            )
        };

        let rotated = parse_fbx(rotate(0, "", "0,0,90").as_bytes()).expect("rotated FBX");
        let bounds = rotated.bounds();
        assert!(
            (bounds.min - Vec3::new(-1.0, 1.0, 0.0)).length() < 1e-4,
            "rotated bounds {bounds:?}"
        );
        assert!(
            (bounds.max - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-4,
            "rotated bounds {bounds:?}"
        );

        // The pivot is at (10, 0, 0), so a 90-degree Z rotation moves the
        // triangle to x 9..10 and y -10..-9 instead of rotating about origin.
        let pivoted = parse_fbx(
            rotate(
                0,
                "P: \"RotationPivot\", \"RotationPivot\", \"\", \"A\",10,0,0",
                "0,0,90",
            )
            .as_bytes(),
        )
        .expect("pivoted FBX");
        let bounds = pivoted.bounds();
        assert!(
            (bounds.min - Vec3::new(9.0, -9.0, 0.0)).length() < 1e-4,
            "pivot bounds {bounds:?}"
        );
        assert!(
            (bounds.max - Vec3::new(10.0, -8.0, 0.0)).length() < 1e-4,
            "pivot bounds {bounds:?}"
        );

        // Golden multi-axis check: FBX XYZ is extrinsic, so Rx(90) then Rz(90)
        // sends (1, 1, 0) to (0, 1, 1). Intrinsic XYZ would send it to
        // (-1, 0, 1) instead.
        let golden = parse_fbx(rotate(0, "", "90,0,90").as_bytes()).expect("golden");
        assert!(
            golden
                .positions
                .iter()
                .any(|point| (*point - Vec3::new(0.0, 1.0, 1.0)).length() < 1e-4),
            "extrinsic XYZ result: {:?}",
            golden.positions
        );
        // This assertion is what fails if the code regresses to glam's
        // intrinsic `EulerRot::XYZ`: that convention sends the same point to
        // (-1, 0, 1).
        assert!(
            !golden
                .positions
                .iter()
                .any(|point| (*point - Vec3::new(-1.0, 0.0, 1.0)).length() < 1e-4),
            "intrinsic XYZ result must not appear: {:?}",
            golden.positions
        );

        let xyz = parse_fbx(rotate(0, "", "90,90,0").as_bytes()).expect("XYZ");
        let zyx = parse_fbx(rotate(5, "", "90,90,0").as_bytes()).expect("ZYX");
        assert!(
            (xyz.positions[0] - zyx.positions[0]).length() > 0.1,
            "RotationOrder must change the result"
        );
    }

    #[test]
    fn fbx_pre_post_and_geometric_rotations_use_xyz_order() {
        let model = |vertices: &str, properties: &str| {
            let source = format!(
                r#"
Objects:  {{
    Geometry: 100, "Geometry::Tri", "Mesh" {{
        Vertices: *9 {{ a: {vertices} }}
        PolygonVertexIndex: *3 {{ a: 0,1,-3 }}
    }}
    Model: 200, "Model::Tri", "Mesh" {{
        Properties70:  {{
            P: "Lcl Rotation", "Lcl Rotation", "", "A",0,0,0
            P: "RotationOrder", "enum", "", "", 5
            P: "RotationActive", "bool", "", "", 1
            {properties}
        }}
    }}
}}
Connections:  {{
    C: "OO",100,200
}}
"#
            );
            parse_fbx(source.as_bytes()).expect("FBX with an auxiliary rotation")
        };

        // PreRotation is fixed XYZ regardless of the model's rotation order.
        // The point is (1, 1, 0), so wrong-order/instrinsic XYZ would produce
        // (-1, 0, 1) instead of (0, 1, 1).
        let pre = model(
            "1,1,0,2,1,0,1,2,0",
            "P: \"PreRotation\", \"PreRotation\", \"\", \"A\",90,0,90",
        );
        assert!(
            (pre.positions[0] - Vec3::new(0.0, 1.0, 1.0)).length() < 1e-4,
            "PreRotation XYZEx: {:?}",
            pre.positions
        );

        // PostRotation is inverted and also fixed XYZ.
        let post = model(
            "0,1,1,1,1,1,0,2,1",
            "P: \"PostRotation\", \"PostRotation\", \"\", \"A\",90,0,90",
        );
        assert!(
            (post.positions[0] - Vec3::new(1.0, 1.0, 0.0)).length() < 1e-4,
            "PostRotation inverse XYZEx: {:?}",
            post.positions
        );

        // GeometricRotation is applied to the mesh inside the model and is
        // fixed XYZ as well.
        let geometric = model(
            "1,1,0,2,1,0,1,2,0",
            "P: \"GeometricRotation\", \"GeometricRotation\", \"\", \"A\",90,0,90",
        );
        assert!(
            (geometric.positions[0] - Vec3::new(0.0, 1.0, 1.0)).length() < 1e-4,
            "GeometricRotation XYZEx: {:?}",
            geometric.positions
        );
    }

    #[test]
    fn fbx_inactive_rotation_ignores_order_and_pre_rotation() {
        let base = r#"
Objects:  {
    Geometry: 100, "Geometry::Tri", "Mesh" {
        Vertices: *9 { a: 1,1,0,2,1,0,1,2,0 }
        PolygonVertexIndex: *3 { a: 0,1,-3 }
    }
    Model: 200, "Model::Tri", "Mesh" {
        Properties70:  {
            P: "Lcl Rotation", "Lcl Rotation", "", "A",90,90,0
            P: "RotationOrder", "enum", "", "", 5
            {active}
            P: "PreRotation", "PreRotation", "", "A",0,0,90
        }
    }
}
Connections:  {
    C: "OO",100,200
}
"#;
        // Explicit false and an absent property both mean inactive.
        for active in ["P: \"RotationActive\", \"bool\", \"\", \"\", 0", ""] {
            let source = base.replace("{active}", active);
            let geometry = parse_fbx(source.as_bytes()).expect("inactive rotation FBX");
            // Inactive means order 0 (extrinsic XYZ) and no pre-rotation. Order 5
            // would send (1, 1, 0) to (0, 1, 1), and applying the stale
            // pre-rotation would send it to (0, 1, -1); neither may appear.
            assert!(
                (geometry.positions[0] - Vec3::new(1.0, 0.0, -1.0)).length() < 1e-4,
                "inactive rotation result with {active:?}: {:?}",
                geometry.positions
            );
            assert!(
                !geometry
                    .positions
                    .iter()
                    .any(|point| (*point - Vec3::new(0.0, 1.0, 1.0)).length() < 1e-4)
            );
            assert!(
                !geometry
                    .positions
                    .iter()
                    .any(|point| (*point - Vec3::new(0.0, 1.0, -1.0)).length() < 1e-4)
            );
        }
    }

    #[test]
    fn fbx_rotation_order_maps_to_the_matching_extrinsic_variant() {
        let cases = [
            (0, EulerRot::XYZEx),
            (1, EulerRot::XZYEx),
            (2, EulerRot::YZXEx),
            (3, EulerRot::YXZEx),
            (4, EulerRot::ZXYEx),
            (5, EulerRot::ZYXEx),
        ];
        for (order, expected_order) in cases {
            let source = format!(
                r#"
Objects:  {{
    Geometry: 100, "Geometry::Tri", "Mesh" {{
        Vertices: *9 {{ a: 1,0,0,2,0,0,1,1,0 }}
        PolygonVertexIndex: *3 {{ a: 0,1,-3 }}
    }}
    Model: 200, "Model::Tri", "Mesh" {{
        Properties70:  {{
            P: "Lcl Rotation", "Lcl Rotation", "", "A",37,53,71
            P: "RotationOrder", "enum", "", "", {order}
            P: "RotationActive", "bool", "", "", 1
        }}
    }}
}}
Connections:  {{
    C: "OO",100,200
}}
"#
            );
            let geometry = parse_fbx(source.as_bytes()).expect("FBX rotation order");
            let radians = Vec3::new(37f32.to_radians(), 53f32.to_radians(), 71f32.to_radians());
            let expected =
                Quat::from_euler(expected_order, radians.x, radians.y, radians.z).mul_vec3(Vec3::X);
            assert!(
                (geometry.positions[0] - expected).length() < 1e-4,
                "rotation order {order}: expected {expected:?}, got {:?}",
                geometry.positions[0]
            );
        }
    }

    #[test]
    fn reads_one_fbx_mesh_through_two_model_instances() {
        let fbx = r#"
Objects:  {
    Geometry: 100, "Geometry::Quad", "Mesh" {
        Vertices: *12 { a: 0,0,0,1,0,0,1,1,0,0,1,0 }
        PolygonVertexIndex: *4 { a: 0,1,2,-4 }
    }
    Model: 200, "Model::A", "Mesh" {
        Properties70:  {
            P: "Lcl Translation", "Lcl Translation", "", "A",0,2,0
        }
    }
    Model: 201, "Model::B", "Mesh" {
        Properties70:  {
            P: "Lcl Translation", "Lcl Translation", "", "A",5,0,0
        }
    }
}
Connections:  {
    C: "OO",100,200
    C: "OO",100,201
}
"#;
        let geometry = parse_fbx(fbx.as_bytes()).expect("instanced ASCII FBX");
        assert_eq!(geometry.tri_count(), 4);
        assert_eq!(geometry.point_count(), 12);
        assert_eq!(geometry.bounds().min, Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(geometry.bounds().max, Vec3::new(6.0, 3.0, 0.0));
    }

    fn fbx_prop_i(value: i64) -> Vec<u8> {
        let mut out = vec![b'L'];
        out.extend_from_slice(&value.to_le_bytes());
        out
    }

    fn fbx_prop_s(value: &str) -> Vec<u8> {
        let mut out = vec![b'S'];
        out.extend_from_slice(&(value.len() as u32).to_le_bytes());
        out.extend_from_slice(value.as_bytes());
        out
    }

    fn fbx_prop_farray(values: &[f32], compress: bool) -> Vec<u8> {
        let mut raw = Vec::new();
        for value in values {
            raw.extend_from_slice(&value.to_le_bytes());
        }
        let payload = if compress {
            miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6)
        } else {
            raw
        };
        let mut out = vec![b'f'];
        out.extend_from_slice(&(values.len() as u32).to_le_bytes());
        out.extend_from_slice(&u32::from(compress).to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
        out
    }

    fn fbx_prop_iarray(values: &[i32]) -> Vec<u8> {
        let mut out = vec![b'i'];
        out.extend_from_slice(&(values.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(values.len() as u32 * 4).to_le_bytes());
        for value in values {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out
    }

    struct TestNode {
        name: &'static str,
        props: Vec<Vec<u8>>,
        children: Vec<TestNode>,
    }

    impl TestNode {
        fn new(name: &'static str, props: Vec<Vec<u8>>, children: Vec<TestNode>) -> Self {
            Self {
                name,
                props,
                children,
            }
        }

        fn size(&self) -> usize {
            let properties: usize = self.props.iter().map(Vec::len).sum();
            13 + self.name.len()
                + properties
                + self.children.iter().map(TestNode::size).sum::<usize>()
        }

        /// Binary FBX end offsets are absolute file offsets, not relative to the
        /// node. Write children sequentially from their real base offset.
        fn write(&self, base: usize) -> Vec<u8> {
            let properties: usize = self.props.iter().map(Vec::len).sum();
            let child_base = base + 13 + self.name.len() + properties;
            let end = base + self.size();
            let mut out = vec![0u8; 13];
            out[0..4].copy_from_slice(&(end as u32).to_le_bytes());
            out[4..8].copy_from_slice(&(self.props.len() as u32).to_le_bytes());
            out[8..12].copy_from_slice(&(properties as u32).to_le_bytes());
            out[12] = self.name.len() as u8;
            out.extend_from_slice(self.name.as_bytes());
            for prop in &self.props {
                out.extend_from_slice(prop);
            }
            let mut cursor = child_base;
            for child in &self.children {
                let bytes = child.write(cursor);
                cursor += bytes.len();
                out.extend_from_slice(&bytes);
            }
            out
        }
    }

    fn prop_d(value: f64) -> Vec<u8> {
        let mut out = vec![b'D'];
        out.extend_from_slice(&value.to_le_bytes());
        out
    }

    fn binary_fbx(compress: bool, direct_arrays: bool) -> Vec<u8> {
        let mut header = b"Kaydara FBX Binary  \0".to_vec();
        header.extend_from_slice(&[0x1a, 0x00]);
        header.extend_from_slice(&7400u32.to_le_bytes());

        let vertices = fbx_prop_farray(
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0],
            compress,
        );
        let indices = fbx_prop_iarray(&[0, 1, 2, -4]);
        let normals = fbx_prop_farray(
            &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
            compress,
        );
        let normal_layer = TestNode::new(
            "LayerElementNormal",
            vec![fbx_prop_i(0)],
            vec![
                TestNode::new(
                    "MappingInformationType",
                    vec![fbx_prop_s("ByVertice")],
                    vec![],
                ),
                TestNode::new(
                    "ReferenceInformationType",
                    vec![fbx_prop_s("Direct")],
                    vec![],
                ),
                TestNode::new("Normals", vec![normals], vec![]),
            ],
        );
        let mut geometry_props = vec![
            fbx_prop_i(100),
            fbx_prop_s("Geometry::Quad"),
            fbx_prop_s("Mesh"),
        ];
        let mut geometry_children = vec![normal_layer];
        if direct_arrays {
            // Some exporters put the arrays directly on the Geometry node;
            // fbx_array() must find them there as well as on named children.
            geometry_props.push(vertices);
            geometry_props.push(indices);
        } else {
            geometry_children.insert(0, TestNode::new("Vertices", vec![vertices], vec![]));
            geometry_children.insert(
                1,
                TestNode::new("PolygonVertexIndex", vec![indices], vec![]),
            );
        }
        let geometry = TestNode::new("Geometry", geometry_props, geometry_children);
        let properties = TestNode::new(
            "Properties70",
            vec![],
            vec![TestNode::new(
                "P",
                vec![
                    fbx_prop_s("Lcl Translation"),
                    fbx_prop_s("Lcl Translation"),
                    fbx_prop_s(""),
                    fbx_prop_s("A"),
                    prop_d(0.0),
                    prop_d(2.0),
                    prop_d(0.0),
                ],
                vec![],
            )],
        );
        let model = TestNode::new(
            "Model",
            vec![
                fbx_prop_i(200),
                fbx_prop_s("Model::Quad"),
                fbx_prop_s("Mesh"),
            ],
            vec![properties],
        );
        let objects = TestNode::new("Objects", vec![], vec![geometry, model]);
        let connections = TestNode::new(
            "Connections",
            vec![],
            vec![TestNode::new(
                "C",
                vec![fbx_prop_s("OO"), fbx_prop_i(100), fbx_prop_i(200)],
                vec![],
            )],
        );

        let mut out = header;
        let mut cursor = out.len();
        for node in [&objects, &connections] {
            let bytes = node.write(cursor);
            cursor += bytes.len();
            out.extend_from_slice(&bytes);
        }
        out.extend_from_slice(&[0u8; 13]);
        out
    }

    #[test]
    fn reads_binary_fbx_arrays_compressed_and_raw() {
        for compress in [false, true] {
            for direct in [false, true] {
                let bytes = binary_fbx(compress, direct);
                let geometry = parse_fbx(&bytes).expect("binary FBX");
                assert_eq!(
                    geometry.tri_count(),
                    2,
                    "compress={compress} direct={direct}"
                );
                assert_eq!(geometry.bounds().min, Vec3::new(0.0, 2.0, 0.0));
                assert_eq!(geometry.bounds().max, Vec3::new(1.0, 3.0, 0.0));
            }
        }
    }

    #[test]
    fn rejects_unsupported_formats_with_a_useful_message() {
        assert!(load(b"", Format::Obj, None).is_err());
        assert_eq!(Format::from_path("model.usd"), Some(Format::Usd));
        assert!(Format::from_path("model.xyz").is_none());
        assert!(
            load_path("model.xyz")
                .unwrap_err()
                .to_uppercase()
                .contains("OBJ")
        );
    }
}
