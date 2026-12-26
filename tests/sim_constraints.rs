//! End-to-end checks for the Constraint Network SOP and the constrained RBD
//! solve, using the real binary without a window.

use std::io::Write;
use std::process::Command;

#[test]
fn constraint_network_scene_cooks_headlessly_and_keeps_points() {
    let dir = std::env::temp_dir().join(format!("stream-sim-constraints-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let scene = dir.join("constraints.json");
    let text = r#"{
        "app": "stream",
        "version": 2,
        "nodes": [
            {"title": "block", "kind": "Box", "params": [
                {"Vec3": [1.2, 1.2, 1.2]}, {"Int": 2}
            ], "pos": [0.0, 0.0]},
            {"title": "lift", "kind": "Transform", "params": [
                {"Vec3": [0.0, 2.2, 0.0]}, {"Vec3": [0.0, 0.0, 0.0]},
                {"Vec3": [1.0, 1.0, 1.0]}, {"Float": 1.0}
            ], "pos": [200.0, 0.0]},
            {"title": "fracture", "kind": "Fracture", "params": [
                {"Int": 4}, {"Int": 3}, {"Float": 0.3}, {"Float": 0.25},
                {"Vec3": [0.0, 0.0, 0.0]}, {"Float": 0.8}, {"Float": 0.0},
                {"Float": 0.0}, {"Bool": true}
            ], "pos": [400.0, 0.0]},
            {"title": "constraints", "kind": "ConstraintNetwork", "params": [
                {"Enum": 3}, {"Text": ""}, {"Float": 10.0}, {"Float": 0.9},
                {"Float": 0.15}, {"Float": 2.0}, {"Float": 0.25},
                {"Vec3": [0.0, 1.0, 0.0]}, {"Float": -45.0}, {"Float": 45.0},
                {"Int": -1}, {"Float": 0.0}
            ], "pos": [600.0, 0.0]},
            {"title": "ground", "kind": "CollisionGround", "params": [
                {"Float": 0.0}, {"Float": 0.45}, {"Float": 0.2}, {"Bool": false}
            ], "pos": [600.0, 200.0]},
            {"title": "solve", "kind": "RbdSolve", "params": [
                {"Float": 24.0}, {"Float": -9.8}, {"Float": 0.0},
                {"Vec3": [0.0, 0.0, 0.0]}, {"Float": 0.0},
                {"Float": 0.2}, {"Float": 0.45}, {"Bool": false},
                {"Float": 0.08}, {"Int": 3}, {"Float": 24.0},
                {"Int": 1}, {"Int": 60}, {"Int": 5},
                {"Text": ""}, {"Bool": false}, {"Bool": false}
            ], "pos": [820.0, 0.0]}
        ],
        "edges": [
            {"from": 0, "to": 1, "slot": 0},
            {"from": 1, "to": 2, "slot": 0},
            {"from": 2, "to": 3, "slot": 0},
            {"from": 2, "to": 5, "slot": 0},
            {"from": 4, "to": 5, "slot": 1},
            {"from": 3, "to": 5, "slot": 2}
        ],
        "display": 5
    }"#;
    std::fs::write(&scene, text).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(["cook", scene.to_str().unwrap(), "--frame", "24"])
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
    assert!(
        points > 0,
        "the constrained RBD solve produced no points: {stdout}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn constraint_network_is_listed_as_a_node_type() {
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
        listed.contains("Constraint Network"),
        "Constraint Network missing from node types: {listed}"
    );
    let _ = child.kill();
    let _ = child.wait();
}
