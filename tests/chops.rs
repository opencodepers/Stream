//! CHOP channels: wave, LFO, math, lag, limit and rename nodes, timeline
//! evaluation, parameter export and restore, scene JSON channels, the pane
//! viewer, CLI, MCP and `hou.ChopNet` helpers.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-chops-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos())
    ));
    std::fs::create_dir_all(&home).expect("create temp home");
    home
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

fn run_err(home: &Path, args: &[&str]) -> String {
    let output = stream(home, args);
    assert!(
        !output.status.success(),
        "stream {args:?} unexpectedly succeeded: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn path_arg(path: &Path) -> String {
    path.to_str().expect("path").to_string()
}

fn hython(home: &Path, name: &str, scene: &Path, body: &str) -> String {
    let script = home.join(name);
    std::fs::write(&script, format!("import hou\n{body}\n")).expect("write python script");
    let script_arg = path_arg(&script);
    let scene_arg = path_arg(scene);
    run_ok(
        home,
        &[
            "hython",
            "--no-startup-scripts",
            &script_arg,
            "--scene",
            &scene_arg,
        ],
    )
}

fn node(id: u32, kind: &str, name: &str, inputs: &[u32], values: &[f32], text: &str) -> String {
    let inputs = inputs
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let values = values
        .iter()
        .map(|value| format!("{value:?}"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"id":{id},"kind":"{kind}","name":"{name}","inputs":[{inputs}],"values":[{values}],"text":"{text}"}}"#
    )
}

fn fixture(home: &Path) -> PathBuf {
    let out = home.join("scene.json");
    let out_text = path_arg(&out);
    let waves = format!(
        r#"{{"nodes":[{},{},{},{},{},{},{}],"output":7}}"#,
        node(1, "Wave", "sine", &[], &[0.0, 2.0, 1.0, 0.0, 0.0], ""),
        node(2, "Wave", "square", &[], &[1.0, 2.0, 1.0, 0.0, 0.0], ""),
        node(3, "Wave", "triangle", &[], &[2.0, 2.0, 1.0, 0.0, 0.0], ""),
        node(4, "Wave", "saw", &[], &[3.0, 2.0, 1.0, 0.0, 0.0], ""),
        node(5, "Merge", "", &[1, 2], &[], ""),
        node(6, "Merge", "", &[5, 3], &[], ""),
        node(7, "Merge", "", &[6, 4], &[], ""),
    );
    let phase = format!(
        r#"{{"nodes":[{}],"output":1}}"#,
        node(1, "Wave", "wave", &[], &[0.0, 2.0, 0.5, 0.25, 1.0], "")
    );
    let lfo = format!(
        r#"{{"nodes":[{}],"output":1}}"#,
        node(1, "Lfo", "pulse", &[], &[1.0, 2.0, 3.0, 1.0, 0.0], "")
    );
    let limit = format!(
        r#"{{"nodes":[{},{}],"output":2}}"#,
        node(1, "Wave", "triangle", &[], &[2.0, 2.0, 1.0, 0.0, 0.0], ""),
        node(2, "Limit", "", &[1], &[-0.5, 0.5], ""),
    );
    let rename = format!(
        r#"{{"nodes":[{},{}],"output":2}}"#,
        node(1, "Constant", "old", &[], &[5.0], ""),
        node(2, "Channel Rename", "titled", &[1], &[], ""),
    );
    let math_add = format!(
        r#"{{"nodes":[{}],"output":1}}"#,
        node(1, "Math", "sum", &[], &[0.0, 2.0, 3.0, 0.0, 1.0], "")
    );
    let math_mul = format!(
        r#"{{"nodes":[{}],"output":1}}"#,
        node(1, "Math", "product", &[], &[1.0, 2.0, 3.0, 0.0, 1.0], "")
    );
    let math_clamp = format!(
        r#"{{"nodes":[{}],"output":1}}"#,
        node(1, "Math", "clamped", &[], &[3.0, 5.0, 1.0, 0.0, 1.0], "")
    );
    let math_fit = format!(
        r#"{{"nodes":[{},{}],"output":2}}"#,
        node(1, "Wave", "wave", &[], &[0.0, 1.0, 1.0, 0.0, 0.0], ""),
        node(2, "Math", "fit", &[1], &[4.0, 1.0, 1.0, 0.0, 10.0], ""),
    );
    let lag = format!(
        r#"{{"nodes":[{},{}],"output":2}}"#,
        node(1, "Constant", "step", &[], &[1.0], ""),
        node(2, "Lag", "", &[1], &[0.1, 2.0], ""),
    );
    let noise = format!(
        r#"{{"nodes":[{}],"output":1}}"#,
        node(1, "Noise", "grain", &[], &[2.0, 1.0, 0.0, 0.0], "")
    );
    let drive = format!(
        r#"{{"nodes":[{},{}],"output":2}}"#,
        node(1, "Constant", "value", &[], &[3.0], ""),
        node(2, "Export", "", &[1], &[], "box1.size.x"),
    );
    let body = format!(
        r#"obj = hou.node('/obj')
obj.createNode('Box', 'box1')
def net(name, text):
    n = obj.createNode('ChopNetwork', name)
    n.parm('CHOP graph').set(text)
net('chop1', {drive:?})
net('waves', {waves:?})
net('wave_phase', {phase:?})
net('lfo', {lfo:?})
net('limit', {limit:?})
net('rename', {rename:?})
net('math_add', {math_add:?})
net('math_mul', {math_mul:?})
net('math_clamp', {math_clamp:?})
net('math_fit', {math_fit:?})
net('lag', {lag:?})
net('noise', {noise:?})
hou.hipFile.save({out_text:?})"#
    );
    let script = home.join("fixture.py");
    std::fs::write(&script, body).expect("write fixture script");
    let script_arg = path_arg(&script);
    run_ok(
        home,
        &[
            "hython",
            "--no-startup-scripts",
            &script_arg,
            "--save",
            &out_text,
        ],
    );
    out
}

fn parse_eval(out: &str, channel: &str) -> f32 {
    let prefix = format!("{channel} = ");
    out.lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("no {channel} in {out}"))
        .trim()
        .parse()
        .expect("float value")
}

#[test]
fn chop_cli_lists_channels_and_evaluates_wave_operators() {
    let home = temp_home("cli");
    let scene = fixture(&home);
    let scene_arg = path_arg(&scene);

    let listed = run_ok(&home, &["chop", &scene_arg, "--net", "waves", "--list"]);
    assert!(listed.contains("4 channels"), "unexpected list: {listed}");
    for name in ["sine", "square", "triangle", "saw"] {
        assert!(listed.contains(name), "missing channel {name}: {listed}");
    }

    let eval = run_ok(
        &home,
        &["chop", &scene_arg, "--net", "waves", "--eval", "7"],
    );
    assert!((parse_eval(&eval, "sine") - 2.0).abs() < 1e-4, "{eval}");
    assert!((parse_eval(&eval, "square") - 2.0).abs() < 1e-4, "{eval}");
    assert!((parse_eval(&eval, "triangle") - 2.0).abs() < 1e-4, "{eval}");
    assert!((parse_eval(&eval, "saw") - 1.0).abs() < 1e-4, "{eval}");

    let one = run_ok(
        &home,
        &[
            "chop",
            &scene_arg,
            "--net",
            "waves",
            "--eval",
            "7",
            "--channel",
            "sine",
        ],
    );
    assert!(one.contains("sine = 2.000000"), "{one}");
    assert!(!one.contains("square ="), "{one}");

    let phase = run_ok(
        &home,
        &["chop", &scene_arg, "--net", "wave_phase", "--eval", "4"],
    );
    assert!((parse_eval(&phase, "wave") - 1.0).abs() < 1e-4, "{phase}");
    let phase = run_ok(
        &home,
        &["chop", &scene_arg, "--net", "wave_phase", "--eval", "7"],
    );
    assert!((parse_eval(&phase, "wave") + 1.0).abs() < 1e-4, "{phase}");

    let lfo = run_ok(&home, &["chop", &scene_arg, "--net", "lfo", "--eval", "4"]);
    assert!((parse_eval(&lfo, "pulse") - 4.0).abs() < 1e-4, "{lfo}");
    let lfo = run_ok(&home, &["chop", &scene_arg, "--net", "lfo", "--eval", "10"]);
    assert!((parse_eval(&lfo, "pulse") + 2.0).abs() < 1e-4, "{lfo}");

    let limit = run_ok(
        &home,
        &["chop", &scene_arg, "--net", "limit", "--eval", "7"],
    );
    assert!(
        (parse_eval(&limit, "triangle") - 0.5).abs() < 1e-4,
        "{limit}"
    );

    let rename = run_ok(
        &home,
        &["chop", &scene_arg, "--net", "rename", "--eval", "1"],
    );
    assert!(
        (parse_eval(&rename, "titled") - 5.0).abs() < 1e-4,
        "{rename}"
    );
    assert!(!rename.contains("old ="), "{rename}");

    let add = run_ok(
        &home,
        &["chop", &scene_arg, "--net", "math_add", "--eval", "1"],
    );
    assert!((parse_eval(&add, "sum") - 5.0).abs() < 1e-4, "{add}");
    let mul = run_ok(
        &home,
        &["chop", &scene_arg, "--net", "math_mul", "--eval", "1"],
    );
    assert!((parse_eval(&mul, "product") - 6.0).abs() < 1e-4, "{mul}");
    let clamp = run_ok(
        &home,
        &["chop", &scene_arg, "--net", "math_clamp", "--eval", "1"],
    );
    assert!(
        (parse_eval(&clamp, "clamped") - 1.0).abs() < 1e-4,
        "{clamp}"
    );
    let fit = run_ok(
        &home,
        &["chop", &scene_arg, "--net", "math_fit", "--eval", "7"],
    );
    assert!((parse_eval(&fit, "fit") - 10.0).abs() < 1e-4, "{fit}");

    let lag = run_ok(&home, &["chop", &scene_arg, "--net", "lag", "--eval", "1"]);
    let value = parse_eval(&lag, "step");
    assert!((value - 0.833333).abs() < 1e-3, "{lag}");

    let noise = run_ok(&home, &["chop", &scene_arg, "--net", "noise", "--list"]);
    assert!(
        noise.contains("grain") && noise.contains("240 samples"),
        "{noise}"
    );
    let noise = run_ok(
        &home,
        &["chop", &scene_arg, "--net", "noise", "--eval", "2"],
    );
    let value = parse_eval(&noise, "grain");
    assert!(value.is_finite() && value.abs() <= 2.0, "{noise}");

    // Saving the scene writes the channel snapshot into the scene JSON.
    run_ok(
        &home,
        &[
            "chop", &scene_arg, "--net", "waves", "--eval", "7", "--save",
        ],
    );
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&scene).expect("read scene")).expect("json");
    let waves = &saved["channels"]["waves"];
    assert_eq!(waves["name"], "chop");
    assert_eq!(waves["rate"], 24.0);
    assert_eq!(waves["fps"], 24.0);
    assert_eq!(waves["start"], 1.0);
    let names: Vec<&str> = waves["channels"]
        .as_array()
        .expect("channels array")
        .iter()
        .map(|channel| channel["name"].as_str().expect("channel name"))
        .collect();
    assert_eq!(names, ["sine", "square", "triangle", "saw"]);
    assert_eq!(
        waves["channels"][0]["samples"]
            .as_array()
            .expect("samples")
            .len(),
        240
    );

    let error = run_err(&home, &["chop", &scene_arg, "--net", "missing", "--list"]);
    assert!(error.contains("no CHOP Network named missing"), "{error}");
}

#[test]
fn chop_export_drives_parameter_and_removing_it_restores_the_value() {
    let home = temp_home("export");
    let scene = fixture(&home);
    let scene_arg = path_arg(&scene);

    let range = |home: &Path, scene: &Path| -> String {
        hython(
            home,
            "range.py",
            scene,
            "geo = hou.node('/obj/box1').geometry()\n\
             xs = [p.position().x for p in geo.points()]\n\
             print('XRANGE %.3f %.3f' % (min(xs), max(xs)))",
        )
    };

    // The Export node in chop1 drives box1.size.x at 3, so the box is 3 wide.
    let before = range(&home, &scene);
    assert!(before.contains("XRANGE -1.500 1.500"), "{before}");
    let export_eval = run_ok(&home, &["chop", &scene_arg, "--eval", "1"]);
    assert!(
        export_eval.contains("export box1.size.x channel value value 3.000000"),
        "{export_eval}"
    );

    // Remove the export; the parameter goes back to its own value of 1.
    let removed = run_ok(
        &home,
        &[
            "chop",
            &scene_arg,
            "--unexport",
            "box1.size.x",
            "--eval",
            "1",
            "--save",
        ],
    );
    assert!(removed.contains("removed 1 export(s)"), "{removed}");
    let restored = range(&home, &scene);
    assert!(restored.contains("XRANGE -0.800 0.800"), "{restored}");
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&scene).expect("read scene")).expect("json");
    assert!(
        saved["channels"]["chop1"]["exports"]
            .as_array()
            .is_none_or(|exports| exports.is_empty()),
        "export should be gone: {}",
        saved["channels"]["chop1"]
    );

    // Export again from the CLI; it takes over again and is saved.
    let added = run_ok(
        &home,
        &[
            "chop",
            &scene_arg,
            "--export",
            "box1.size.x",
            "--channel",
            "value",
            "--eval",
            "1",
            "--save",
        ],
    );
    assert!(
        added.contains("exported box1.size.x <- channel value on chop1"),
        "{added}"
    );
    let driven = range(&home, &scene);
    assert!(driven.contains("XRANGE -1.500 1.500"), "{driven}");
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&scene).expect("read scene")).expect("json");
    let exports = saved["channels"]["chop1"]["exports"]
        .as_array()
        .expect("exports array");
    assert_eq!(exports.len(), 1);
    assert_eq!(exports[0]["target"], "box1.size.x");
    assert_eq!(exports[0]["channel"], "value");

    // Bad export targets are refused before the scene is touched.
    let error = run_err(&home, &["chop", &scene_arg, "--export", "missing.size.x"]);
    assert!(error.contains("no node named missing"), "{error}");
    let error = run_err(&home, &["chop", &scene_arg, "--export", "box1.bogus"]);
    assert!(error.contains("has no parameter named bogus"), "{error}");
}

fn mcp_call(
    stdin: &mut std::process::ChildStdin,
    stdout: &mut BufReader<std::process::ChildStdout>,
    id: u64,
    name: &str,
    arguments: serde_json::Value,
) -> (String, bool) {
    let request = serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments}
    });
    writeln!(stdin, "{request}").unwrap();
    stdin.flush().unwrap();
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    let response: serde_json::Value =
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("bad MCP response: {line}"));
    let is_error = response["result"]["isError"].as_bool().unwrap_or(false);
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string();
    (text, is_error)
}

#[test]
fn chop_mcp_lists_evaluates_exports_and_removes_exports() {
    let home = temp_home("mcp");
    let scene = fixture(&home);
    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("--mcp")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut next_id = 1;
    macro_rules! call {
        ($name:expr, $arguments:expr $(,)?) => {{
            let id = next_id;
            next_id += 1;
            mcp_call(&mut stdin, &mut stdout, id, $name, $arguments)
        }};
    }
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","id":0,"method":"initialize","params":{{"protocolVersion":"2024-11-05","capabilities":{{}},"clientInfo":{{"name":"test","version":"1"}}}}}}"#
    )
    .unwrap();
    stdin.flush().unwrap();
    let mut init = String::new();
    stdout.read_line(&mut init).unwrap();
    assert!(init.contains("\"result\""), "initialize failed: {init}");
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
    )
    .unwrap();

    let (text, error) = call!("stream_open", serde_json::json!({"path": path_arg(&scene)}));
    assert!(!error, "open failed: {text}");

    let (text, error) = call!(
        "stream_chop_list",
        serde_json::json!({"net": "waves", "frame": 7})
    );
    assert!(!error, "{text}");
    assert!(text.contains("chop waves frame 7: 4 channels"), "{text}");
    assert!(text.contains("sine samples 240"), "{text}");
    assert!(text.contains("triangle samples 240"), "{text}");

    let (text, error) = call!(
        "stream_chop_eval",
        serde_json::json!({"net": "waves", "frame": 7})
    );
    assert!(!error, "{text}");
    assert!(text.contains("sine = 2.000000"), "{text}");
    assert!(text.contains("square = 2.000000"), "{text}");
    assert!(text.contains("triangle = 2.000000"), "{text}");
    assert!(text.contains("saw = 1.000000"), "{text}");

    let (text, error) = call!(
        "stream_chop_eval",
        serde_json::json!({"net": "lfo", "frame": 4, "channel": "pulse"})
    );
    assert!(!error, "{text}");
    assert!(text.contains("pulse = 4.000000"), "{text}");

    // Live export from a channel, then remove it and check the scene state.
    let (text, error) = call!(
        "stream_chop_unexport",
        serde_json::json!({"net": "chop1", "target": "box1.size.x"})
    );
    assert!(!error, "{text}");
    assert!(text.contains("removed 1 export(s)"), "{text}");

    let (text, error) = call!(
        "stream_chop_export",
        serde_json::json!({"net": "chop1", "node": "box1", "param": "size.x", "channel": "value"})
    );
    assert!(!error, "{text}");
    assert!(
        text.contains("export box1.size.x <- channel value value 3.000000"),
        "{text}"
    );

    let (text, error) = call!(
        "stream_chop_cook",
        serde_json::json!({"net": "chop1", "frame": 1})
    );
    assert!(!error, "{text}");
    assert!(
        text.contains("export box1.size.x channel value value 3.000000"),
        "{text}"
    );

    let (text, error) = call!("stream_save", serde_json::json!({}));
    assert!(!error, "save failed: {text}");

    let (text, error) = call!(
        "stream_chop_export",
        serde_json::json!({"net": "chop1", "target": "box1.missing"})
    );
    assert!(error, "{text}");
    assert!(text.contains("has no parameter named missing"), "{text}");

    drop(stdin);
    let _ = child.wait();
}

#[test]
fn chop_python_hou_chopnet_reads_channels_and_exports_parameters() {
    let home = temp_home("python");
    let scene = fixture(&home);
    let out = home.join("python-scene.json");
    let out_text = path_arg(&out);
    let script = home.join("chop_api.py");
    std::fs::write(
        &script,
        format!(
            r#"import hou
net = hou.ChopNet('/obj/waves')
print('CHANNELS', ' '.join(net.channelNames()))
print('SAMPLES', net.channel('square').numSamples())
print('SINE7', '%.4f' % net.eval('sine', 7))
print('TRI1', '%.4f' % net.channel('triangle').eval(1))
print('SEVEN', '%.4f' % net.eval('sine', 7))
print('EXPORTS', net.exports())
chop = hou.ChopNet('/obj/chop1')
print('CHOPEXPORTS', chop.exports())
chop.export('box1.size.y', channel='value')
hou.hipFile.save({out_text:?})
"#
        ),
    )
    .expect("write python");
    let script_arg = path_arg(&script);
    let scene_arg = path_arg(&scene);
    let text = run_ok(
        &home,
        &[
            "hython",
            "--no-startup-scripts",
            &script_arg,
            "--scene",
            &scene_arg,
        ],
    );
    assert!(text.contains("CHANNELS sine square triangle saw"), "{text}");
    assert!(text.contains("SAMPLES 240"), "{text}");
    assert!(text.contains("SINE7 2.0000"), "{text}");
    assert!(text.contains("TRI1 0.0000"), "{text}");
    assert!(
        text.contains("CHOPEXPORTS (('box1.size.x', 'value'),)"),
        "{text}"
    );

    // The new export saved by hou.ChopNet.export drives box1.size.y.
    let check = hython(
        &home,
        "check.py",
        &out,
        "geo = hou.node('/obj/box1').geometry()\n\
         ys = [p.position().y for p in geo.points()]\n\
         print('YRANGE %.3f %.3f' % (min(ys), max(ys)))\n\
         chop = hou.ChopNet('/obj/chop1')\n\
         print('EXPORTS', chop.exports())",
    );
    assert!(check.contains("YRANGE -1.500 1.500"), "{check}");
    assert!(check.contains("('box1.size.y', 'value')"), "{check}");
    assert!(check.contains("('box1.size.x', 'value')"), "{check}");

    // clearExports removes every Export node and restores both parameters.
    let cleared = home.join("cleared.json");
    let cleared_text = path_arg(&cleared);
    let script = home.join("clear.py");
    std::fs::write(
        &script,
        format!(
            r#"import hou
print('REMOVED', hou.ChopNet('/obj/chop1').clearExports())
hou.hipFile.save({cleared_text:?})
"#
        ),
    )
    .expect("write clear script");
    let script_arg = path_arg(&script);
    let out_arg = path_arg(&out);
    let text = run_ok(
        &home,
        &[
            "hython",
            "--no-startup-scripts",
            &script_arg,
            "--scene",
            &out_arg,
        ],
    );
    assert!(text.contains("REMOVED 2"), "{text}");
    let restored = hython(
        &home,
        "restored.py",
        &cleared,
        "geo = hou.node('/obj/box1').geometry()\n\
         xs = [p.position().x for p in geo.points()]\n\
         ys = [p.position().y for p in geo.points()]\n\
         print('RANGE %.3f %.3f %.3f %.3f' % (min(xs), max(xs), min(ys), max(ys)))",
    );
    assert!(
        restored.contains("RANGE -0.800 0.800 -0.800 0.800"),
        "{restored}"
    );
}

#[test]
fn chop_pane_shot_draws_the_channel_viewer() {
    let home = temp_home("shot");
    let out = home.join("chop.png");
    let out_arg = path_arg(&out);
    run_ok(
        &home,
        &["--ui-shot", "chop", &out_arg, "--size", "1440x900"],
    );
    let bytes = std::fs::read(&out).expect("read shot");
    assert!(
        bytes.len() > 20_000,
        "shot is too small: {} bytes",
        bytes.len()
    );
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    assert_eq!((width, height), (1440, 900));
}

#[test]
fn chop_cli_bakes_channel_keys_and_exports_qualified_obj_targets() {
    let home = temp_home("bake");
    let scene = fixture(&home);
    let scene_arg = path_arg(&scene);

    // Bake the chop1 "value" channel (constant 3) into box1.Size.y with hold
    // keys: 240 samples at 24 Hz cover frames 1 to 240.
    let baked = run_ok(
        &home,
        &[
            "chop",
            &scene_arg,
            "--net",
            "chop1",
            "--bake",
            "box1.Size.y",
            "--channel",
            "value",
            "--interp",
            "hold",
            "--save",
        ],
    );
    assert!(
        baked.contains("baked 240 keys into box1.Size.y (1 channel, Hold)"),
        "{baked}"
    );

    // Refusals name the problem and do not touch the scene.
    let error = run_err(
        &home,
        &[
            "chop",
            &scene_arg,
            "--bake",
            "missing.Size.y",
            "--channel",
            "value",
        ],
    );
    assert!(error.contains("no node named missing"), "{error}");
    let error = run_err(
        &home,
        &[
            "chop",
            &scene_arg,
            "--bake",
            "box1.Bogus",
            "--channel",
            "value",
        ],
    );
    assert!(error.contains("has no parameter named Bogus"), "{error}");
    let error = run_err(
        &home,
        &[
            "chop",
            &scene_arg,
            "--bake",
            "box1.Size.y",
            "--channel",
            "nope",
        ],
    );
    assert!(error.contains("no channel named nope"), "{error}");
    let error = run_err(
        &home,
        &[
            "chop",
            &scene_arg,
            "--bake",
            "box1.Size.y",
            "--interp",
            "wobble",
        ],
    );
    assert!(error.contains("unknown interpolation"), "{error}");

    // The saved scene carries the baked keys on box1 (Size is parameter 0, so
    // Size.y is channel 0*4+1 = 1).
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&scene).expect("read scene")).expect("json");
    let box_node = saved["nodes"]
        .as_array()
        .and_then(|nodes| nodes.iter().find(|node| node["title"] == "box1"))
        .expect("box1 node in the scene");
    let keys = box_node["anim"]["1"]["keys"]
        .as_array()
        .expect("baked keys on box1.Size.y");
    assert_eq!(keys.len(), 240, "one key per frame in the range");
    assert_eq!(keys[0]["frame"], 1.0);
    assert_eq!(keys[0]["value"], 3.0);
    assert_eq!(keys[0]["interp"], "Constant", "hold keys are written");

    // Remove the Export node: the baked keys alone keep box1.Size.y at 3.
    let removed = run_ok(
        &home,
        &[
            "chop",
            &scene_arg,
            "--net",
            "chop1",
            "--unexport",
            "box1.size.x",
            "--save",
        ],
    );
    assert!(removed.contains("removed 1 export(s)"), "{removed}");
    let range = |home: &Path, scene: &Path| -> String {
        hython(
            home,
            "bake_range.py",
            scene,
            "geo = hou.node('/obj/box1').geometry()\n\
             xs = [p.position().x for p in geo.points()]\n\
             ys = [p.position().y for p in geo.points()]\n\
             print('XRANGE %.3f %.3f YRANGE %.3f %.3f' % (min(xs), max(xs), min(ys), max(ys)))",
        )
    };
    let ranges = range(&home, &scene);
    assert!(
        ranges.contains("XRANGE -0.800 0.800"),
        "export is gone: {ranges}"
    );
    assert!(
        ranges.contains("YRANGE -1.500 1.500"),
        "baked keys drive Size.y: {ranges}"
    );

    // Qualified OBJ target: /obj/box1.Size.z drives the object's Size.z.
    let exported = run_ok(
        &home,
        &[
            "chop",
            &scene_arg,
            "--net",
            "chop1",
            "--export",
            "/obj/box1.Size.z",
            "--channel",
            "value",
            "--save",
        ],
    );
    assert!(
        exported.contains("exported /obj/box1.Size.z <- channel value"),
        "{exported}"
    );
    let zrange = |home: &Path, scene: &Path| -> String {
        hython(
            home,
            "zrange.py",
            scene,
            "geo = hou.node('/obj/box1').geometry()\n\
             zs = [p.position().z for p in geo.points()]\n\
             print('ZRANGE %.3f %.3f' % (min(zs), max(zs)))",
        )
    };
    let z = zrange(&home, &scene);
    assert!(
        z.contains("ZRANGE -1.500 1.500"),
        "qualified OBJ export drives Size.z: {z}"
    );
    let restored = run_ok(
        &home,
        &[
            "chop",
            &scene_arg,
            "--net",
            "chop1",
            "--unexport",
            "/obj/box1.Size.z",
            "--save",
        ],
    );
    assert!(restored.contains("removed 1 export(s)"), "{restored}");
    let z = zrange(&home, &scene);
    assert!(
        z.contains("ZRANGE -0.800 0.800"),
        "removing the OBJ export restores Size.z: {z}"
    );
}

#[test]
fn chop_mcp_bakes_a_channel_into_keys_and_refuses_bad_targets() {
    let home = temp_home("mcp-bake");
    let scene = fixture(&home);
    let saved_dir = temp_home("mcp-bake-save");
    let out = saved_dir.join("scene-saved.json");
    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("--mcp")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut next_id = 1;
    macro_rules! call {
        ($name:expr, $arguments:expr $(,)?) => {{
            let id = next_id;
            next_id += 1;
            mcp_call(&mut stdin, &mut stdout, id, $name, $arguments)
        }};
    }
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","id":0,"method":"initialize","params":{{"protocolVersion":"2024-11-05","capabilities":{{}},"clientInfo":{{"name":"test","version":"1"}}}}}}"#
    )
    .unwrap();
    stdin.flush().unwrap();
    let mut init = String::new();
    stdout.read_line(&mut init).unwrap();
    assert!(init.contains("\"result\""), "initialize failed: {init}");
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
    )
    .unwrap();

    let (text, error) = call!("stream_open", serde_json::json!({"path": path_arg(&scene)}));
    assert!(!error, "open failed: {text}");

    let (text, error) = call!(
        "stream_chop_bake",
        serde_json::json!({
            "net": "chop1",
            "target": "box1.Size.y",
            "channel": "value",
            "interp": "smooth"
        })
    );
    assert!(!error, "{text}");
    assert!(
        text.contains("baked 240 keys into box1.Size.y (1 channel, Smooth)"),
        "{text}"
    );

    let (text, error) = call!(
        "stream_chop_bake",
        serde_json::json!({"net": "chop1", "target": "box1.Bogus"})
    );
    assert!(error, "{text}");
    assert!(text.contains("has no parameter named Bogus"), "{text}");
    let (text, error) = call!(
        "stream_chop_bake",
        serde_json::json!({"net": "chop1", "target": "box1.Size.y", "interp": "wobble"})
    );
    assert!(error, "{text}");
    assert!(text.contains("unknown interpolation"), "{text}");

    let (text, error) = call!("stream_save", serde_json::json!({"path": path_arg(&out)}));
    assert!(!error, "save failed: {text}");
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).expect("read saved scene"))
            .expect("json");
    let node = saved["nodes"]
        .as_array()
        .and_then(|nodes| nodes.iter().find(|node| node["title"] == "box1"))
        .expect("box1 node");
    assert_eq!(
        node["anim"]["1"]["keys"].as_array().map(Vec::len),
        Some(240),
        "the baked keys save with the scene"
    );

    drop(stdin);
    let _ = child.wait();
}
