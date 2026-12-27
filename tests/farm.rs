//! End-to-end checks for the local render farm: the HTTP JSON server, CLI
//! submit/list/status/actions, two localhost workers rendering chunks and
//! dependencies, failure and retry, and the MCP farm tools.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-farm-{name}-{}-{}",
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

fn write_box_scene(dir: &Path) -> PathBuf {
    let scene = json!({
        "app": "stream",
        "version": 3,
        "nodes": [{
            "title": "box1",
            "kind": "Box",
            "params": [{"Vec3": [1.0, 1.0, 1.0]}, {"Int": 1}],
            "pos": [40.0, 40.0]
        }],
        "edges": [],
        "display": 0,
        "active_camera": null,
        "playback": {"start": 1.0, "end": 24.0, "fps": 24.0, "frame": 1.0}
    });
    let path = dir.join("box.json");
    std::fs::write(&path, serde_json::to_string_pretty(&scene).unwrap()).expect("write scene");
    path
}

fn write_empty_scene(dir: &Path) -> PathBuf {
    let scene = json!({
        "app": "stream",
        "version": 3,
        "nodes": [],
        "edges": [],
        "display": null,
        "active_camera": null,
        "playback": {"start": 1.0, "end": 1.0, "fps": 24.0, "frame": 1.0}
    });
    let path = dir.join("empty.json");
    std::fs::write(&path, serde_json::to_string_pretty(&scene).unwrap()).expect("write scene");
    path
}

struct FarmServer {
    child: Child,
    addr: String,
    _stdout: BufReader<ChildStdout>,
}

impl Drop for FarmServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start_server(home: &Path) -> FarmServer {
    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(["farm", "serve", "--port", "0"])
        .env("HOME", home)
        .env("USERPROFILE", home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn farm server");
    let stdout = child.stdout.take().expect("server stdout");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).expect("read server address");
    let addr = line
        .trim()
        .strip_prefix("farm server listening on ")
        .unwrap_or_else(|| panic!("unexpected server line: {line:?}"))
        .to_string();
    assert!(addr.starts_with("127.0.0.1:"), "server address {addr}");
    FarmServer {
        child,
        addr,
        _stdout: reader,
    }
}

fn http_request(addr: &str, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connect farm server");
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let body = body.unwrap_or("");
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).expect("write request");
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("read response");
    let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    (status, body.to_string())
}

fn spawn_worker(home: &Path, addr: &str, name: &str, extra: &[&str]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(["worker", "--server", addr, "--name", name])
        .args(extra)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn worker")
}

fn wait_child(mut child: Child, seconds: u64) -> (bool, String, String) {
    let start = Instant::now();
    loop {
        match child.try_wait().expect("wait worker") {
            Some(status) => {
                let mut stdout = String::new();
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stdout.take() {
                    let _ = pipe.read_to_string(&mut stdout);
                }
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }
                return (status.success(), stdout, stderr);
            }
            None if start.elapsed() > Duration::from_secs(seconds) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("worker did not exit in {seconds}s");
            }
            None => std::thread::sleep(Duration::from_millis(30)),
        }
    }
}

fn parse_status(home: &Path, addr: &str, id: &str) -> Value {
    let text = run_ok(home, &["farm", "status", id, "--json", "--server", addr]);
    serde_json::from_str(&text).expect("farm status JSON")
}

#[test]
fn http_farm_two_workers_render_chunks_dependencies_and_actions() {
    let home = temp_home("e2e");
    let scene = write_box_scene(&home);
    let scene_arg = scene.to_str().unwrap();
    let broken = write_empty_scene(&home);
    let broken_arg = broken.to_str().unwrap();
    let out = home.join("renders");
    let server = start_server(&home);
    let addr = server.addr.as_str();

    // The server speaks JSON over HTTP on TCP.
    let (status, health) = http_request(addr, "GET", "/health", None);
    assert_eq!(status, 200);
    let health: Value = serde_json::from_str(&health).expect("health JSON");
    assert_eq!(health["ok"], true);
    let (status, _) = http_request(addr, "POST", "/jobs", Some("{\"not\":\"a job\"}"));
    assert_eq!(status, 400, "a job missing its scene is rejected");

    let hero = format!("{}/hero.$F4.png", out.display());
    let comp = format!("{}/comp.$F4.png", out.display());
    let retry = format!("{}/retry.$F4.png", out.display());
    let common: Vec<&str> = vec!["--width", "128", "--height", "72", "--samples", "2"];
    let mut hero_args = vec![
        "farm",
        "submit",
        scene_arg,
        "--name",
        "hero",
        "--frames",
        "1-6",
        "--chunk-size",
        "1",
        "--priority",
        "5",
        "--output",
        &hero,
        "--server",
        addr,
    ];
    hero_args.extend(&common);
    let submitted = run_ok(&home, &hero_args);
    assert!(submitted.contains("job 1 submitted"), "{submitted}");
    assert!(submitted.contains("6 chunk(s)"), "{submitted}");

    let mut comp_args = vec![
        "farm",
        "submit",
        scene_arg,
        "--name",
        "comp",
        "--frames",
        "1-2",
        "--chunk-size",
        "1",
        "--priority",
        "1",
        "--depends",
        "1",
        "--output",
        &comp,
        "--server",
        addr,
    ];
    comp_args.extend(&common);
    let submitted = run_ok(&home, &comp_args);
    assert!(submitted.contains("job 2 submitted"), "{submitted}");

    let mut retry_args = vec![
        "farm",
        "submit",
        scene_arg,
        "--name",
        "retry_me",
        "--frames",
        "1-2",
        "--chunk-size",
        "1",
        "--priority",
        "0",
        "--output",
        &retry,
        "--server",
        addr,
    ];
    retry_args.extend(&common);
    run_ok(&home, &retry_args);

    // Pause, list, status, resume, cancel and retry through the CLI.
    assert!(run_ok(&home, &["farm", "pause", "3", "--server", addr]).contains("paused"));
    let listed = run_ok(&home, &["farm", "list", "--server", addr]);
    assert!(
        listed.contains("hero") && listed.contains("queued"),
        "{listed}"
    );
    let listed_three = listed
        .lines()
        .find(|line| line.trim_start().starts_with('3'))
        .unwrap_or_else(|| panic!("job 3 not listed: {listed}"));
    assert!(listed_three.contains("paused"), "{listed_three}");
    let paused = parse_status(&home, addr, "3");
    assert_eq!(paused["job"]["state"], "paused");
    assert!(run_ok(&home, &["farm", "resume", "3", "--server", addr]).contains("queued"));
    assert!(run_ok(&home, &["farm", "cancel", "3", "--server", addr]).contains("cancelled"));
    let cancelled = parse_status(&home, addr, "3");
    assert_eq!(cancelled["job"]["state"], "cancelled");
    assert_eq!(cancelled["chunks"].as_array().unwrap().len(), 2);
    assert!(
        cancelled["chunks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|chunk| chunk["state"] == "cancelled")
    );
    assert!(run_ok(&home, &["farm", "retry", "3", "--server", addr]).contains("queued"));
    let reopened = parse_status(&home, addr, "3");
    assert_eq!(reopened["job"]["state"], "queued");
    assert!(
        reopened["chunks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|chunk| chunk["state"] == "pending")
    );

    // Job 2 must stay blocked while job 1 is unfinished.
    let blocked = parse_status(&home, addr, "2");
    assert_eq!(blocked["job"]["state"], "blocked", "{blocked}");

    // Start two localhost workers. They claim chunks over HTTP, render with
    // the headless CPU renderer and report complete.
    let worker1 = spawn_worker(
        &home,
        addr,
        "render-01",
        &["--idle-exit-ms", "2500", "--poll-ms", "20"],
    );
    let worker2 = spawn_worker(
        &home,
        addr,
        "render-02",
        &["--idle-exit-ms", "2500", "--poll-ms", "20"],
    );
    let (ok1, out1, err1) = wait_child(worker1, 45);
    let (ok2, out2, err2) = wait_child(worker2, 45);
    assert!(ok1, "worker 1 failed\nstdout: {out1}\nstderr: {err1}");
    assert!(ok2, "worker 2 failed\nstdout: {out2}\nstderr: {err2}");
    assert!(out1.contains("completed job"), "worker 1 stdout: {out1}");
    assert!(out2.contains("completed job"), "worker 2 stdout: {out2}");

    // Every job is done, the dependency waited for job 1 and retry ran the
    // cancelled job's chunks.
    let hero_status = parse_status(&home, addr, "1");
    assert_eq!(hero_status["job"]["state"], "done", "{hero_status}");
    assert_eq!(hero_status["job"]["chunks_done"], 6);
    let comp_status = parse_status(&home, addr, "2");
    assert_eq!(comp_status["job"]["state"], "done", "{comp_status}");
    assert_eq!(comp_status["job"]["depends_on"], json!([1]));
    assert_eq!(comp_status["job"]["chunks_done"], 2);
    let retry_status = parse_status(&home, addr, "3");
    assert_eq!(retry_status["job"]["state"], "done", "{retry_status}");
    assert_eq!(retry_status["job"]["chunks_done"], 2);

    for frame in 1..=6 {
        let path = out.join(format!("hero.{frame:04}.png"));
        let bytes = std::fs::read(&path).unwrap_or_else(|_| panic!("missing {}", path.display()));
        assert_eq!(&bytes[..8], &[0x89, b'P', b'N', b'G', 13, 10, 26, 10]);
    }
    for name in ["comp", "retry"] {
        for frame in 1..=2 {
            let path = out.join(format!("{name}.{frame:04}.png"));
            assert!(path.is_file(), "missing {}", path.display());
        }
    }

    // Both workers registered and did real chunks: the queue reports two
    // workers and chunks record both names.
    let snapshot_text = run_ok(&home, &["farm", "list", "--json", "--server", addr]);
    let snapshot: Value = serde_json::from_str(&snapshot_text).expect("queue snapshot JSON");
    let workers = snapshot["workers"].as_array().expect("workers array");
    let names: Vec<&str> = workers
        .iter()
        .filter_map(|worker| worker["name"].as_str())
        .collect();
    assert!(
        names.contains(&"render-01") && names.contains(&"render-02"),
        "{names:?}"
    );
    assert!(
        workers
            .iter()
            .all(|worker| worker["chunks_done"].as_u64().unwrap_or(0) > 0),
        "both workers should finish chunks: {workers:?}"
    );
    let mut chunk_workers = std::collections::BTreeSet::new();
    for chunk in snapshot["chunks"].as_array().unwrap() {
        if let Some(worker) = chunk["worker"].as_str() {
            chunk_workers.insert(worker.to_string());
        }
    }
    assert_eq!(
        chunk_workers.len(),
        2,
        "chunks used both workers: {chunk_workers:?}"
    );

    // A broken scene fails its chunk; retry reopens it and counts a new try.
    let failed = run_ok(
        &home,
        &[
            "farm",
            "submit",
            broken_arg,
            "--name",
            "broken",
            "--frames",
            "1",
            "--output",
            &format!("{}/broken.$F4.png", out.display()),
            "--width",
            "64",
            "--height",
            "36",
            "--samples",
            "1",
            "--server",
            addr,
        ],
    );
    assert!(failed.contains("job 4 submitted"), "{failed}");
    let worker = spawn_worker(&home, addr, "render-03", &["--once"]);
    let (ok, stdout, stderr) = wait_child(worker, 20);
    assert!(ok, "worker 3 failed\nstdout: {stdout}\nstderr: {stderr}");
    let failed_status = parse_status(&home, addr, "4");
    assert_eq!(failed_status["job"]["state"], "failed", "{failed_status}");
    assert_eq!(failed_status["chunks"][0]["state"], "failed");
    assert_eq!(failed_status["chunks"][0]["attempts"], 1);
    let error = failed_status["chunks"][0]["error"].as_str().unwrap_or("");
    assert!(error.contains("geometry"), "failure text: {error}");
    assert!(run_ok(&home, &["farm", "retry", "4", "--server", addr]).contains("queued"));
    let retried = parse_status(&home, addr, "4");
    assert_eq!(retried["job"]["state"], "queued");
    assert_eq!(retried["chunks"][0]["state"], "pending");
    let worker = spawn_worker(&home, addr, "render-03", &["--once"]);
    let (ok, stdout, stderr) = wait_child(worker, 20);
    assert!(
        ok,
        "worker 3 retry failed\nstdout: {stdout}\nstderr: {stderr}"
    );
    let failed_again = parse_status(&home, addr, "4");
    assert_eq!(failed_again["job"]["state"], "failed");
    assert_eq!(failed_again["chunks"][0]["attempts"], 2);
}

#[test]
fn mcp_farm_tools_submit_list_status_and_actions() {
    let home = temp_home("mcp");
    let scene = write_box_scene(&home);
    let out = format!("{}/mcp.$F4.png", home.join("renders").display());
    let server = start_server(&home);
    let addr = server.addr.clone();
    let scene_arg = scene.display().to_string().replace('\\', "\\\\");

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

    let mut tool_json = |mut line: String| -> Value {
        line.truncate(line.trim_end().len());
        let envelope: Value =
            serde_json::from_str(&line).unwrap_or_else(|_| panic!("bad MCP line: {line}"));
        assert_ne!(envelope["result"]["isError"], true, "tool error: {line}");
        let text = envelope["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("no tool text: {line}"));
        serde_json::from_str(text).unwrap_or_else(|_| panic!("bad tool JSON: {text}"))
    };

    send(call(
        2,
        "stream_farm_submit",
        json!({
            "server": addr,
            "scene": scene_arg,
            "name": "mcp_job",
            "frames": "1-2",
            "chunk_size": 1,
            "priority": 7,
            "output": out,
            "width": 64,
            "height": 36,
            "samples": 1
        }),
    ));
    let submitted = tool_json(recv());
    assert_eq!(submitted["job"]["name"], "mcp_job");
    assert_eq!(submitted["job"]["chunks_total"], 2);
    assert_eq!(submitted["job"]["priority"], 7);

    send(call(3, "stream_farm_list", json!({"server": addr})));
    let listed = tool_json(recv());
    assert_eq!(listed["jobs"][0]["name"], "mcp_job");
    assert_eq!(listed["jobs"][0]["priority"], 7);

    send(call(
        4,
        "stream_farm_status",
        json!({"server": addr, "id": 1}),
    ));
    let status = tool_json(recv());
    assert_eq!(status["job"]["state"], "queued");
    assert_eq!(status["job"]["chunks_done"], 0);

    for (id, tool, expected) in [
        (5, "stream_farm_pause", "paused"),
        (6, "stream_farm_resume", "queued"),
        (7, "stream_farm_cancel", "cancelled"),
        (8, "stream_farm_retry", "queued"),
    ] {
        send(call(id, tool, json!({"server": addr, "id": 1})));
        let detail = tool_json(recv());
        assert_eq!(detail["job"]["state"], expected, "{tool}");
    }
    let _ = child.kill();
    let _ = child.wait();
}
