//! Proof tests for HDR environment lights through the CLI: the env map
//! parameters round-trip through `stream lights --save`, a real path-traced
//! render loads a `.hdr` map, and missing or broken maps warn and fall back
//! to the Color/Intensity light.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-env-light-{name}-{}-{}",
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

fn run_ok(home: &Path, args: &[&str]) -> String {
    let output = run_stream(home, args);
    assert!(
        output.status.success(),
        "stream {args:?} failed\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// A tiny flat-RGBE Radiance file: 4x2, top row radiance 1, bottom row black.
fn write_tiny_hdr(path: &Path) {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 4\n");
    for _ in 0..4 {
        bytes.extend_from_slice(&[128, 128, 128, 129]);
    }
    for _ in 0..4 {
        bytes.extend_from_slice(&[0, 0, 0, 0]);
    }
    std::fs::write(path, bytes).expect("write hdr");
}

fn env_scene(dir: &Path, name: &str, env_map: &str) -> PathBuf {
    let light = json!({
        "title": "env light", "kind": "Light",
        "params": [
            {"Enum": 5}, {"Color": [1.0, 0.5, 0.25]}, {"Float": 2.0},
            {"Vec3": [0.0, 3.0, 0.0]}, {"Vec3": [0.0, 0.0, 0.0]},
            {"Float": 45.0}, {"Float": 1.0}, {"Float": 1.0},
            {"Enum": 0}, {"Text": ""}, {"Enum": 0}, {"Text": ""},
            {"Enum": 0}, {"Enum": 0}, {"Float": 0.0}, {"Float": 1.0},
            {"Text": ""}, {"Text": ""},
            {"Text": env_map}, {"Float": 1.0}, {"Float": 0.0},
            {"Color": [1.0, 1.0, 1.0]}
        ],
        "pos": [0.0, 0.0]
    });
    let scene = json!({
        "app": "stream", "version": 3, "nodes": [light], "edges": [],
        "display": 0, "active_camera": null,
        "playback": {"start": 1.0, "end": 24.0, "fps": 24.0, "frame": 1.0}
    });
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_string_pretty(&scene).unwrap()).expect("write scene");
    path
}

#[test]
fn env_map_parameters_round_trip_through_cli_and_saved_scene() {
    let home = temp_home("params");
    let hdr = home.join("sky.hdr");
    write_tiny_hdr(&hdr);
    let scene = env_scene(&home, "env.json", "");
    let hdr_arg = hdr.to_str().unwrap();

    let out = run_ok(
        &home,
        &[
            "lights",
            scene.to_str().unwrap(),
            "--node",
            "env light",
            "--env-map",
            hdr_arg,
            "--env-intensity",
            "2.5",
            "--env-rotation",
            "45",
            "--env-tint",
            "0.25,0.5,1.0",
            "--save",
        ],
    );
    assert!(out.contains(&format!("env_map='{hdr_arg}'")), "{out}");
    assert!(out.contains("env_intensity=2.500"), "{out}");
    assert!(out.contains("env_rotation=45.000"), "{out}");
    assert!(out.contains("env_tint=0.250,0.500,1.000"), "{out}");

    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(&scene).unwrap()).expect("saved scene json");
    let params = &saved["nodes"][0]["params"];
    assert_eq!(params[18], json!({"Text": hdr_arg}));
    assert_eq!(params[19], json!({"Float": 2.5}));
    assert_eq!(params[20], json!({"Float": 45.0}));
    assert_eq!(params[21], json!({"Color": [0.25, 0.5, 1.0]}));

    let again = run_ok(
        &home,
        &["lights", scene.to_str().unwrap(), "--node", "env light"],
    );
    assert!(again.contains("env_intensity=2.500"), "{again}");
}

#[test]
fn path_traced_render_loads_a_hdr_map_and_warns_on_missing_or_broken_maps() {
    let home = temp_home("render");
    let hdr = home.join("sky.hdr");
    write_tiny_hdr(&hdr);
    let scene = env_scene(&home, "env.json", hdr.to_str().unwrap());
    let out = home.join("lit.png");
    run_ok(
        &home,
        &[
            "render",
            scene.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--width",
            "64",
            "--height",
            "48",
            "--samples",
            "8",
            "--path-trace",
            "--overwrite",
        ],
    );
    let png = std::fs::read(&out).expect("read png");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert!(png.len() > 200, "the PNG has image data");

    // Missing map: render still succeeds and prints a clear warning.
    let missing = env_scene(&home, "missing.json", "no/such/sky.hdr");
    let out_missing = home.join("missing.png");
    let output = run_stream(
        &home,
        &[
            "render",
            missing.to_str().unwrap(),
            "--out",
            out_missing.to_str().unwrap(),
            "--width",
            "64",
            "--height",
            "48",
            "--samples",
            "4",
            "--path-trace",
            "--overwrite",
        ],
    );
    assert!(output.status.success(), "missing map falls back");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("using Color/Intensity fallback"),
        "{stderr}"
    );
    assert!(stderr.contains("no/such/sky.hdr"), "{stderr}");
    assert!(out_missing.exists());

    // Broken map: same fallback, with the format error.
    let broken_hdr = home.join("broken.hdr");
    std::fs::write(&broken_hdr, b"this is not an environment map").unwrap();
    let broken = env_scene(&home, "broken.json", broken_hdr.to_str().unwrap());
    let out_broken = home.join("broken.png");
    let output = run_stream(
        &home,
        &[
            "render",
            broken.to_str().unwrap(),
            "--out",
            out_broken.to_str().unwrap(),
            "--width",
            "64",
            "--height",
            "48",
            "--samples",
            "4",
            "--path-trace",
            "--overwrite",
        ],
    );
    assert!(output.status.success(), "broken map falls back");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("using Color/Intensity fallback"),
        "{stderr}"
    );
    assert!(stderr.contains("broken.hdr"), "{stderr}");
    assert!(out_broken.exists());
}
