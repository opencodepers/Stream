use std::process::Command;

#[test]
fn app_starts_with_python_disabled() {
    let exe = env!("CARGO_BIN_EXE_stream");
    let output = Command::new(exe)
        .arg("--help")
        .env("STREAM_NO_PYTHON", "1")
        .output()
        .expect("run stream");
    assert!(
        output.status.success(),
        "stream exited with {:?}",
        output.status
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Python: unavailable (disabled by STREAM_NO_PYTHON)"),
        "stderr was: {stderr}"
    );
}
