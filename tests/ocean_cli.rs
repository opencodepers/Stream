//! The `stream ocean` CLI and the `stream_ocean_sim` MCP tool: a real ocean
//! spectrum and FLIP-driven surface through both entry points, including the
//! error paths.

use std::io::{BufRead, Write};
use std::process::{Command, Stdio};

fn small_flags() -> [&'static str; 16] {
    [
        "--frame",
        "4",
        "--container",
        "2.4,1.4,1.8",
        "--fill",
        "0.7",
        "--separation",
        "0.2",
        "--grid",
        "12",
        "--substeps",
        "1",
        "--voxel",
        "0.14",
        "--resolution",
        "24",
    ]
}

#[test]
fn ocean_cli_solves_a_preset_surface_and_reports_errors() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_stream"));
    command.args(["ocean", "--preset", "storm"]);
    command.args(small_flags());
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("ocean: preset Storm"), "{text}");
    assert!(text.contains("components 24"), "{text}");
    assert!(text.contains("significant_height"), "{text}");
    assert!(text.contains("triangles"), "{text}");
    assert!(text.contains("foam_coverage"), "{text}");
    assert!(text.contains("stepped 3"), "{text}");

    // A shaping flag without --preset switches to Custom and the control counts.
    let mut custom = Command::new(env!("CARGO_BIN_EXE_stream"));
    custom.args([
        "ocean",
        "--wind-speed",
        "6",
        "--wave-scale",
        "0.8",
        "--choppiness",
        "0.2",
        "--foam-threshold",
        "0.5",
    ]);
    custom.args(small_flags());
    let output = custom.output().unwrap();
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("ocean: preset Custom"), "{text}");
    assert!(text.contains("wind 6.0 m/s"), "{text}");
    assert!(text.contains("wave_scale 0.80"), "{text}");
    assert!(text.contains("choppiness 0.20"), "{text}");

    // An unknown preset and an unknown flag are clear errors, exit code 1.
    let bad = Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(["ocean", "--preset", "tsunami"])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    assert!(
        String::from_utf8_lossy(&bad.stderr)
            .contains("--preset needs calm, swell, storm or custom"),
        "{}",
        String::from_utf8_lossy(&bad.stderr)
    );
    let unknown = Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(["ocean", "--bogus", "1"])
        .output()
        .unwrap();
    assert!(!unknown.status.success());
    assert!(
        String::from_utf8_lossy(&unknown.stderr).contains("unknown flag --bogus"),
        "{}",
        String::from_utf8_lossy(&unknown.stderr)
    );
    let missing = Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(["ocean", "--wind-speed"])
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("needs a value"));

    // --save-scene writes a scene with both nodes and the display flag set.
    let dir = std::env::temp_dir().join("stream-ocean-cli");
    let _ = std::fs::create_dir_all(&dir);
    let scene = dir.join("ocean.json");
    let _ = std::fs::remove_file(&scene);
    let mut save = Command::new(env!("CARGO_BIN_EXE_stream"));
    save.args(["ocean", "--preset", "calm", "--save-scene"]);
    save.arg(&scene);
    save.args(small_flags());
    let output = save.output().unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = std::fs::read_to_string(&scene).unwrap();
    assert!(text.contains("\"kind\": \"OceanSpectrum\""), "{text}");
    assert!(text.contains("\"kind\": \"OceanSurface\""), "{text}");
    assert!(text.contains("\"display\""), "{text}");
    let _ = std::fs::remove_file(&scene);
}

#[test]
fn mcp_ocean_tool_solves_and_reports_bad_presets() {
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

    send(
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"stream_ocean_sim","arguments":{"preset":"swell","frame":4,"resolution":24,"container":"2.4,1.4,1.8","fill":0.7,"separation":0.2,"grid":12,"substeps":1,"voxel":0.14}}}"#,
    );
    let line = recv();
    assert!(!line.contains("\"isError\":true"), "{line}");
    assert!(line.contains("ocean: preset Swell"), "{line}");
    assert!(line.contains("triangles"), "{line}");

    send(
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"stream_ocean_sim","arguments":{"preset":"tsunami"}}}"#,
    );
    let line = recv();
    assert!(line.contains("\"isError\":true"), "{line}");
    assert!(
        line.contains("preset needs calm, swell, storm or custom"),
        "{line}"
    );

    let _ = child.kill();
    let _ = child.wait();
}
