use std::path::PathBuf;
use std::process::Command;

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-hython-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos())
    ));
    std::fs::create_dir_all(&home).expect("create temp home");
    home
}

fn hython(home: &PathBuf, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("hython")
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("STREAM_NO_PYTHON")
        .output()
        .expect("run stream hython")
}

#[test]
fn hython_c_snippet_prints_hom_values_and_exits_zero() {
    let home = temp_home("ok");
    let output = hython(
        &home,
        &[
            "--no-startup-scripts",
            "-c",
            "import hou\nprint('hython', hou.frame(), hou.playbar.playbackRange(), hou.node('/obj').nodeType().category())\n",
        ],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "hython exited with {:?}; stderr: {stderr}",
        output.status
    );
    assert!(
        stdout.contains("hython 1.0 (1.0, 240.0) Object"),
        "stdout was: {stdout}"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn hython_script_file_runs_and_exits_zero() {
    let home = temp_home("file");
    let script = home.join("hello.py");
    std::fs::write(
        &script,
        "import hou\nprint('script', hou.root().nodeType().category())\n",
    )
    .expect("write script");
    let output = hython(
        &home,
        &[
            "--no-startup-scripts",
            script.to_str().expect("script path"),
        ],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "hython exited with {:?}; stderr: {stderr}",
        output.status
    );
    assert!(stdout.contains("script Manager"), "stdout was: {stdout}");
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn hython_bad_snippet_exits_one_with_a_traceback() {
    let home = temp_home("bad");
    let output = hython(
        &home,
        &[
            "--no-startup-scripts",
            "-c",
            "raise RuntimeError('bad hython snippet')\n",
        ],
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "stderr was: {stderr}");
    assert!(
        stderr.contains("Traceback (most recent call last)"),
        "stderr was: {stderr}"
    );
    assert!(
        stderr.contains("RuntimeError: bad hython snippet"),
        "stderr was: {stderr}"
    );
    let _ = std::fs::remove_dir_all(home);
}
