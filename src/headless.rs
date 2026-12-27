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

/// Render one scene to a PNG. The parent folder is created when needed.
fn frame_path(path: &std::path::Path, frame: f32) -> std::path::PathBuf {
    let frame_number = frame.round().max(1.0) as u32;
    let text = path.to_string_lossy();
    if text.contains("####") {
        std::path::PathBuf::from(text.replace("####", &format!("{frame_number:04}")))
    } else {
        path.to_path_buf()
    }
}

pub fn render_scene(scene: &std::path::Path, request: &StillRequest) -> Result<(), String> {
    let (graph, geometry) = load_scene(scene, request.frame)?;
    let width = request.width.clamp(64, 4096);
    let height = request.height.clamp(64, 4096);
    let mut camera = scene_camera(
        &graph,
        &geometry,
        request.frame,
        width as f32 / height as f32,
    );
    if let Some(fov) = request.fov {
        camera.fov_y = fov.clamp(0.01, 3.0);
    }
    let output_path = frame_path(&request.path, request.frame);
    if let Some(values) = graph.active_material_values(request.frame)
        && let Some(problem) = crate::shader::compile_material(&values).1
    {
        eprintln!("warning: {problem}");
    }
    if let Some(material) = graph.active_material(request.frame) {
        let mat_camera = crate::matrender::Camera {
            eye: camera.eye,
            target: camera.target,
            up: camera.up,
            fov_y: camera.fov_y,
        };
        let mesh = crate::matrender::mesh_from_geometry(&geometry, material);
        let scene_lights = graph.scene_lights(request.frame);
        let (frame, _) = if scene_lights.is_empty() {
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
        frame.write_png(&output_path)?;
        println!("rendered {} ({}x{})", output_path.display(), width, height);
        return Ok(());
    }
    let settings = RenderSettings {
        width,
        height,
        samples: request.samples.clamp(1, 64),
        denoise: true,
        texture: None,
        path_trace: request.path_trace,
        bounces: request.bounces.clamp(1, 16),
    };
    let outputs = render::render_outputs(
        &geometry,
        &camera,
        &scene_lights(&graph, request.frame),
        &settings,
    );
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let format = request.format.to_ascii_lowercase();
    let format = if format.is_empty() {
        output_path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("png")
            .to_ascii_lowercase()
    } else {
        format
    };
    match format.as_str() {
        "png" => {
            crate::png::write(&output_path, width, height, &outputs.beauty)
                .map_err(|error| format!("could not write {}: {error}", output_path.display()))?;
        }
        "jpg" | "jpeg" => {
            let mut rgb = Vec::with_capacity((width * height * 3) as usize);
            for pixel in outputs.beauty.chunks_exact(4) {
                rgb.push(pixel[0]);
                rgb.push(pixel[1]);
                rgb.push(pixel[2]);
            }
            crate::imageio::write_jpeg(&output_path, width, height, &rgb, 90)
                .map_err(|error| format!("could not write {}: {error}", output_path.display()))?;
        }
        "exr" => {
            crate::imageio::write_exr(&output_path, width, height, &outputs.beauty_f32)
                .map_err(|error| format!("could not write {}: {error}", output_path.display()))?;
        }
        other => {
            return Err(format!("unsupported output format: {other}"));
        }
    }
    if request.depth {
        let depth_path = output_path.with_file_name(format!(
            "{}_depth{}",
            output_path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("render"),
            output_path
                .extension()
                .map(|ext| format!(".{}", ext.to_string_lossy()))
                .unwrap_or_else(|| ".exr".to_string())
        ));
        // Depth is saved as EXR with normalised linear values.
        let depth_rgb: Vec<Vec3> = outputs
            .depth_f32
            .iter()
            .map(|value| Vec3::splat(*value))
            .collect();
        crate::imageio::write_exr(&depth_path, width, height, &depth_rgb)
            .map_err(|error| format!("could not write {}: {error}", depth_path.display()))?;
    }
    println!(
        "rendered {} ({width}x{height}, {} samples{})",
        output_path.display(),
        settings.samples,
        if settings.path_trace {
            ", path traced"
        } else {
            ""
        }
    );
    Ok(())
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
