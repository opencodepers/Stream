//! Offline stills and USD export without a window.
//!
//! `--render` evaluates a scene, frames the display geometry (or uses the
//! active Camera), builds the scene lights and runs the CPU renderer. It is
//! the same renderer the Render Still dialog uses, so a documentation still
//! can be reproduced with one command. `--export-usd` uses the same scene
//! camera and lights to write an ASCII USD stage.

use glam::Vec3;

use crate::graph::Graph;
use crate::nodes::{self, LightData, NodeKind};
use crate::render::{self, RenderCamera, RenderSettings};
use crate::stage::{self, StageCamera};
use crate::viewport::Camera;

#[derive(Clone, Debug)]
pub struct StillRequest {
    pub path: std::path::PathBuf,
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub bounces: u32,
    pub path_trace: bool,
    pub frame: f32,
    pub format: String,
    pub depth: bool,
    pub fov: Option<f32>,
    /// Start, end and step for a render sequence. None renders one frame.
    pub frames: Option<(i32, i32, i32)>,
    /// EXR files store 16-bit half when true, 32-bit float otherwise.
    pub exr_half: bool,
    /// Extra AOV names written with the beauty: normal, depth, position,
    /// object_id, albedo or beauty.
    pub aovs: Vec<String>,
    /// EXR AOVs go into the beauty file as layers when true, or into one
    /// file per AOV when false.
    pub aov_layers: bool,
    /// Re-render frames that already exist.
    pub overwrite: bool,
    /// Focus distance override. None uses the camera node or scene setting.
    pub focus_distance: Option<f32>,
    /// F-stop override. None uses the camera node or scene setting.
    pub f_stop: Option<f32>,
    /// Shutter interval override in frames. None uses the scene setting.
    pub shutter: Option<f32>,
    /// Motion blur time samples override. None uses the scene setting.
    pub motion_samples: Option<u32>,
}

impl Default for StillRequest {
    fn default() -> Self {
        Self {
            path: std::path::PathBuf::from("render.png"),
            width: 960,
            height: 540,
            samples: 8,
            bounces: 4,
            path_trace: false,
            frame: 1.0,
            format: "png".to_string(),
            depth: false,
            fov: None,
            frames: None,
            exr_half: true,
            aovs: Vec::new(),
            aov_layers: true,
            overwrite: false,
            focus_distance: None,
            f_stop: None,
            shutter: None,
            motion_samples: None,
        }
    }
}

fn load_scene(
    scene: &std::path::Path,
    frame: f32,
) -> Result<(Graph, std::sync::Arc<crate::geometry::Geometry>), String> {
    let text = std::fs::read_to_string(scene)
        .map_err(|error| format!("could not read {}: {error}", scene.display()))?;
    let (mut graph, _) = Graph::from_scene_json(&text)
        .map_err(|error| format!("could not open {}: {error}", scene.display()))?;
    graph.set_frame(frame);
    let geometry = graph
        .evaluate()
        .ok_or_else(|| "the display operator produced no geometry".to_string())?;
    Ok((graph, geometry))
}

fn scene_camera(
    graph: &Graph,
    geometry: &crate::geometry::Geometry,
    frame: f32,
    aspect: f32,
) -> RenderCamera {
    if let Some(pose) = graph.active_camera.and_then(|id| {
        graph
            .node(id)
            .filter(|node| node.kind == NodeKind::Camera || node.kind == NodeKind::ObjCam)
            .map(|node| {
                if node.kind == NodeKind::ObjCam {
                    nodes::obj_camera_pose(&node.resolved(frame))
                } else {
                    nodes::camera_pose(&node.resolved(frame))
                }
            })
    }) {
        return RenderCamera {
            eye: pose.eye,
            target: pose.target,
            up: pose.up,
            fov_y: 2.0 * ((pose.fov_x * 0.5).tan() / aspect.max(0.01)).atan(),
            ortho: false,
        };
    }
    let mut camera = Camera::default();
    camera.home(Some(geometry));
    RenderCamera {
        eye: camera.eye(),
        target: camera.target,
        up: Vec3::Y,
        fov_y: camera.fov_y,
        ortho: false,
    }
}

/// Lens values from the active camera node: focus distance, f-stop, focal
/// length and sensor width. Falls back to the pinhole defaults.
fn scene_camera_lens(graph: &Graph, frame: f32) -> (f32, f32, f32, f32) {
    if let Some(node) = graph.active_camera.and_then(|id| graph.node(id))
        && (node.kind == NodeKind::Camera || node.kind == NodeKind::ObjCam)
    {
        let values = node.resolved(frame);
        if node.kind == NodeKind::ObjCam {
            return (
                values.f(11).max(0.0),
                values.f(12).max(0.0),
                values.f(6).max(1.0),
                values.f(7).max(1.0),
            );
        }
        return (
            values.f(5).max(0.0),
            values.f(6).max(0.0),
            values.f(2).max(1.0),
            values.f(3).max(1.0),
        );
    }
    (0.0, 0.0, 50.0, 36.0)
}

fn warn_env_map_errors(lights: &[LightData]) {
    for light in lights {
        if light.kind == 5
            && !light.env_map.trim().is_empty()
            && let Err(error) = crate::envmap::resolve(light)
        {
            eprintln!("warning: {error}; using Color/Intensity fallback");
        }
    }
}

fn scene_lights(graph: &Graph, frame: f32) -> Vec<LightData> {
    let mut lights: Vec<LightData> = graph
        .nodes()
        .into_iter()
        .filter_map(|id| {
            graph.node(id).and_then(|node| {
                if node.kind == NodeKind::Light {
                    Some(nodes::light_data(&node.resolved(frame)))
                } else if node.kind == NodeKind::ObjLight {
                    Some(nodes::obj_light_data(&node.resolved(frame)))
                } else {
                    None
                }
            })
        })
        .take(4)
        .collect();
    if lights.is_empty() {
        // A small three-point rig keeps a scene without Light nodes readable.
        lights.push(LightData {
            kind: 2,
            direction: Vec3::new(0.45, -1.0, 0.55).normalize(),
            color: Vec3::new(1.0, 0.93, 0.82),
            intensity: 3.0,
            ..LightData::default()
        });
        lights.push(LightData {
            kind: 0,
            position: Vec3::new(-4.0, 3.2, 2.5),
            color: Vec3::new(0.55, 0.72, 1.0),
            intensity: 14.0,
            ..LightData::default()
        });
        lights.push(LightData {
            kind: 2,
            direction: Vec3::new(-0.35, -0.55, -1.0).normalize(),
            color: Vec3::new(0.72, 0.86, 1.0),
            intensity: 1.6,
            ..LightData::default()
        });
    }
    lights
}

/// Names accepted by the AOV picker.
pub const AOV_NAMES: [&str; 6] = [
    "normal",
    "depth",
    "position",
    "object_id",
    "albedo",
    "beauty",
];

/// Parse a comma separated AOV list. Clear error for an unknown name.
pub fn parse_aov_list(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for raw in text.split(',') {
        let name = raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        if name.is_empty() {
            continue;
        }
        let name = match name.as_str() {
            "objectid" => "object_id",
            "z" => "depth",
            "rgb" | "color" | "colour" => "beauty",
            other => other,
        };
        if !AOV_NAMES.contains(&name) {
            return Err(format!(
                "unknown AOV '{raw}' (expected normal, depth, position, object_id, albedo or beauty)"
            ));
        }
        if !out.iter().any(|existing| existing == name) {
            out.push(name.to_string());
        }
    }
    Ok(out)
}

/// Expand frame patterns: `$F4`, `$F`, `$F2` and `####`.
pub fn expand_pattern(pattern: &str, frame: i32) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '#'
            && index + 3 < chars.len()
            && chars[index..index + 4].iter().all(|c| *c == '#')
        {
            out.push_str(&format!("{frame:04}"));
            index += 4;
            continue;
        }
        if chars[index] == '$' && index + 1 < chars.len() && matches!(chars[index + 1], 'F' | 'f') {
            let mut end = index + 2;
            let mut digits = String::new();
            while end < chars.len() && chars[end].is_ascii_digit() {
                digits.push(chars[end]);
                end += 1;
            }
            let width: usize = digits.parse().unwrap_or(0).clamp(0, 10);
            out.push_str(&format!("{:0width$}", frame, width = width));
            index = end;
            continue;
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

/// Render output path for one frame.
pub fn frame_path(path: &std::path::Path, frame: f32) -> std::path::PathBuf {
    let frame_number = frame.round() as i32;
    std::path::PathBuf::from(expand_pattern(&path.to_string_lossy(), frame_number))
}

fn aov_own_path(output: &std::path::Path, aov: &str) -> std::path::PathBuf {
    let stem = output
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("beauty");
    output.with_file_name(format!("{stem}.{aov}.exr"))
}

fn aov_image_path(output: &std::path::Path, aov: &str, extension: &str) -> std::path::PathBuf {
    let stem = output
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("beauty");
    output.with_file_name(format!("{stem}_{aov}.{extension}"))
}

fn legacy_depth_path(output: &std::path::Path) -> std::path::PathBuf {
    output.with_file_name(format!(
        "{}_depth{}",
        output
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("render"),
        output
            .extension()
            .map(|ext| format!(".{}", ext.to_string_lossy()))
            .unwrap_or_else(|| ".exr".to_string())
    ))
}

fn expected_outputs(
    output: &std::path::Path,
    format: &str,
    request: &StillRequest,
) -> Vec<std::path::PathBuf> {
    let mut out = vec![output.to_path_buf()];
    if format == "exr" {
        if !request.aov_layers {
            for aov in &request.aovs {
                out.push(aov_own_path(output, aov));
            }
        }
    } else {
        for aov in &request.aovs {
            out.push(aov_image_path(output, aov, format));
        }
    }
    if request.depth {
        out.push(legacy_depth_path(output));
    }
    out
}

fn layer_channels(
    name: &str,
    suffixes: &[&str],
    columns: &[Vec<f32>],
) -> Vec<crate::exr::ExrChannel> {
    suffixes
        .iter()
        .zip(columns)
        .map(|(suffix, data)| crate::exr::ExrChannel {
            name: format!("{name}.{suffix}"),
            data: data.clone(),
        })
        .collect()
}

/// Channels for one extra AOV, named as EXR layers (`normal.X`, `depth.Z`,
/// `position.X`, `object_id.id`, `albedo.R` and so on).
fn aov_channels(aov: &str, outputs: &render::RenderOutput) -> Vec<crate::exr::ExrChannel> {
    let component = |pick: fn(&glam::Vec3) -> f32, source: &[glam::Vec3]| -> Vec<f32> {
        source.iter().map(pick).collect()
    };
    match aov {
        "normal" => layer_channels(
            "normal",
            &["X", "Y", "Z"],
            &[
                component(|v| v.x, &outputs.normal_f32),
                component(|v| v.y, &outputs.normal_f32),
                component(|v| v.z, &outputs.normal_f32),
            ],
        ),
        "depth" => vec![crate::exr::ExrChannel {
            name: "depth.Z".to_string(),
            data: outputs.depth_f32.clone(),
        }],
        "position" => layer_channels(
            "position",
            &["X", "Y", "Z"],
            &[
                component(|v| v.x, &outputs.position_f32),
                component(|v| v.y, &outputs.position_f32),
                component(|v| v.z, &outputs.position_f32),
            ],
        ),
        "object_id" => vec![crate::exr::ExrChannel {
            name: "object_id.id".to_string(),
            data: outputs.object_id_f32.clone(),
        }],
        "albedo" => layer_channels(
            "albedo",
            &["R", "G", "B"],
            &[
                component(|v| v.x, &outputs.albedo_f32),
                component(|v| v.y, &outputs.albedo_f32),
                component(|v| v.z, &outputs.albedo_f32),
            ],
        ),
        "beauty" => layer_channels(
            "beauty",
            &["R", "G", "B"],
            &[
                component(|v| v.x, &outputs.beauty_f32),
                component(|v| v.y, &outputs.beauty_f32),
                component(|v| v.z, &outputs.beauty_f32),
            ],
        ),
        _ => Vec::new(),
    }
}

fn aov_png_bytes(outputs: &render::RenderOutput, aov: &str, width: u32, height: u32) -> Vec<u8> {
    let pixels = width as usize * height as usize;
    match aov {
        "normal" => outputs.normal.clone(),
        "depth" => outputs.depth.clone(),
        "albedo" => outputs.albedo.clone(),
        "uv" => outputs.uv.clone(),
        "beauty" => outputs.beauty.clone(),
        "position" => {
            let mut bytes = vec![0u8; pixels * 4];
            for (pixel, value) in outputs.position_f32.iter().enumerate() {
                let index = pixel * 4;
                bytes[index] = ((value.x * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                bytes[index + 1] = ((value.y * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                bytes[index + 2] = ((value.z * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                bytes[index + 3] = 255;
            }
            bytes
        }
        "object_id" => {
            let mut bytes = vec![0u8; pixels * 4];
            for (pixel, value) in outputs.object_id_f32.iter().enumerate() {
                let index = pixel * 4;
                let tone = (value.max(0.0) * 16.0).clamp(0.0, 255.0).round() as u8;
                bytes[index] = tone;
                bytes[index + 1] = tone;
                bytes[index + 2] = tone;
                bytes[index + 3] = 255;
            }
            bytes
        }
        _ => vec![0u8; pixels * 4],
    }
}

fn write_jpeg_rgba(
    path: &std::path::Path,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(), String> {
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for pixel in rgba.chunks_exact(4) {
        rgb.extend_from_slice(&pixel[..3]);
    }
    crate::imageio::write_jpeg(path, width, height, &rgb, 90)
}

fn write_material_frame(
    frame: &crate::matrender::Frame,
    format: &str,
    output_path: &std::path::Path,
    half: bool,
) -> Result<(), String> {
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    match format {
        "png" => frame.write_png(output_path),
        "jpg" | "jpeg" => {
            write_jpeg_rgba(output_path, frame.width, frame.height, &frame.to_rgba8())
        }
        "exr" => crate::imageio::write_exr_precision(
            output_path,
            frame.width,
            frame.height,
            &frame.values,
            half,
        )
        .map_err(|error| format!("could not write {}: {error}", output_path.display())),
        other => Err(format!("unsupported output format: {other}")),
    }
}

/// Encode beauty and AOV passes for one frame without touching the disk.
/// Returns each file path paired with its bytes.
pub fn encode_outputs(
    output_path: &std::path::Path,
    format: &str,
    width: u32,
    height: u32,
    outputs: &render::RenderOutput,
    request: &StillRequest,
) -> Result<Vec<(std::path::PathBuf, Vec<u8>)>, String> {
    let mut files: Vec<(std::path::PathBuf, Vec<u8>)> = Vec::new();
    match format {
        "png" => {
            files.push((
                output_path.to_path_buf(),
                crate::png::encode(width, height, &outputs.beauty),
            ));
            for aov in &request.aovs {
                files.push((
                    aov_image_path(output_path, aov, "png"),
                    crate::png::encode(width, height, &aov_png_bytes(outputs, aov, width, height)),
                ));
            }
        }
        "jpg" | "jpeg" => {
            let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
            for pixel in outputs.beauty.chunks_exact(4) {
                rgb.extend_from_slice(&pixel[..3]);
            }
            files.push((
                output_path.to_path_buf(),
                crate::imageio::encode_jpeg(width, height, &rgb, 90)?,
            ));
            for aov in &request.aovs {
                let rgba = aov_png_bytes(outputs, aov, width, height);
                let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
                for pixel in rgba.chunks_exact(4) {
                    rgb.extend_from_slice(&pixel[..3]);
                }
                files.push((
                    aov_image_path(output_path, aov, "jpg"),
                    crate::imageio::encode_jpeg(width, height, &rgb, 90)?,
                ));
            }
        }
        "exr" => {
            let beauty = crate::imageio::rgb_channels(&outputs.beauty_f32);
            if request.aov_layers {
                let mut channels = beauty;
                for aov in &request.aovs {
                    channels.extend(aov_channels(aov, outputs));
                }
                files.push((
                    output_path.to_path_buf(),
                    crate::exr::encode_exr(width, height, &channels, request.exr_half)?,
                ));
            } else {
                files.push((
                    output_path.to_path_buf(),
                    crate::exr::encode_exr(width, height, &beauty, request.exr_half)?,
                ));
                for aov in &request.aovs {
                    files.push((
                        aov_own_path(output_path, aov),
                        crate::exr::encode_exr(
                            width,
                            height,
                            &aov_channels(aov, outputs),
                            request.exr_half,
                        )?,
                    ));
                }
            }
        }
        other => return Err(format!("unsupported output format: {other}")),
    }
    if request.depth {
        let depth_path = legacy_depth_path(output_path);
        let depth_rgb: Vec<Vec3> = outputs
            .depth_f32
            .iter()
            .map(|value| Vec3::splat(*value))
            .collect();
        let channels = crate::imageio::rgb_channels(&depth_rgb);
        files.push((
            depth_path,
            crate::exr::encode_exr(width, height, &channels, true)?,
        ));
    }
    Ok(files)
}

fn render_one_frame(
    scene: &std::path::Path,
    request: &StillRequest,
    frame: f32,
    output_path: &std::path::Path,
    format: &str,
) -> Result<(u32, u32, u32, bool), String> {
    let (mut graph, geometry) = load_scene(scene, frame)?;
    let width = request.width.clamp(64, 4096);
    let height = request.height.clamp(64, 4096);
    let mut camera = scene_camera(&graph, &geometry, frame, width as f32 / height as f32);
    if let Some(fov) = request.fov {
        camera.fov_y = fov.clamp(0.01, 3.0);
    }
    if let Some(values) = graph.active_material_values(frame)
        && let Some(problem) = crate::shader::compile_material(&values).1
    {
        eprintln!("warning: {problem}");
    }
    if let Some(material) = graph.active_material(frame) {
        if !request.aovs.is_empty() {
            return Err("AOV output is not available for VEX material renders".to_string());
        }
        let mat_camera = crate::matrender::Camera {
            eye: camera.eye,
            target: camera.target,
            up: camera.up,
            fov_y: camera.fov_y,
        };
        let mesh = crate::matrender::mesh_from_geometry(&geometry, material);
        let scene_lights = graph.scene_lights(frame);
        warn_env_map_errors(&scene_lights);
        let (rendered, _) = if scene_lights.is_empty() {
            crate::matrender::render(
                &[mesh],
                &mat_camera,
                &crate::shader::preview_lights(),
                Vec3::splat(0.04),
                width,
                height,
            )
        } else {
            crate::matrender::render_lights(
                &[mesh],
                &mat_camera,
                &scene_lights,
                Vec3::ZERO,
                width,
                height,
            )
        };
        if let Some(problem) = crate::vex::take_texture_error() {
            eprintln!("warning: {problem}");
        }
        write_material_frame(&rendered, format, output_path, request.exr_half)?;
        return Ok((width, height, 1, request.path_trace));
    }
    let (camera_focus, camera_fstop, focal_mm, sensor_mm) = scene_camera_lens(&graph, frame);
    let scene_render = graph.render.clone();
    let focus_distance = request.focus_distance.unwrap_or_else(|| {
        if camera_focus > 0.0 {
            camera_focus
        } else {
            scene_render.focus_distance
        }
    });
    let f_stop = request.f_stop.unwrap_or_else(|| {
        if camera_fstop > 0.0 {
            camera_fstop
        } else {
            scene_render.f_stop
        }
    });
    let shutter = request.shutter.unwrap_or(scene_render.shutter);
    let motion_samples = request
        .motion_samples
        .unwrap_or(scene_render.motion_samples)
        .clamp(1, 32);
    let settings = RenderSettings {
        width,
        height,
        samples: request.samples.clamp(1, 64),
        denoise: true,
        texture: None,
        path_trace: request.path_trace,
        bounces: request.bounces.clamp(1, 16),
        focus_distance,
        f_stop,
        focal_mm,
        sensor_mm,
        shutter,
        motion_samples,
    };
    let lights = scene_lights(&graph, frame);
    warn_env_map_errors(&lights);
    let outputs =
        render::render_motion_blur(&mut graph, &geometry, &camera, &lights, &settings, frame);
    let files = encode_outputs(output_path, format, width, height, &outputs, request)?;
    for (target, bytes) in files {
        if let Some(parent) = target.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::write(&target, bytes)
            .map_err(|error| format!("could not write {}: {error}", target.display()))?;
    }
    Ok((width, height, settings.samples, settings.path_trace))
}

/// Render one still or a frame sequence. Existing frames are skipped unless
/// `overwrite` is on. Every frame prints one progress line.
pub fn render_scene(scene: &std::path::Path, request: &StillRequest) -> Result<(), String> {
    let frames: Vec<i32> = match request.frames {
        Some((start, end, step)) => {
            let step = step.abs().max(1);
            if start <= end {
                (start..=end).step_by(step as usize).collect()
            } else {
                let mut frames = Vec::new();
                let mut frame = start;
                while frame >= end {
                    frames.push(frame);
                    frame -= step;
                }
                frames
            }
        }
        None => vec![request.frame.round() as i32],
    };
    let total = frames.len();
    let requested_format = request.format.trim().to_ascii_lowercase();
    for (index, frame) in frames.iter().enumerate() {
        let output_path = frame_path(&request.path, *frame as f32);
        let format = if requested_format.is_empty() {
            output_path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("png")
                .to_ascii_lowercase()
        } else {
            requested_format.clone()
        };
        let format = if format == "jpeg" {
            "jpg".to_string()
        } else {
            format
        };
        if !request.overwrite
            && expected_outputs(&output_path, &format, request)
                .iter()
                .all(|path| path.is_file())
        {
            println!(
                "frame {}/{}: skipped {} (exists)",
                index + 1,
                total,
                output_path.display()
            );
            continue;
        }
        let (width, height, samples, path_trace) =
            render_one_frame(scene, request, *frame as f32, &output_path, &format)?;
        let prefix = if request.frames.is_some() {
            format!("frame {}/{}: ", index + 1, total)
        } else {
            String::new()
        };
        println!(
            "{prefix}rendered {} ({width}x{height}, {samples} samples{})",
            output_path.display(),
            if path_trace { ", path traced" } else { "" }
        );
    }
    Ok(())
}

/// Build render request defaults from the scene's Render ROP node, if any.
pub fn render_rop_request(scene: &std::path::Path) -> Result<Option<StillRequest>, String> {
    let text = std::fs::read_to_string(scene)
        .map_err(|error| format!("could not read {}: {error}", scene.display()))?;
    let (graph, _) = Graph::from_scene_json(&text)
        .map_err(|error| format!("could not open {}: {error}", scene.display()))?;
    let Some(node) = graph
        .nodes()
        .into_iter()
        .filter_map(|id| graph.node(id))
        .find(|node| node.kind == NodeKind::RenderRop)
    else {
        return Ok(None);
    };
    let text_values = node.resolved(1.0);
    let formats = ["png", "exr", "jpg"];
    let format = formats[text_values.ev(4).min(formats.len() - 1)].to_string();
    let mut request = StillRequest::default();
    let pattern = node.params.string(0).trim();
    if !pattern.is_empty() {
        let mut path = std::path::PathBuf::from(pattern);
        // Relative ROP outputs land beside the scene file.
        if path.is_relative()
            && let Some(parent) = scene.parent()
            && !parent.as_os_str().is_empty()
        {
            path = parent.join(path);
        }
        request.path = path;
    }
    let start = text_values.iv(1).max(1);
    let end = text_values.iv(2).max(start);
    let step = text_values.iv(3).max(1);
    request.frames = Some((start, end, step));
    request.format = format;
    request.exr_half = text_values.ev(5) == 0;
    request.aovs = parse_aov_list(text_values.string(6))?;
    request.aov_layers = text_values.ev(7) == 0;
    request.overwrite = text_values.bv(8);
    request.width = text_values.iv(9).max(64) as u32;
    request.height = text_values.iv(10).max(64) as u32;
    request.samples = text_values.iv(11).max(1) as u32;
    request.path_trace = text_values.bv(12);
    request.bounces = text_values.iv(13).max(1) as u32;
    if text_values.f(14) > 0.0 {
        request.focus_distance = Some(text_values.f(14));
    }
    if text_values.f(15) > 0.0 {
        request.f_stop = Some(text_values.f(15));
    }
    if text_values.f(16) > 0.0 {
        request.shutter = Some(text_values.f(16));
    }
    request.motion_samples = Some(text_values.iv(17).max(1) as u32);
    Ok(Some(request))
}

/// Export the display detail, scene camera and lights as an ASCII USD stage.
pub fn export_usd(
    scene: &std::path::Path,
    output: &std::path::Path,
    frame: f32,
) -> Result<(), String> {
    let (graph, geometry) = load_scene(scene, frame)?;
    let width = 16.0f32;
    let height = 9.0f32;
    let camera = scene_camera(&graph, &geometry, frame, width / height);
    let name = graph
        .display
        .and_then(|id| graph.node(id))
        .map(|node| node.title.clone())
        .unwrap_or_else(|| "geometry".to_string());
    let text = stage::export(
        &geometry,
        &name,
        Some(&StageCamera {
            eye: camera.eye,
            target: camera.target,
            up: camera.up,
            fov_y: camera.fov_y,
            aspect: width / height,
        }),
        &scene_lights(&graph, frame),
    );
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(output, text)
        .map_err(|error| format!("could not write {}: {error}", output.display()))?;
    println!("exported USD stage to {}", output.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::Playback;

    fn box_graph() -> Graph {
        let mut graph = Graph::new();
        let id = graph.add_node(NodeKind::Box, [0.0, 0.0]);
        graph.set_display(Some(id));
        graph
    }

    #[test]
    fn the_default_camera_frames_the_geometry() {
        let mut graph = box_graph();
        let geometry = graph.evaluate().expect("the box evaluates");
        let camera = scene_camera(&graph, &geometry, 1.0, 16.0 / 9.0);
        assert!(camera.eye.distance(camera.target) > 0.5);
        assert!(camera.target.distance(geometry.bounds().center()) < 0.01);
        assert!(!camera.ortho);
    }

    #[test]
    fn an_active_camera_wins_over_the_orbit_camera() {
        let mut graph = box_graph();
        let camera = graph.add_node(NodeKind::Camera, [200.0, 0.0]);
        graph.active_camera = Some(camera);
        let mut graph = graph;
        let geometry = graph.evaluate().expect("the box evaluates");
        let pose = scene_camera(&graph, &geometry, 1.0, 16.0 / 9.0);
        assert!(pose.eye.distance(Vec3::new(4.0, 2.6, 7.0)) < 1e-3);
    }

    #[test]
    fn default_lights_fill_an_empty_scene_and_scene_lights_are_kept() {
        let mut graph = box_graph();
        assert_eq!(scene_lights(&graph, 1.0).len(), 3);
        let light = graph.add_node(NodeKind::Light, [0.0, 200.0]);
        assert_eq!(scene_lights(&graph, 1.0).len(), 1);
        graph.remove_node(light);
        assert_eq!(scene_lights(&graph, 1.0).len(), 3);
    }

    #[test]
    fn a_scene_round_trips_to_a_usda_file() {
        let mut graph = box_graph();
        let playback = Playback::default();
        let directory =
            std::env::temp_dir().join(format!("stream-headless-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("create temp folder");
        let scene = directory.join("scene.json");
        let output = directory.join("stage.usda");
        std::fs::write(&scene, graph.to_scene_json(&playback).expect("scene json"))
            .expect("write scene");
        export_usd(&scene, &output, 1.0).expect("export the stage");
        let text = std::fs::read_to_string(&output).expect("read the stage");
        assert!(text.starts_with("#usda 1.0"));
        assert!(text.contains("def Mesh"));
        assert!(text.contains("def Camera"));
        assert!(text.contains("DistantLight"));
        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn render_scene_creates_folders_and_writes_png() {
        let mut graph = box_graph();
        let playback = crate::anim::Playback::default();
        let directory = std::env::temp_dir().join(format!("stream-render-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let scene = directory.join("scene.json");
        std::fs::create_dir_all(&directory).expect("create temp folder");
        std::fs::write(&scene, graph.to_scene_json(&playback).expect("scene json"))
            .expect("write scene");
        let output = directory.join("nested/out.0001.png");
        let mut request = StillRequest::default();
        request.path = output.clone();
        request.width = 64;
        request.height = 64;
        request.samples = 1;
        render_scene(&scene, &request).expect("render scene");
        assert!(output.exists());
        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn render_scene_errors_when_folder_cannot_be_created() {
        let mut graph = box_graph();
        let playback = crate::anim::Playback::default();
        let directory =
            std::env::temp_dir().join(format!("stream-render-err-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("create temp folder");
        let scene = directory.join("scene.json");
        std::fs::write(&scene, graph.to_scene_json(&playback).expect("scene json"))
            .expect("write scene");
        // Make a file where a folder is expected.
        let blocker = directory.join("blocker");
        std::fs::write(&blocker, b"x").expect("write blocker");
        let output = blocker.join("out.png");
        let mut request = StillRequest::default();
        request.path = output;
        request.width = 64;
        request.height = 64;
        let error = render_scene(&scene, &request).expect_err("rendering must fail");
        assert!(!error.is_empty());
        std::fs::remove_dir_all(&directory).ok();
    }
}
