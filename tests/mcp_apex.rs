use std::io::{BufRead, Write};
use std::process::{Command, Stdio};

#[test]
fn mcp_apex_tools_work_over_json_rpc() {
    let dir = std::env::temp_dir().join("stream-mcp-apex");
    let _ = std::fs::create_dir_all(&dir);
    let scene = dir.join("scene.json");
    std::fs::write(
        &scene,
        r#"{"app":"stream","version":2,"nodes":[],"edges":[],"display":null,"active_camera":null,"playback":{"start":1.0,"end":120.0,"fps":24.0,"frame":1.0}}"#,
    )
    .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("--mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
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
    assert!(recv().contains("\"result\""));
    send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);

    send(&format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"stream_open","arguments":{{"path":"{}"}}}}}}"#,
        scene.display().to_string().replace('\\', "\\\\")
    ));
    assert!(!recv().contains("\"isError\":true"));

    send(
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"stream_apex_rig","arguments":{"joints":4}}}"#,
    );
    assert!(recv().contains("rig"));

    send(
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"stream_apex_pose","arguments":{"joint":1,"rx":0,"ry":90,"rz":0}}}"#,
    );
    assert!(recv().contains("posed"));

    send(
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"stream_apex_cook","arguments":{"frame":1}}}"#,
    );
    let cooked = recv();
    assert!(cooked.contains("points"));
    assert!(cooked.contains("prims"));

    let _ = child.kill();
}
