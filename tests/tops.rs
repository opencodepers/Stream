//! TOP networks and the local scheduler: Geometry, Render and File work
//! items, Wedge, Merge and Partition, upstream attributes, worker count,
//! cook-key caching, logs, CLI, MCP and the TOPs pane.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-tops-{name}-{}-{}",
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

fn files_with_extension(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some(extension) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// A scene with one TOP Network: File -> Wedge -> Geometry and Render ->
/// Merge -> Partition. The cache folder is passed in the scene.
fn fixture(home: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let inputs = home.join("inputs");
    std::fs::create_dir_all(&inputs).expect("inputs folder");
    std::fs::write(inputs.join("alpha.txt"), "alpha\n").expect("alpha");
    std::fs::write(inputs.join("beta.txt"), "beta\n").expect("beta");
    let cache = home.join("cache");
    let out = home.join("scene.json");
    let graph = serde_json::json!({
        "nodes": [
            {"id": 1, "kind": "File", "name": "inputs", "pattern": format!("{}/*.txt", inputs.display())},
            {"id": 2, "kind": "Wedge", "name": "wedge", "variable": "wedge", "values": [1.0, 2.0], "inputs": [1]},
            {"id": 3, "kind": "Geometry", "name": "geo", "pattern": "Box", "attribute": "geo_$F4_@wedge-@filename.obj", "inputs": [2]},
            {"id": 4, "kind": "Render", "name": "render", "pattern": "Torus", "attribute": "render_$F4_@wedge-@filename.png", "values": [96.0, 72.0], "inputs": [2]},
            {"id": 5, "kind": "Merge", "name": "all", "inputs": [3, 4]},
            {"id": 6, "kind": "Partition By Attribute", "name": "partitions", "attribute": "wedge", "inputs": [5]}
        ],
        "output": 6
    });
    let script = home.join("fixture.py");
    std::fs::write(
        &script,
        format!(
            "import hou\nobj = hou.node('/obj')\ntop = obj.createNode('TopNetwork', 'cook1')\ntop.parm('Name').set('cook')\ntop.parm('Cache directory').set({cache:?})\ntop.parm('TOP graph').set({graph:?})\nhou.hipFile.save({out:?})\n",
            cache = cache.display().to_string(),
            graph = graph.to_string(),
            out = out.display().to_string()
        ),
    )
    .expect("write script");
    let script_arg = path_arg(&script);
    let out_arg = path_arg(&out);
    run_ok(
        home,
        &[
            "hython",
            "--no-startup-scripts",
            &script_arg,
            "--save",
            &out_arg,
        ],
    );
    (out, cache, inputs)
}

fn assert_output_files(cache: &Path) {
    let objects = files_with_extension(cache, "obj");
    assert_eq!(objects.len(), 4, "four geometry files: {objects:?}");
    for object in &objects {
        let text = std::fs::read_to_string(object).expect("read obj");
        assert!(
            text.contains("\nv "),
            "{} has vertices: {text}",
            object.display()
        );
        assert!(
            text.contains("\nf "),
            "{} has faces: {text}",
            object.display()
        );
        let name = object.file_name().unwrap().to_string_lossy();
        assert!(
            name.contains("_1-") || name.contains("_2-"),
            "file name carries the wedge value: {name}"
        );
        assert!(
            name.contains("alpha") || name.contains("beta"),
            "file name carries the upstream file attribute: {name}"
        );
    }
    let images = files_with_extension(cache, "png");
    assert_eq!(images.len(), 4, "four render files: {images:?}");
    for image in &images {
        let bytes = std::fs::read(image).expect("read png");
        assert!(bytes.len() > 200, "{} is a rendered PNG", image.display());
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        assert_eq!((width, height), (96, 72));
    }
    let keys = files_with_extension(cache, "key");
    assert_eq!(keys.len(), 8, "one cook key per geometry and render item");
}

#[test]
fn top_cli_cooks_real_work_items_and_skips_cached_items_on_the_second_run() {
    let home = temp_home("cli");
    let (scene, cache, _) = fixture(&home);
    let scene_arg = path_arg(&scene);
    let cache_arg = path_arg(&cache);
    let log = home.join("scheduler.log");
    let log_arg = path_arg(&log);

    let first = run_ok(
        &home,
        &[
            "top",
            "cook",
            &scene_arg,
            "--net",
            "cook1",
            "--workers",
            "4",
            "--cache",
            &cache_arg,
            "--log",
            &log_arg,
        ],
    );
    assert!(first.contains("16 items"), "{first}");
    assert!(first.contains("2 output items"), "{first}");
    assert!(first.contains("8 ran, 4 workers"), "{first}");
    assert!(
        first.contains("TOP states: waiting 0 cooking 0 done 16 failed 0 cached 0 skipped 0"),
        "{first}"
    );
    assert!(first.contains(&format!("TOP log: {log_arg}")), "{first}");
    // File items carry a path and a frame; Wedge items carry the wedge value
    // and the upstream file; Geometry and Render carry file paths too.
    assert!(
        first.contains("node inputs attrs [file=") && first.contains("filename=alpha.txt"),
        "{first}"
    );
    assert!(
        first.lines().any(|line| {
            line.contains("node wedge")
                && line.contains("filename=alpha.txt")
                && line.contains("wedge=1")
        }),
        "{first}"
    );
    assert!(
        first.contains("frame    1") && first.contains("wedge=2"),
        "{first}"
    );
    assert!(
        first.contains("node geo attrs [") && first.contains("geo_0001_1-alpha.txt.obj"),
        "{first}"
    );
    assert!(
        first.contains("node render attrs [") && first.contains("render_0001_1-alpha.txt.png"),
        "{first}"
    );
    // Partition is the output: two partition items grouped by wedge.
    let output_partitions: Vec<&str> = first
        .lines()
        .filter(|line| line.contains("node partitions"))
        .collect();
    assert_eq!(output_partitions.len(), 2, "{first}");
    assert!(
        output_partitions
            .iter()
            .any(|line| line.contains("wedge=1"))
    );
    assert!(
        output_partitions
            .iter()
            .any(|line| line.contains("wedge=2"))
    );
    assert_output_files(&cache);

    let log_text = std::fs::read_to_string(&log).expect("scheduler log");
    assert!(
        log_text.contains("5 workers") || log_text.contains("4 workers"),
        "{log_text}"
    );
    assert!(log_text.contains("cooking item"), "{log_text}");
    assert!(log_text.contains("done item"), "{log_text}");

    // The second cook matches every cook key and runs no work.
    let second = run_ok(
        &home,
        &[
            "top",
            "cook",
            &scene_arg,
            "--net",
            "cook1",
            "--workers",
            "2",
            "--cache",
            &cache_arg,
            "--log",
            &log_arg,
        ],
    );
    assert!(second.contains("0 ran, 2 workers"), "{second}");
    assert!(
        second.contains("TOP states: waiting 0 cooking 0 done 8 failed 0 cached 8 skipped 0"),
        "{second}"
    );
    let log_text = std::fs::read_to_string(&log).expect("second scheduler log");
    assert!(log_text.contains("cached item"), "{log_text}");

    // A changed wedge value changes the cook key, so the geometry and render
    // items run again even though the old files are still there.
    let changed = home.join("changed.json");
    let changed_text = std::fs::read_to_string(&scene).expect("scene");
    let changed_text = changed_text.replace("\\\"values\\\":[1.0,2.0]", "\\\"values\\\":[1.0,3.0]");
    std::fs::write(&changed, changed_text).expect("write changed scene");
    let changed_arg = path_arg(&changed);
    let third = run_ok(
        &home,
        &[
            "top",
            "cook",
            &changed_arg,
            "--cache",
            &cache_arg,
            "--workers",
            "4",
        ],
    );
    assert!(third.contains("4 ran, 4 workers"), "{third}");
    assert!(third.contains("cached 4"), "{third}");
    assert!(
        files_with_extension(&cache, "obj").len() >= 4
            && files_with_extension(&cache, "png").len() >= 4
    );

    // A bad network name and a missing scene are clear errors.
    let error = run_err(&home, &["top", "cook", &scene_arg, "--net", "missing"]);
    assert!(error.contains("no TOP Network named missing"), "{error}");
    let error = run_err(&home, &["top", "cook"]);
    assert!(error.contains("missing scene file"), "{error}");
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
#[allow(unused_assignments)]
fn top_mcp_cooks_plans_and_reports_item_states() {
    let home = temp_home("mcp");
    let (scene, _, _) = fixture(&home);
    let cache = home.join("mcp-cache");
    let cache_arg = path_arg(&cache);
    let log = home.join("mcp.log");
    let log_arg = path_arg(&log);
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

    // A plan reports waiting work items and writes nothing.
    let (text, error) = call!(
        "stream_top_plan",
        serde_json::json!({"net": "cook1", "cache": cache_arg})
    );
    assert!(!error, "{text}");
    assert!(
        text.contains("TOP states: waiting 8 cooking 0 done 8"),
        "{text}"
    );
    assert!(!cache.exists(), "a plan must not create the cache folder");

    let (text, error) = call!(
        "stream_top_cook",
        serde_json::json!({
            "net": "cook1",
            "workers": 2,
            "cache": cache_arg,
            "log": log_arg
        })
    );
    assert!(!error, "{text}");
    assert!(text.contains("16 items"), "{text}");
    assert!(text.contains("8 ran, 2 workers"), "{text}");
    assert!(
        text.contains("TOP states: waiting 0 cooking 0 done 16 failed 0 cached 0 skipped 0"),
        "{text}"
    );
    assert!(text.contains("TOP log: "), "{text}");
    assert!(text.contains("node render attrs ["), "{text}");
    assert!(text.contains("render_0001_1-alpha.txt.png"), "{text}");
    assert_output_files(&cache);

    let (text, error) = call!(
        "stream_top_cook",
        serde_json::json!({
            "net": "cook1",
            "workers": 2,
            "cache": cache_arg,
            "log": log_arg
        })
    );
    assert!(!error, "{text}");
    assert!(text.contains("0 ran, 2 workers"), "{text}");
    assert!(text.contains("cached 8"), "{text}");

    let (text, error) = call!(
        "stream_top_cook",
        serde_json::json!({"net": "missing", "cache": cache_arg})
    );
    assert!(error, "{text}");
    assert!(text.contains("no TOP Network named missing"), "{text}");

    drop(stdin);
    let _ = child.wait();
}

#[test]
fn top_pane_shot_draws_items_attributes_and_controls() {
    let home = temp_home("shot");
    let out = home.join("top.png");
    let out_arg = path_arg(&out);
    run_ok(&home, &["--ui-shot", "top", &out_arg, "--size", "1440x900"]);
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
