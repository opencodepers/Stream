//! End-to-end checks for Houdini `.bgeo` / gzip `.bgeo.sc` geometry through
//! the CLI export, the File SOP importer (including inline browser-style
//! references) and MCP `stream_export`.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MAGIC: [u8; 5] = [0x7f, b'N', b'S', b'J', b'b'];

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-bgeo-{name}-{}-{}",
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

#[allow(dead_code)]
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

fn write_scene(dir: &Path, name: &str, nodes: Value, display: usize) -> PathBuf {
    let scene = json!({
        "app": "stream",
        "version": 3,
        "nodes": nodes,
        "edges": [],
        "display": display,
        "active_camera": null,
        "playback": {"start": 1.0, "end": 24.0, "fps": 24.0, "frame": 1.0}
    });
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_string_pretty(&scene).unwrap()).expect("write scene");
    path
}

fn box_scene(dir: &Path, name: &str) -> PathBuf {
    write_scene(
        dir,
        name,
        json!([{
            "title": "box1",
            "kind": "Box",
            "params": [{"Vec3": [1.0, 1.0, 1.0]}, {"Int": 1}],
            "pos": [40.0, 40.0]
        }]),
        0,
    )
}

fn file_scene(dir: &Path, name: &str, reference: &str) -> PathBuf {
    write_scene(
        dir,
        name,
        json!([{
            "title": "file1",
            "kind": "File",
            "params": [{"Text": reference}],
            "pos": [40.0, 40.0]
        }]),
        0,
    )
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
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

#[test]
fn cli_export_writes_bgeo_and_gzip_bgeo_sc_and_file_sop_reads_them() {
    let home = temp_home("cli");
    let scene = box_scene(&home, "box.json");

    // The Box SOP is 6 quads (12 triangles). Export keeps the quads.
    assert!(
        run_ok(&home, &["cook", scene.to_str().unwrap()]).contains("points 24 prims 6"),
        "box scene cooks 6 quads"
    );

    let plain = home.join("box.bgeo");
    let out = run_ok(
        &home,
        &[
            "export",
            scene.to_str().unwrap(),
            "--bgeo",
            plain.to_str().unwrap(),
        ],
    );
    assert!(out.contains("wrote"), "{out}");
    let plain_bytes = std::fs::read(&plain).expect("read plain bgeo");
    assert_eq!(&plain_bytes[..5], &MAGIC, "binary JSON magic");
    assert!(
        plain_bytes
            .windows(11)
            .any(|window| window == b"fileversion"),
        "the tree starts with the fileversion field"
    );
    assert!(
        plain_bytes
            .windows(11)
            .any(|window| window == b"Polygon_run"),
        "the polygon primitive is named in the tree"
    );

    let compressed = home.join("box.bgeo.sc");
    let out = run_ok(
        &home,
        &[
            "export",
            scene.to_str().unwrap(),
            "--bgeo",
            compressed.to_str().unwrap(),
        ],
    );
    assert!(out.contains("wrote"), "{out}");
    let compressed_bytes = std::fs::read(&compressed).expect("read bgeo.sc");
    assert_eq!(&compressed_bytes[..2], &[0x1f, 0x8b], "gzip magic");
    assert!(
        compressed_bytes.len() < plain_bytes.len(),
        "gzip shrinks the box tree"
    );

    // The File SOP reads both containers back as the same 6 mixed-size quads.
    for (name, reference) in [
        ("plain.json", plain.to_string_lossy().into_owned()),
        ("compressed.json", compressed.to_string_lossy().into_owned()),
    ] {
        let import = file_scene(&home, name, &reference);
        let cooked = run_ok(&home, &["cook", import.to_str().unwrap()]);
        assert_eq!(cooked.trim(), "points 24 prims 6", "{name}: {cooked}");
    }

    // A browser-style inline reference (the File picker produces this shape)
    // decodes through the same importer.
    let inline = format!(
        "data:application/octet-stream;name=box.bgeo.sc;base64,{}",
        base64(&compressed_bytes)
    );
    let inline_scene = file_scene(&home, "inline.json", &inline);
    let cooked = run_ok(&home, &["cook", inline_scene.to_str().unwrap()]);
    assert_eq!(cooked.trim(), "points 24 prims 6", "inline: {cooked}");

    // A `.bgeo.sc` that is not gzip is refused by the importer: the File SOP
    // stays empty. The unit tests check the "not gzip-compressed" message.
    let fake = home.join("fake.bgeo.sc");
    std::fs::write(&fake, &plain_bytes).expect("write fake sc");
    let fake_scene = file_scene(&home, "fake.json", fake.to_str().unwrap());
    let cooked = run_ok(&home, &["cook", fake_scene.to_str().unwrap()]);
    assert_eq!(
        cooked.trim(),
        "points 0 prims 0",
        "non-gzip .bgeo.sc stays empty"
    );
}

#[test]
fn mcp_stream_export_writes_bgeo_and_bgeo_sc() {
    let home = temp_home("mcp");
    let scene = box_scene(&home, "scene.json");
    let escape = |path: &Path| path.display().to_string().replace('\\', "\\\\");

    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("--mcp")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn mcp");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut send = |request: String| {
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
    };
    let mut recv = || {
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        line
    };
    let call = |id: u32, name: &str, args: Value| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {"name": name, "arguments": args}
        })
        .to_string()
    };

    send(
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}
        })
        .to_string(),
    );
    assert!(recv().contains("\"result\""));
    send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string());

    send(call(2, "stream_open", json!({"path": escape(&scene)})));
    assert!(!recv().contains("\"isError\":true"));

    let plain = home.join("mcp.bgeo");
    send(call(
        3,
        "stream_export",
        json!({"format": "bgeo", "path": escape(&plain)}),
    ));
    let response = recv();
    assert!(
        response.contains("wrote") && !response.contains("\"isError\":true"),
        "MCP bgeo export failed: {response}"
    );
    let plain_bytes = std::fs::read(&plain).expect("read mcp.bgeo");
    assert_eq!(&plain_bytes[..5], &MAGIC);

    let compressed = home.join("mcp.bgeo.sc");
    send(call(
        4,
        "stream_export",
        json!({"format": "bgeo", "path": escape(&compressed)}),
    ));
    let response = recv();
    assert!(
        response.contains("wrote") && !response.contains("\"isError\":true"),
        "MCP bgeo.sc export failed: {response}"
    );
    let compressed_bytes = std::fs::read(&compressed).expect("read mcp.bgeo.sc");
    assert_eq!(&compressed_bytes[..2], &[0x1f, 0x8b]);

    // The File SOP reads the MCP-exported file too.
    let import = file_scene(&home, "mcp_import.json", plain.to_str().unwrap());
    let cooked = run_ok(&home, &["cook", import.to_str().unwrap()]);
    assert_eq!(cooked.trim(), "points 24 prims 6");
    let _ = child.kill();
}
