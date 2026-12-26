use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-panels-{name}-{}-{}",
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

fn write_script(folder: &Path, name: &str, source: &str) -> PathBuf {
    std::fs::create_dir_all(folder).expect("create script folder");
    let path = folder.join(name);
    std::fs::write(&path, source).expect("write script");
    path
}

const GOOD_PANEL: &str = r#"
from stream import panels as p

def build(ctx):
    p.label('Hello from the test panel')

p.register('list_test_panel', 'List Test Panel', build)
"#;

#[test]
fn panels_list_scans_the_panel_dir_and_user_scripts_folder() {
    let home = temp_home("list");
    let extra = home.join("extra_panels");
    write_script(&extra, "list_test.py", GOOD_PANEL);
    let user_folder = home.join(".stream").join("panels");
    write_script(
        &user_folder,
        "user_test.py",
        r#"
from stream import panels as p
p.register('user_panel', 'User Panel', lambda ctx: None)
"#,
    );

    let output = stream(
        &home,
        &[
            "panels",
            "list",
            "--no-startup-scripts",
            "--python-panel-dir",
            extra.to_str().expect("extra path"),
        ],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "panels list failed: {stderr}\n{stdout}"
    );
    assert!(
        stdout.contains("Loaded 2 Python panels"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("list_test_panel"), "stdout: {stdout}");
    assert!(stdout.contains("List Test Panel"), "stdout: {stdout}");
    assert!(stdout.contains("user_panel"), "stdout: {stdout}");
    assert!(stdout.contains("User Panel"), "stdout: {stdout}");
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn panels_check_reports_a_good_script_and_a_bad_script() {
    let home = temp_home("check");
    let good = write_script(&home, "good_panel.py", GOOD_PANEL);
    let output = stream(
        &home,
        &[
            "panels",
            "check",
            "--no-startup-scripts",
            good.to_str().expect("good path"),
        ],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "panels check failed: {stderr}\n{stdout}"
    );
    assert!(stdout.contains("OK:"), "stdout: {stdout}");
    assert!(stdout.contains("list_test_panel"), "stdout: {stdout}");
    assert!(stdout.contains("List Test Panel"), "stdout: {stdout}");

    let bad = write_script(
        &home,
        "bad_panel.py",
        "from stream import panels as p\np.register('bad name', 'Bad', None)\n",
    );
    let output = stream(
        &home,
        &[
            "panels",
            "check",
            "--no-startup-scripts",
            bad.to_str().expect("bad path"),
        ],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "a bad script must fail check: {stdout}\n{stderr}"
    );
    assert!(
        stderr.contains("Traceback") && stderr.contains("ValueError"),
        "stderr: {stderr}"
    );

    let missing = home.join("missing.py");
    let output = stream(
        &home,
        &[
            "panels",
            "check",
            "--no-startup-scripts",
            missing.to_str().expect("missing path"),
        ],
    );
    assert!(!output.status.success(), "a missing file must fail check");
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn panels_list_loads_both_shipped_examples() {
    let home = temp_home("examples");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/python_panels");
    let output = stream(
        &home,
        &[
            "panels",
            "list",
            "--no-startup-scripts",
            "--python-panel-dir",
            examples.to_str().expect("examples path"),
        ],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "examples list failed: {stderr}\n{stdout}"
    );
    assert!(
        stdout.contains("Loaded 2 Python panels"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("resolution"), "stdout: {stdout}");
    assert!(stdout.contains("Resolution"), "stdout: {stdout}");
    assert!(stdout.contains("scene_tree"), "stdout: {stdout}");
    assert!(stdout.contains("Scene Tree"), "stdout: {stdout}");
    let _ = std::fs::remove_dir_all(home);
}
