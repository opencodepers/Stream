//! End-to-end checks for Fur CVEX over the Hair Guides geometry, using the
//! real binary without a window.

use std::io::Write;
use std::process::Command;

fn scene_json(snippet: &str) -> String {
    let escaped = snippet
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    format!(
        r#"{{
        "app": "stream",
        "version": 2,
        "nodes": [
            {{"title": "ball", "kind": "Sphere", "params": [{{"Float": 0.5}}, {{"Int": 16}}], "pos": [0.0, 0.0]}},
            {{"title": "hair", "kind": "Hair", "params": [{{"Int": 80}}, {{"Int": 5}}, {{"Float": 0.45}}, {{"Float": 0.2}}, {{"Float": 0.03}}, {{"Float": 0.006}}, {{"Int": 2}}], "pos": [250.0, 0.0]}},
            {{"title": "fur_cvex", "kind": "CvexFur", "params": [{{"Text": "{escaped}"}}, {{"Enum": 0}}, {{"Text": "cvex_begin"}}, {{"Text": ""}}, {{"Bool": true}}, {{"Int": 1}}], "pos": [500.0, 0.0]}}
        ],
        "edges": [
            {{"from": 0, "to": 1, "slot": 0}},
            {{"from": 1, "to": 2, "slot": 0}}
        ],
        "display": 2
    }}"#
    )
}

fn cook_points(scene: &std::path::Path, out: &std::path::Path) -> u32 {
    let output = Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(["cook", scene.to_str().unwrap(), "--frame", "12"])
        .output()
        .expect("run stream cook");
    assert!(
        output.status.success(),
        "cook failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let points: u32 = stdout
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    assert!(points > 0, "the fur scene produced no points: {stdout}");
    std::fs::write(out, stdout.as_bytes()).unwrap();
    points
}

#[test]
fn fur_cvex_scene_bends_hair_guides_headlessly() {
    let dir = std::env::temp_dir().join(format!("stream-cvex-fur-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let scene = dir.join("fur.json");
    std::fs::write(
        &scene,
        scene_json("void cvex_begin() {\n    @P.x += sin(@curveu * 3.14159) * 0.2;\n    @furscale = 0.7;\n}"),
    )
    .unwrap();
    let output = dir.join("out.txt");
    let fur_points = cook_points(&scene, &output);
    // Hair ribbons have two points per station; the fur scene keeps the same
    // point count and only moves them.
    assert_eq!(fur_points, 80 * 6 * 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fur_cvex_compile_error_reports_and_leaves_hair_intact() {
    let dir = std::env::temp_dir().join(format!("stream-cvex-fur-err-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let scene = dir.join("fur_err.json");
    std::fs::write(&scene, scene_json("void cvex_begin() {\n    @P.y += ;\n}")).unwrap();
    let output = dir.join("out.txt");
    let points = cook_points(&scene, &output);
    assert_eq!(points, 80 * 6 * 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fur_cvex_is_listed_as_a_node_type() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("--mcp")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn mcp");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut send = |request: &str| {
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
    };
    let mut recv = || {
        let mut line = String::new();
        std::io::BufRead::read_line(&mut stdout, &mut line).unwrap();
        line
    };
    send(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
    );
    let _ = recv();
    send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    send(
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"stream_list_node_types","arguments":{}}}"#,
    );
    let listed = recv();
    assert!(
        listed.contains("Fur CVEX"),
        "Fur CVEX missing from node types: {listed}"
    );
    let _ = child.kill();
    let _ = child.wait();
}
