//! Proof tests for camera effects: thin-lens depth of field from focus
//! distance and f-stop, motion blur from animated transform keys inside the
//! shutter, and camera node / scene JSON render settings.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-camera-effects-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos())
    ));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("create temp home");
    home
}

fn run_stream(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .output()
        .expect("run stream")
}

fn run_ok(home: &Path, args: &[&str]) {
    let output = run_stream(home, args);
    assert!(
        output.status.success(),
        "stream {args:?} failed\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn save_scene(
    dir: &Path,
    name: &str,
    nodes: Vec<Value>,
    edges: Vec<Value>,
    display: usize,
    active_camera: Option<usize>,
    render: Option<Value>,
) -> PathBuf {
    let mut scene = json!({
        "app": "stream", "version": 3, "nodes": nodes, "edges": edges,
        "display": display, "active_camera": active_camera,
        "playback": {"start": 1.0, "end": 24.0, "fps": 24.0, "frame": 1.0}
    });
    if let Some(render) = render {
        scene["render"] = render;
    }
    let path = dir.join(name);
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&scene).expect("scene json"),
    )
    .expect("write scene");
    path
}

fn sphere_node(title: &str, radius: f32) -> Value {
    json!({
        "title": title, "kind": "Sphere",
        "params": [{"Float": radius}, {"Int": 32}], "pos": [0.0, 0.0]
    })
}

fn transform_node(title: &str, translate: [f32; 3], anim: Value) -> Value {
    let mut node = json!({
        "title": title, "kind": "Transform",
        "params": [{"Vec3": translate}], "pos": [120.0, 0.0]
    });
    if !anim.is_null() {
        node["anim"] = anim;
    }
    node
}

/// Two spheres at different depths: the near ball at z=1.5 (distance 4.5),
/// the far ball offset right and back at z=-1 (distance 7.19).
fn depth_scene(dir: &Path, name: &str, render: Option<Value>) -> PathBuf {
    let nodes = vec![
        sphere_node("near", 0.35),
        transform_node("near_move", [0.0, 0.0, 1.5], Value::Null),
        sphere_node("far", 0.6),
        transform_node("far_move", [1.6, 0.5, -1.0], Value::Null),
        json!({
            "title": "merge", "kind": "Merge",
            "params": [{"Int": 2}], "pos": [260.0, 0.0]
        }),
        camera_node(0.0, 0.0),
    ];
    let edges = vec![
        json!({"from": 0, "to": 1, "slot": 0}),
        json!({"from": 1, "to": 4, "slot": 0}),
        json!({"from": 2, "to": 3, "slot": 0}),
        json!({"from": 3, "to": 4, "slot": 1}),
    ];
    save_scene(dir, name, nodes, edges, 4, Some(5), render)
}

fn camera_node(focus: f32, f_stop: f32) -> Value {
    json!({
        "title": "camera", "kind": "Camera",
        "params": [
            {"Vec3": [0.0, 0.0, 6.0]}, {"Vec3": [0.0, 0.0, 0.0]},
            {"Float": 50.0}, {"Float": 36.0}, {"Bool": true},
            {"Float": focus}, {"Float": f_stop}
        ],
        "pos": [0.0, 180.0]
    })
}

fn load_pixels(path: &Path) -> (usize, usize, Vec<u8>) {
    let bytes =
        std::fs::read(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let image = image::load_from_memory(&bytes)
        .expect("decode png")
        .to_rgba8();
    (
        image.width() as usize,
        image.height() as usize,
        image.into_raw(),
    )
}

fn luma(pixels: &[u8], width: usize, x: usize, y: usize) -> f32 {
    let index = (y * width + x) * 4;
    0.2126 * pixels[index] as f32
        + 0.7152 * pixels[index + 1] as f32
        + 0.0722 * pixels[index + 2] as f32
}

fn box_luma(pixels: &[u8], width: usize, x: usize, y: usize) -> f32 {
    let mut total = 0.0;
    for dy in 0..3 {
        for dx in 0..3 {
            total += luma(pixels, width, x - 1 + dx, y - 1 + dy);
        }
    }
    total / 9.0
}

/// 95th-percentile edge gradient over a region given as image fractions.
/// The 3x3 prefilter removes sampling grain, and the high percentile keeps
/// the silhouette edge while ignoring the flat interior of the ball.
fn sharpness(
    pixels: &[u8],
    width: usize,
    height: usize,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
) -> f32 {
    let left = ((x0 * width as f32).round() as usize).max(1);
    let right = ((x1 * width as f32).round() as usize).min(width - 3);
    let top = ((y0 * height as f32).round() as usize).max(1);
    let bottom = ((y1 * height as f32).round() as usize).min(height - 3);
    let mut gradients = Vec::new();
    for y in top..=bottom {
        for x in left..=right {
            let here = box_luma(pixels, width, x, y);
            let dx = (box_luma(pixels, width, x + 1, y) - here).abs();
            let dy = (box_luma(pixels, width, x, y + 1) - here).abs();
            gradients.push(dx + dy);
        }
    }
    gradients.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let index = ((gradients.len().saturating_sub(1)) as f32 * 0.95).round() as usize;
    gradients[index]
}

fn differing_pixels(first: &[u8], second: &[u8]) -> usize {
    first
        .chunks_exact(4)
        .zip(second.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count()
}

#[test]
fn focus_and_f_stop_change_blur_on_the_sharp_plane() {
    let dir = temp_home("dof");
    let scene = depth_scene(&dir, "dof.json", None);
    let render = |name: &str, extra: &[&str]| -> PathBuf {
        let out = dir.join(name);
        let mut args = vec![
            "render",
            scene.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--width",
            "240",
            "--height",
            "135",
            "--samples",
            "8",
        ];
        args.extend_from_slice(extra);
        run_ok(&dir, &args);
        out
    };
    let near_sharp = render(
        "near-sharp.png",
        &["--focus-distance", "4.5", "--f-stop", "0.1"],
    );
    let far_sharp = render(
        "far-sharp.png",
        &["--focus-distance", "7.19", "--f-stop", "0.1"],
    );
    let near_closed = render(
        "near-closed.png",
        &["--focus-distance", "4.5", "--f-stop", "16"],
    );
    let (_w, _h, a) = load_pixels(&near_sharp);
    let (_w, _h, b) = load_pixels(&far_sharp);
    let (_w, _h, c) = load_pixels(&near_closed);
    let pixels = |data: &[u8]| -> Vec<u8> { data.to_vec() };
    let near_region = |data: &[u8]| sharpness(&pixels(data), 240, 135, 0.33, 0.46, 0.40, 0.60);
    let far_region = |data: &[u8]| sharpness(&pixels(data), 240, 135, 0.66, 0.79, 0.22, 0.44);
    let near_a = near_region(&a);
    let near_b = near_region(&b);
    let far_a = far_region(&a);
    let far_b = far_region(&b);
    assert!(
        near_a > near_b * 1.15,
        "focusing on the near ball must keep it sharper than focusing on the far ball: near {near_a:.3} vs {near_b:.3}"
    );
    assert!(
        far_b > far_a * 1.15,
        "focusing on the far ball must keep it sharper than focusing on the near ball: far {far_b:.3} vs {far_a:.3}"
    );
    // At the same focus, a wide aperture blurs the out-of-focus far ball
    // more than a closed aperture.
    let far_open = far_region(&a);
    let far_closed = far_region(&c);
    assert!(
        far_closed > far_open * 1.15,
        "f/16 must keep the far ball sharper than f/0.1: {far_closed:.3} vs {far_open:.3}"
    );
    assert!(
        differing_pixels(&a, &b) > 500,
        "focus planes must give different images"
    );

    // The same lens model runs through the path tracer.
    let trace_a = render(
        "trace-a.png",
        &[
            "--focus-distance",
            "4.5",
            "--f-stop",
            "0.1",
            "--path-trace",
            "--samples",
            "2",
        ],
    );
    let trace_b = render(
        "trace-b.png",
        &[
            "--focus-distance",
            "4.5",
            "--f-stop",
            "16",
            "--path-trace",
            "--samples",
            "2",
        ],
    );
    let (_w, _h, ta) = load_pixels(&trace_a);
    let (_w, _h, tb) = load_pixels(&trace_b);
    assert!(
        differing_pixels(&ta, &tb) > 100,
        "path trace must use lens blur"
    );
}

fn moving_scene(dir: &Path, name: &str, animated: bool, render: Option<Value>) -> PathBuf {
    let anim = if animated {
        json!({"0": {"keys": [
            {"frame": 0.5, "value": -0.9, "interp": "Linear"},
            {"frame": 1.5, "value": 0.9, "interp": "Linear"}
        ]}})
    } else {
        Value::Null
    };
    let nodes = vec![
        sphere_node("ball", 0.7),
        transform_node("move", [0.0, 0.0, 0.0], anim),
    ];
    let edges = vec![json!({"from": 0, "to": 1, "slot": 0})];
    save_scene(dir, name, nodes, edges, 1, None, render)
}

#[test]
fn moving_transform_smears_inside_the_shutter_and_static_scene_is_unchanged() {
    let dir = temp_home("motion");
    let moving = moving_scene(&dir, "moving.json", true, None);
    let still = moving_scene(&dir, "still.json", false, None);
    let render = |scene: &Path, name: &str, extra: &[&str]| -> Vec<u8> {
        let out = dir.join(name);
        let mut args = vec![
            "render",
            scene.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "90",
            "--samples",
            "2",
        ];
        args.extend_from_slice(extra);
        run_ok(&dir, &args);
        let (_w, _h, data) = load_pixels(&out);
        data
    };
    let sharp = render(&moving, "moving-sharp.png", &["--shutter", "0"]);
    let one_sample = render(
        &moving,
        "moving-one.png",
        &["--shutter", "0.8", "--motion-samples", "1"],
    );
    let blurred = render(
        &moving,
        "moving-blur.png",
        &["--shutter", "0.8", "--motion-samples", "8"],
    );
    assert!(
        differing_pixels(&sharp, &blurred) > 300,
        "sub-frame transform keys must smear the moving ball: {} pixels differ",
        differing_pixels(&sharp, &blurred)
    );
    assert_eq!(
        sharp, one_sample,
        "one time sample must equal the sharp frame"
    );

    // Find the horizontal extent where the ball covers the background.
    let still_sharp = render(&still, "still-sharp.png", &["--shutter", "0"]);
    let still_blur = render(
        &still,
        "still-blur.png",
        &["--shutter", "0.8", "--motion-samples", "8"],
    );
    assert_eq!(
        still_sharp, still_blur,
        "a static scene must cost nothing and stay byte-identical with the shutter on"
    );
    assert!(
        differing_pixels(&sharp, &blurred) > differing_pixels(&still_sharp, &still_blur),
        "only moving geometry should blur"
    );
}

#[test]
fn camera_node_lens_fields_match_cli_overrides() {
    let dir = temp_home("camera-node");
    let base = depth_scene(&dir, "base.json", None);
    let text = std::fs::read_to_string(&base).expect("read base scene");
    let mut scene: Value = serde_json::from_str(&text).expect("parse scene");
    scene["nodes"][5] = camera_node(4.5, 0.1);
    let scene_path = dir.join("camera.json");
    std::fs::write(&scene_path, serde_json::to_string_pretty(&scene).unwrap()).unwrap();

    let from_node = dir.join("from-node.png");
    let from_cli = dir.join("from-cli.png");
    run_ok(
        &dir,
        &[
            "render",
            scene_path.to_str().unwrap(),
            "--out",
            from_node.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "90",
            "--samples",
            "4",
        ],
    );
    run_ok(
        &dir,
        &[
            "render",
            scene_path.to_str().unwrap(),
            "--out",
            from_cli.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "90",
            "--samples",
            "4",
            "--focus-distance",
            "4.5",
            "--f-stop",
            "0.1",
        ],
    );
    let (_w, _h, node) = load_pixels(&from_node);
    let (_w, _h, cli) = load_pixels(&from_cli);
    assert_eq!(
        node, cli,
        "focus distance and f-stop on the active Camera node must drive the renderer"
    );

    // The camera node parameters also opt into the pinhole when zero.
    let mut pinhole: Value = scene.clone();
    pinhole["nodes"][5]["params"][5] = json!({"Float": 0.0});
    pinhole["nodes"][5]["params"][6] = json!({"Float": 0.0});
    let pinhole_path = dir.join("pinhole.json");
    std::fs::write(
        &pinhole_path,
        serde_json::to_string_pretty(&pinhole).unwrap(),
    )
    .unwrap();
    let pin_node = dir.join("pin-node.png");
    let pin_cli = dir.join("pin-cli.png");
    run_ok(
        &dir,
        &[
            "render",
            pinhole_path.to_str().unwrap(),
            "--out",
            pin_node.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "90",
            "--samples",
            "4",
        ],
    );
    run_ok(
        &dir,
        &[
            "render",
            pinhole_path.to_str().unwrap(),
            "--out",
            pin_cli.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "90",
            "--samples",
            "4",
            "--f-stop",
            "0",
        ],
    );
    let (_w, _h, pin_a) = load_pixels(&pin_node);
    let (_w, _h, pin_b) = load_pixels(&pin_cli);
    assert_eq!(pin_a, pin_b, "zero f-stop keeps the pinhole camera");
    assert_ne!(pin_a, node, "closing the lens changes the image");
}

#[test]
fn scene_json_render_settings_drive_lens_and_shutter() {
    let dir = temp_home("scene-json");
    let lens_json = depth_scene(
        &dir,
        "lens.json",
        Some(json!({"focus_distance": 4.5, "f_stop": 0.1, "focal_mm": 50.0, "sensor_mm": 36.0})),
    );
    let out_a = dir.join("lens-json.png");
    let out_b = dir.join("lens-cli.png");
    run_ok(
        &dir,
        &[
            "render",
            lens_json.to_str().unwrap(),
            "--out",
            out_a.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "90",
            "--samples",
            "4",
        ],
    );
    run_ok(
        &dir,
        &[
            "render",
            lens_json.to_str().unwrap(),
            "--out",
            out_b.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "90",
            "--samples",
            "4",
            "--focus-distance",
            "4.5",
            "--f-stop",
            "0.1",
        ],
    );
    let (_w, _h, a) = load_pixels(&out_a);
    let (_w, _h, b) = load_pixels(&out_b);
    assert_eq!(
        a, b,
        "scene json render lens fields must match CLI overrides"
    );

    let motion_json = moving_scene(
        &dir,
        "motion.json",
        true,
        Some(json!({"shutter": 0.8, "motion_samples": 8})),
    );
    let motion_a = dir.join("motion-json.png");
    let motion_b = dir.join("motion-cli.png");
    let motion_sharp = dir.join("motion-sharp.png");
    run_ok(
        &dir,
        &[
            "render",
            motion_json.to_str().unwrap(),
            "--out",
            motion_a.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "90",
            "--samples",
            "2",
        ],
    );
    run_ok(
        &dir,
        &[
            "render",
            motion_json.to_str().unwrap(),
            "--out",
            motion_b.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "90",
            "--samples",
            "2",
            "--shutter",
            "0.8",
            "--motion-samples",
            "8",
        ],
    );
    run_ok(
        &dir,
        &[
            "render",
            motion_json.to_str().unwrap(),
            "--out",
            motion_sharp.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "90",
            "--samples",
            "2",
            "--shutter",
            "0",
        ],
    );
    let (_w, _h, a) = load_pixels(&motion_a);
    let (_w, _h, b) = load_pixels(&motion_b);
    let (_w, _h, sharp) = load_pixels(&motion_sharp);
    assert_eq!(a, b, "scene json shutter fields must match CLI overrides");
    assert!(
        differing_pixels(&a, &sharp) > 200,
        "scene json shutter must blur motion"
    );
}
