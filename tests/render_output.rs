//! Proof tests for render output: pure-Rust EXR half/float files, frame
//! sequences with `$F4` patterns and step, resume/overwrite, AOV layers and
//! standalone AOV files, and Render ROP defaults.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-render-output-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos())
    ));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("create temp home");
    home
}

fn path_arg(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn stream(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .output()
        .expect("run stream")
}

fn run_ok(home: &Path, args: &[&str]) -> String {
    let output = stream(home, args);
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        output.status.success(),
        "stream {args:?} failed\nstdout: {stdout}\nstderr: {stderr}"
    );
    stdout
}

fn write_scene(dir: &Path, name: &str, render_rop: Option<Vec<Value>>) -> PathBuf {
    let mut nodes = vec![json!({
        "title": "ball", "kind": "Sphere",
        "params": [{"Float": 1.0}, {"Int": 24}], "pos": [0.0, 0.0]
    })];
    let mut edges = vec![];
    let display = if let Some(params) = render_rop {
        nodes.push(json!({
            "title": "render_rop", "kind": "RenderRop",
            "params": params, "pos": [180.0, 0.0]
        }));
        edges.push(json!({"from": 0, "to": 1, "slot": 0}));
        1
    } else {
        0
    };
    let scene = json!({
        "app": "stream", "version": 3, "nodes": nodes, "edges": edges,
        "display": display, "active_camera": null,
        "playback": {"start": 1.0, "end": 24.0, "fps": 24.0, "frame": 1.0}
    });
    let path = dir.join(name);
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&scene).expect("scene json"),
    )
    .expect("write scene");
    path
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits & 0x8000) as u32) << 16;
    let exponent = ((bits >> 10) & 0x1f) as u32;
    let mantissa = (bits & 0x03ff) as u32;
    let value = match exponent {
        0 => {
            if mantissa == 0 {
                sign
            } else {
                let mut mantissa = mantissa;
                let mut exponent: i32 = 127 - 14;
                while mantissa & 0x0400 == 0 {
                    mantissa <<= 1;
                    exponent -= 1;
                }
                mantissa &= 0x03ff;
                sign | ((exponent as u32) << 23) | (mantissa << 13)
            }
        }
        31 => sign | 0x7f80_0000 | (mantissa << 13),
        _ => sign | ((exponent + 127 - 15) << 23) | (mantissa << 13),
    };
    f32::from_bits(value)
}

struct ParsedExr {
    width: u32,
    height: u32,
    /// Channel name and EXR pixel type (1 = half, 2 = float).
    channels: Vec<(String, i32)>,
    values: HashMap<String, Vec<f32>>,
}

fn parse_exr(bytes: &[u8]) -> ParsedExr {
    fn u32_at(bytes: &[u8], at: &mut usize) -> u32 {
        let value = u32::from_le_bytes(bytes[*at..*at + 4].try_into().unwrap());
        *at += 4;
        value
    }
    fn i32_at(bytes: &[u8], at: &mut usize) -> i32 {
        u32_at(bytes, at) as i32
    }
    fn u64_at(bytes: &[u8], at: &mut usize) -> u64 {
        let value = u64::from_le_bytes(bytes[*at..*at + 8].try_into().unwrap());
        *at += 8;
        value
    }
    fn string_at(bytes: &[u8], at: &mut usize) -> String {
        let start = *at;
        while bytes[*at] != 0 {
            *at += 1;
        }
        let text = String::from_utf8_lossy(&bytes[start..*at]).into_owned();
        *at += 1;
        text
    }
    assert_eq!(&bytes[..4], &[0x76, 0x2f, 0x31, 0x01], "EXR magic");
    let mut at = 4;
    let version = u32_at(bytes, &mut at);
    assert_eq!(version & 0xff, 2, "scanline EXR version");
    let mut channels: Vec<(String, i32)> = Vec::new();
    let mut width = 0;
    let mut height = 0;
    loop {
        let name = string_at(bytes, &mut at);
        if name.is_empty() {
            break;
        }
        let kind = string_at(bytes, &mut at);
        let size = i32_at(bytes, &mut at) as usize;
        let start = at;
        if name == "channels" {
            let mut inner = start;
            loop {
                let channel = string_at(bytes, &mut inner);
                if channel.is_empty() {
                    break;
                }
                let pixel_type = i32_at(bytes, &mut inner);
                inner += 4;
                let _x = i32_at(bytes, &mut inner);
                let _y = i32_at(bytes, &mut inner);
                channels.push((channel, pixel_type));
            }
        } else if name == "dataWindow" && kind == "box2i" {
            let mut inner = start;
            let _x0 = i32_at(bytes, &mut inner);
            let _y0 = i32_at(bytes, &mut inner);
            let x1 = i32_at(bytes, &mut inner);
            let y1 = i32_at(bytes, &mut inner);
            width = (x1 + 1) as u32;
            height = (y1 + 1) as u32;
        }
        at = start + size;
    }
    assert!(width > 0 && height > 0, "EXR window is set");
    let pixels = width as usize * height as usize;
    let mut values: HashMap<String, Vec<f32>> = channels
        .iter()
        .map(|(name, _)| (name.clone(), vec![0.0; pixels]))
        .collect();
    let mut offsets = Vec::new();
    for _ in 0..height {
        offsets.push(u64_at(bytes, &mut at) as usize);
    }
    let mut order: Vec<usize> = (0..channels.len()).collect();
    order.sort_by(|a, b| channels[*a].0.cmp(&channels[*b].0));
    for y in 0..height as usize {
        let mut block = offsets[y];
        let scan_y = i32_at(bytes, &mut block) as usize;
        let data_size = i32_at(bytes, &mut block);
        assert!(data_size > 0);
        assert_eq!(scan_y, y);
        for index in &order {
            let (name, pixel_type) = &channels[*index];
            let target = values.get_mut(name).unwrap();
            for x in 0..width as usize {
                target[scan_y * width as usize + x] = match *pixel_type {
                    1 => {
                        let bits = u16::from_le_bytes(bytes[block..block + 2].try_into().unwrap());
                        block += 2;
                        f16_to_f32(bits)
                    }
                    2 => {
                        let value = f32::from_le_bytes(bytes[block..block + 4].try_into().unwrap());
                        block += 4;
                        value
                    }
                    other => panic!("unexpected pixel type {other}"),
                };
            }
        }
    }
    ParsedExr {
        width,
        height,
        channels,
        values,
    }
}

fn channel_names(parsed: &ParsedExr) -> Vec<&str> {
    parsed
        .channels
        .iter()
        .map(|(name, _)| name.as_str())
        .collect()
}

fn render_exr(home: &Path, scene: &Path, out: &Path, extra: &[&str]) {
    let mut args = vec![
        "render".to_string(),
        path_arg(scene),
        "--out".to_string(),
        path_arg(out),
        "--format".to_string(),
        "exr".to_string(),
        "--width".to_string(),
        "64".to_string(),
        "--height".to_string(),
        "64".to_string(),
        "--samples".to_string(),
        "1".to_string(),
    ];
    args.extend(extra.iter().map(|value| value.to_string()));
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_ok(home, &refs);
}

#[test]
fn exr_writer_emits_real_header_channels_and_pixels() {
    let dir = temp_home("exr");
    let scene = write_scene(&dir, "scene.json", None);
    let float_path = dir.join("beauty_float.exr");
    let half_path = dir.join("beauty_half.exr");
    render_exr(
        &dir,
        &scene,
        &float_path,
        &[
            "--aov",
            "normal,depth,position,object_id,albedo",
            "--precision",
            "float",
        ],
    );
    let bytes = std::fs::read(&float_path).expect("read float exr");
    let parsed = parse_exr(&bytes);
    assert_eq!((parsed.width, parsed.height), (64, 64));
    let names = channel_names(&parsed);
    for expected in [
        "R",
        "G",
        "B",
        "normal.X",
        "normal.Y",
        "normal.Z",
        "depth.Z",
        "position.X",
        "position.Y",
        "position.Z",
        "object_id.id",
        "albedo.R",
        "albedo.G",
        "albedo.B",
    ] {
        assert!(
            names.contains(&expected),
            "missing channel {expected}: {names:?}"
        );
    }
    assert!(
        parsed
            .channels
            .iter()
            .all(|(_, pixel_type)| *pixel_type == 2),
        "float EXR stores 32-bit float channels"
    );
    // Pixels are real shaded values: the sphere fills the centre and differs
    // from the sky at the corners.
    let red = parsed.values.get("R").unwrap();
    let centre = red[32 * 64 + 32];
    let corner = red[0];
    assert!(centre > 0.01, "centre red {centre}");
    assert!(
        (centre - corner).abs() > 0.01,
        "centre {centre} corner {corner}"
    );
    let depth = parsed.values.get("depth.Z").unwrap();
    assert!(
        depth.iter().any(|value| *value > 0.5),
        "depth in front of camera"
    );
    assert!(
        (depth[0].abs() < 1e-6) ^ (depth[32 * 64 + 32] > 0.1),
        "depth hits the sphere"
    );
    let normals = parsed.values.get("normal.Z").unwrap();
    assert!(
        normals
            .iter()
            .all(|value| value.is_finite() && value.abs() <= 1.05),
        "normals are finite unit-ish values"
    );
    assert!(normals.iter().any(|value| value.abs() > 0.2));
    let position_x = parsed.values.get("position.X").unwrap();
    let position_y = parsed.values.get("position.Y").unwrap();
    let position_z = parsed.values.get("position.Z").unwrap();
    let mut on_sphere = 0;
    for (x, (y, z)) in position_x
        .iter()
        .zip(position_y.iter().zip(position_z.iter()))
    {
        let radius = (x * x + y * y + z * z).sqrt();
        if radius > 0.0 {
            on_sphere += 1;
            assert!((radius - 1.0).abs() < 0.05, "surface radius {radius}");
        }
    }
    assert!(on_sphere > 100, "position AOV covers the sphere");
    let ids = parsed.values.get("object_id.id").unwrap();
    assert!(
        ids.iter().any(|value| *value >= 1.0),
        "hit pixels carry an object id"
    );
    assert_eq!(ids[0], 0.0, "background has object id zero");
    let albedo = parsed.values.get("albedo.G").unwrap();
    assert!(albedo.iter().all(|value| value.is_finite()));

    render_exr(&dir, &scene, &half_path, &["--precision", "half"]);
    let half_bytes = std::fs::read(&half_path).expect("read half exr");
    let half = parse_exr(&half_bytes);
    assert!(
        half.channels.iter().all(|(_, pixel_type)| *pixel_type == 1),
        "half EXR stores 16-bit half channels"
    );
    let half_red = half.values.get("R").unwrap();
    assert!(half_red[32 * 64 + 32] > 0.01);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sequence_patterns_step_and_resume_skip_existing_frames() {
    let dir = temp_home("sequence");
    let scene = write_scene(&dir, "scene.json", None);
    let pattern = dir.join("seq/beauty.$F4.exr");
    let args = [
        "render",
        &path_arg(&scene),
        "--frames",
        "1-5",
        "--step",
        "2",
        "--format",
        "exr",
        "--out",
        &path_arg(&pattern),
        "--width",
        "64",
        "--height",
        "64",
        "--samples",
        "1",
    ];
    let stdout = run_ok(&dir, &args);
    let lines: Vec<&str> = stdout
        .lines()
        .filter(|line| line.contains("frame "))
        .collect();
    assert_eq!(lines.len(), 3, "one progress line per frame:\n{stdout}");
    for frame in [1, 3, 5] {
        let path = dir.join(format!("seq/beauty.{frame:04}.exr"));
        assert!(path.is_file(), "missing {}", path.display());
        assert!(
            lines
                .iter()
                .any(|line| line.contains(&format!("{frame:04}")))
        );
    }
    assert!(!dir.join("seq/beauty.0002.exr").exists());
    let first = dir.join("seq/beauty.0001.exr");
    let original = std::fs::read(&first).unwrap();
    // Run again without overwrite: every frame is skipped and the file stays.
    let resumed = run_ok(&dir, &args);
    let skips: Vec<&str> = resumed
        .lines()
        .filter(|line| line.contains("frame ") && line.contains("skipped"))
        .collect();
    assert_eq!(skips.len(), 3, "resume skips existing frames:\n{resumed}");
    assert_eq!(std::fs::read(&first).unwrap(), original);
    // Overwrite re-renders every frame.
    let mut overwrite_args = args.to_vec();
    overwrite_args.push("--overwrite");
    let rendered = run_ok(&dir, &overwrite_args);
    let progress: Vec<&str> = rendered
        .lines()
        .filter(|line| line.contains("frame ") && line.contains("rendered"))
        .collect();
    assert_eq!(
        progress.len(),
        3,
        "overwrite renders every frame:\n{rendered}"
    );
    // Legacy #### pattern still expands too.
    let legacy = dir.join("legacy_####.exr");
    let legacy_out = run_ok(
        &dir,
        &[
            "render",
            &path_arg(&scene),
            "--frame",
            "3",
            "--format",
            "exr",
            "--out",
            &path_arg(&legacy),
            "--width",
            "64",
            "--height",
            "64",
            "--samples",
            "1",
        ],
    );
    assert!(dir.join("legacy_0003.exr").is_file(), "{legacy_out}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn aovs_write_into_layers_or_their_own_files() {
    let dir = temp_home("aovs");
    let scene = write_scene(&dir, "scene.json", None);
    // Layers in the beauty EXR.
    let layered = dir.join("layers/beauty.$F4.exr");
    run_ok(
        &dir,
        &[
            "render",
            &path_arg(&scene),
            "--frames",
            "1",
            "--format",
            "exr",
            "--aov",
            "normal,object_id",
            "--aov-output",
            "layers",
            "--out",
            &path_arg(&layered),
            "--width",
            "64",
            "--height",
            "64",
            "--samples",
            "1",
        ],
    );
    let parsed = parse_exr(&std::fs::read(dir.join("layers/beauty.0001.exr")).unwrap());
    let names = channel_names(&parsed);
    assert!(names.contains(&"R"));
    assert!(names.contains(&"normal.X"));
    assert!(names.contains(&"object_id.id"));
    assert!(!names.contains(&"depth.Z"));

    // Each AOV in its own EXR.
    let separate = dir.join("own/beauty.$F4.exr");
    run_ok(
        &dir,
        &[
            "render",
            &path_arg(&scene),
            "--frames",
            "1",
            "--format",
            "exr",
            "--aov",
            "normal,object_id,depth",
            "--aov-output",
            "files",
            "--out",
            &path_arg(&separate),
            "--width",
            "64",
            "--height",
            "64",
            "--samples",
            "1",
        ],
    );
    let beauty = parse_exr(&std::fs::read(dir.join("own/beauty.0001.exr")).unwrap());
    assert_eq!(channel_names(&beauty), vec!["B", "G", "R"]);
    let normal = parse_exr(&std::fs::read(dir.join("own/beauty.0001.normal.exr")).unwrap());
    assert_eq!(
        channel_names(&normal),
        vec!["normal.X", "normal.Y", "normal.Z"]
    );
    let object = parse_exr(&std::fs::read(dir.join("own/beauty.0001.object_id.exr")).unwrap());
    assert_eq!(channel_names(&object), vec!["object_id.id"]);
    let depth = parse_exr(&std::fs::read(dir.join("own/beauty.0001.depth.exr")).unwrap());
    assert_eq!(channel_names(&depth), vec!["depth.Z"]);
    assert!(
        depth
            .values
            .get("depth.Z")
            .unwrap()
            .iter()
            .any(|value| *value > 0.5)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn render_rop_node_drives_the_sequence_defaults() {
    let dir = temp_home("rop");
    let scene = write_scene(
        &dir,
        "rop.json",
        Some(vec![
            json!({"Text": "rop/rop.$F4.exr"}),
            json!({"Int": 2}),
            json!({"Int": 4}),
            json!({"Int": 1}),
            json!({"Enum": 1}),
            json!({"Enum": 1}),
            json!({"Text": "depth,normal"}),
            json!({"Enum": 0}),
            json!({"Bool": false}),
            json!({"Int": 64}),
            json!({"Int": 64}),
            json!({"Int": 1}),
            json!({"Bool": false}),
            json!({"Int": 4}),
        ]),
    );
    let stdout = run_ok(&dir, &["render", &path_arg(&scene)]);
    let lines: Vec<&str> = stdout
        .lines()
        .filter(|line| line.contains("frame "))
        .collect();
    assert_eq!(
        lines.len(),
        3,
        "Render ROP renders frames 2, 3 and 4:\n{stdout}"
    );
    for frame in [2, 3, 4] {
        let path = dir.join(format!("rop/rop.{frame:04}.exr"));
        assert!(
            path.is_file(),
            "Render ROP output missing: {}",
            path.display()
        );
    }
    let parsed = parse_exr(&std::fs::read(dir.join("rop/rop.0002.exr")).unwrap());
    let names = channel_names(&parsed);
    assert!(names.contains(&"depth.Z"));
    assert!(names.contains(&"normal.X"));
    assert!(
        parsed
            .channels
            .iter()
            .all(|(_, pixel_type)| *pixel_type == 2),
        "Render ROP precision 1 selects 32-bit float"
    );
    // A second run resumes and skips all three frames.
    let resumed = run_ok(&dir, &["render", &path_arg(&scene)]);
    assert_eq!(
        resumed
            .lines()
            .filter(|line| line.contains("skipped"))
            .count(),
        3,
        "{resumed}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn invalid_aov_names_fail_with_a_clear_error() {
    let dir = temp_home("bad-aov");
    let scene = write_scene(&dir, "scene.json", None);
    let output = stream(
        &dir,
        &["render", &path_arg(&scene), "--aov", "normal,bogus"],
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown AOV 'bogus'"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}
