use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[test]
fn mcp_addon_tools_install_list_and_remove() {
    let store = std::env::temp_dir().join(format!("stream-mcp-addons-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&store);
    std::fs::create_dir_all(&store).unwrap();
    let example = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples/addons/stream_trial.hda")
        .display()
        .to_string()
        .replace('\\', "\\\\");

    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("--mcp")
        .env("STREAM_ADDONS_DIR", &store)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());

    let mut send = |request: String| {
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
    };
    let mut recv = || {
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        line
    };

    send(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#
            .to_string(),
    );
    assert!(recv().contains("\"result\""));
    send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.to_string());

    // The three add-on tools are listed.
    send(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#.to_string());
    let tools = recv();
    for name in [
        "stream_addons_install",
        "stream_addons_list",
        "stream_addons_remove",
    ] {
        assert!(tools.contains(name), "missing tool {name}");
    }

    // Install returns the operator, parameters and promoted flags.
    send(format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"stream_addons_install","arguments":{{"path":"{example}"}}}}}}"#
    ));
    let installed = recv();
    assert!(!installed.contains("\"isError\":true"), "{installed}");
    assert!(
        installed.contains("Installed stream-trial-1-0-"),
        "{installed}"
    );
    assert!(installed.contains("Trial Operator"), "{installed}");
    assert!(
        installed.contains("promoted: amount, segments, twist"),
        "{installed}"
    );
    assert!(store.join("registry.json").exists());

    // A second install of the same operator is an error.
    send(format!(
        r#"{{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{{"name":"stream_addons_install","arguments":{{"path":"{example}"}}}}}}"#
    ));
    let again = recv();
    assert!(again.contains("\"isError\":true"), "{again}");
    assert!(again.contains("already installed as"), "{again}");

    // List shows the installed asset.
    send(
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"stream_addons_list","arguments":{}}}"#
            .to_string(),
    );
    let listed = recv();
    assert!(listed.contains("1 add-on(s)"), "{listed}");
    assert!(listed.contains("Trial Operator"), "{listed}");

    // Remove by operator type, then the list is empty.
    send(
        r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"stream_addons_remove","arguments":{"id":"stream::trial::1.0"}}}"#
            .to_string(),
    );
    let removed = recv();
    assert!(!removed.contains("\"isError\":true"), "{removed}");
    assert!(removed.contains("Removed stream-trial-1-0-"), "{removed}");
    send(
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"stream_addons_list","arguments":{}}}"#
            .to_string(),
    );
    let listed = recv();
    assert!(listed.contains("no add-ons installed"), "{listed}");

    // Removing something that is not installed is an error.
    send(
        r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"stream_addons_remove","arguments":{"id":"missing"}}}"#
            .to_string(),
    );
    let missing = recv();
    assert!(missing.contains("\"isError\":true"), "{missing}");
    assert!(missing.contains("no installed add-on matches"), "{missing}");

    let _ = child.kill();
    let _ = std::fs::remove_dir_all(&store);
}
