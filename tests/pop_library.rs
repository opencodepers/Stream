//! End-to-end check for the new POP library nodes through the MCP node API:
//! add a POP Network, switch on new library nodes, save/load the scene file
//! path and cook particles.

use std::io::{BufRead, Write};
use std::process::{Command, Stdio};

#[test]
fn pop_library_nodes_evaluate_in_a_scene_through_mcp() {
    let dir = std::env::temp_dir().join(format!("stream-pop-library-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let scene = dir.join("scene.json");
    std::fs::write(
        &scene,
        r#"{"app":"stream","version":2,"nodes":[{"title":"emitter","kind":"Grid","params":[{"Vec3":[2.4,0.0,2.4]},{"Int":16}],"pos":[0.0,0.0]},{"title":"pop","kind":"PopNetwork","params":[],"pos":[250.0,0.0]}],"edges":[{"from":0,"to":1,"slot":0}],"display":1,"active_camera":null,"playback":{"start":1.0,"end":120.0,"fps":24.0,"frame":1.0}}"#,
    )
    .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("--mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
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
        stdout.read_line(&mut line).unwrap();
        line
    };
    send(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
    );
    let init = recv();
    assert!(init.contains("\"result\""));
    send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    let call = |id: u32, name: &str, arguments: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{name}","arguments":{arguments}}}}}"#
        )
    };
    send(&call(
        2,
        "stream_open",
        &format!(
            r#"{{"path":"{}"}}"#,
            scene.display().to_string().replace('\\', "\\\\")
        ),
    ));
    let opened = recv();
    assert!(opened.contains("opened"), "open failed: {opened}");
    let params = [
        ("Birth", "false"),
        ("Emit velocity", "false"),
        ("Age", "false"),
        ("POP Source", "true"),
        ("Source rate", "48"),
        ("Source impulse", "2.5"),
        ("POP Attractor", "true"),
        ("Attractor strength", "1.5"),
        ("POP Replicate", "true"),
        ("Replicate count", "2"),
        ("POP Color", "true"),
        ("POP Sprite", "true"),
        ("Sprite size", "0.18"),
        ("Frame", "12"),
    ];
    let mut id = 4;
    for (name, value) in params {
        send(&call(
            id,
            "stream_set_parm",
            &format!(r#"{{"node":"pop","name":"{name}","value":"{value}"}}"#),
        ));
        let reply = recv();
        assert!(
            reply.contains("\"text\":\"set\""),
            "setting {name} failed: {reply}"
        );
        id += 1;
    }
    send(&call(id, "stream_cook", "{}"));
    let cooked = recv();
    assert!(cooked.contains("points "), "cook failed: {cooked}");
    let line = cooked
        .split("points ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0);
    assert!(
        line > 0,
        "the POP library chain produced no particles: {cooked}"
    );
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}
