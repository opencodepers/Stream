use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-hscript-cli-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos())
    ));
    std::fs::create_dir_all(&home).expect("create temp home");
    home
}

fn stream(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("STREAM_NO_PYTHON")
        .output()
        .expect("run stream")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn scene() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/shots/hython-scene/scene.json")
}

#[test]
fn cli_runs_inline_commands_and_expands_expressions() {
    let home = temp_home("inline");
    let code = "set n = 3; echo \"hello hscript\"; echo `$n * 4 + 1`";
    let output = stream(&home, &["hscript", "-c", code]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "hello hscript\n13\n");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn cli_script_file_runs_blocks_and_exits_with_its_code() {
    let home = temp_home("script");
    let path = home.join("flow.hscript");
    std::fs::write(
        &path,
        "# blocks and loops\nif (2 > 1) then\n  echo bigger\nelse\n  echo smaller\nendif\nforeach i (a b c)\n  echo item:$i\nend\nexit 7\necho never\n",
    )
    .expect("write script");
    let output = stream(&home, &["hscript", path.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(7), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "bigger\nitem:a\nitem:b\nitem:c\n");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn cli_reports_line_numbered_errors_and_keeps_going() {
    let home = temp_home("errors");
    let output = stream(
        &home,
        &[
            "hscript",
            "-c",
            "echo first\nnotacommand\necho `1 / 0`\necho last",
        ],
    );
    assert!(!output.status.success());
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "first\nlast\n");
    let err = stderr(&output);
    assert!(err.contains("line 2"), "{err}");
    assert!(err.contains("unknown command"), "{err}");
    assert!(err.contains("line 3"), "{err}");
    assert!(err.contains("division by zero"), "{err}");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn cli_opset_writes_parameters_and_saves_the_scene() {
    let home = temp_home("opset");
    let saved = home.join("saved.json");
    let output = stream(
        &home,
        &[
            "hscript",
            "--scene",
            scene().to_str().unwrap(),
            "-c",
            "opexist /obj/box1\nopset /obj/box1 Size 2 2 2\nopset /obj/transform1/Translate 1 2 3\necho `ch(\"/obj/box1/Size\")`\nopset /obj/box1 Nope 1",
            "--save",
            saved.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(&output));
    let out = stdout(&output);
    assert!(out.starts_with("1\n"), "{out}");
    assert!(out.contains("2 2 2"), "{out}");
    assert!(
        stderr(&output).contains("no parameter"),
        "{}",
        stderr(&output)
    );
    let text = std::fs::read_to_string(&saved).expect("saved scene");
    assert!(text.contains("\"title\": \"box1\""), "scene was saved");
    let check = stream(
        &home,
        &[
            "hscript",
            "--scene",
            saved.to_str().unwrap(),
            "-c",
            "echo `ch(\"/obj/box1/Size\")`; echo `ch(\"/obj/transform1/Translate\")`",
        ],
    );
    assert!(check.status.success(), "stderr: {}", stderr(&check));
    assert_eq!(stdout(&check), "2 2 2\n1 2 3\n");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn cli_source_and_exread_resolve_relative_files() {
    let home = temp_home("source");
    let scripts = home.join("scripts");
    std::fs::create_dir_all(&scripts).expect("scripts dir");
    std::fs::write(
        scripts.join("helper.hscript"),
        "echo \"helper argc=$argc arg1=$arg1\"\nset helper_value = 21\n",
    )
    .expect("helper");
    std::fs::write(
        scripts.join("funcs.hscript"),
        "double(x) = x * 2\nfunc add(a, b) = a + b\n",
    )
    .expect("funcs");
    std::fs::write(
        scripts.join("main.hscript"),
        "source helper.hscript alpha\nexread funcs.hscript\necho `$helper_value * 2` `double(5)` `add(2, 3)`\nopcd /obj\nls\n",
    )
    .expect("main");
    let output = stream(
        &home,
        &[
            "hscript",
            "--scene",
            scene().to_str().unwrap(),
            scripts.join("main.hscript").to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("helper argc=1 arg1=alpha"), "{out}");
    assert!(out.contains("42 10 5"), "{out}");
    assert!(out.contains("box1"), "{out}");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn cli_frame_command_moves_the_saved_scene_frame() {
    let home = temp_home("frame");
    let saved = home.join("frame.json");
    let output = stream(
        &home,
        &[
            "hscript",
            "--scene",
            scene().to_str().unwrap(),
            "-c",
            "frame\nframe 42\necho $F $FF",
            "--save",
            saved.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let out = stdout(&output);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.last(), Some(&"42 42"));
    let text = std::fs::read_to_string(&saved).expect("saved frame scene");
    assert!(text.contains("\"frame\": 42.0"), "{text}");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn cli_reads_commands_from_stdin() {
    let home = temp_home("stdin");
    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(["hscript", "-"])
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn stream");
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().expect("stdin");
        stdin
            .write_all(b"echo from stdin\nforeach i (1 2) echo n:$i\n")
            .expect("write stdin");
    }
    let output = child.wait_with_output().expect("wait");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "from stdin\nn:1\nn:2\n");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn cli_help_and_missing_file_errors() {
    let home = temp_home("help");
    let help = stream(&home, &["hscript", "--help"]);
    assert!(help.status.success());
    assert!(stdout(&help).contains("stream hscript"));
    let missing = stream(&home, &["hscript", "does-not-exist.hscript"]);
    assert!(!missing.status.success());
    assert!(stderr(&missing).contains("could not read"));
    let bad = stream(&home, &["hscript", "-c", "oops"]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(stderr(&bad).contains("line 1"));
    let _ = std::fs::remove_dir_all(&home);
}
