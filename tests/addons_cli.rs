use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_store(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("stream-addons-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn stream(store: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_stream"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("STREAM_ADDONS_DIR", store)
        .env("STREAM_NO_PYTHON", "1")
        .args(args)
        .output()
        .expect("run stream")
}

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

#[test]
fn cli_installs_lists_and_removes_the_trial_addon() {
    let store = temp_store("trial");
    let example =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/addons/stream_trial.hda");
    let example_text = example.display().to_string();

    // Install: the operator, its parameters and its promoted flags come back.
    let installed = stream(&store, &["addons", "install", &example_text]);
    assert!(
        installed.status.success(),
        "install failed: {}",
        stderr(&installed)
    );
    let out = stdout(&installed);
    assert!(out.contains("Installed stream-trial-1-0-"), "{out}");
    assert!(out.contains("stream::trial::1.0"), "{out}");
    assert!(out.contains("Trial Operator"), "{out}");
    assert!(
        out.contains("11 param(s), 3 promoted: amount, segments, twist"),
        "{out}"
    );

    // The original file is kept byte for byte and the registry is written.
    let registry = std::fs::read_to_string(store.join("registry.json")).expect("registry.json");
    assert!(registry.contains("stream::trial::1.0"));
    let files: Vec<PathBuf> = std::fs::read_dir(store.join("files"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1);
    assert_eq!(
        std::fs::read(&files[0]).unwrap(),
        std::fs::read(&example).unwrap()
    );

    // Installing the same operator again is refused with a clear message.
    let again = stream(&store, &["addons", "install", &example_text]);
    assert!(!again.status.success());
    assert!(
        stderr(&again).contains("already installed as"),
        "{}",
        stderr(&again)
    );

    // List shows the asset and its operators.
    let listed = stream(&store, &["addons", "list"]);
    assert!(listed.status.success());
    let out = stdout(&listed);
    assert!(out.contains("1 add-on(s) in"), "{out}");
    assert!(out.contains("stream_trial.hda"), "{out}");
    assert!(out.contains("Trial Operator"), "{out}");

    // Remove by operator type, then list is empty and the stored file is gone.
    let removed = stream(&store, &["addons", "remove", "stream::trial::1.0"]);
    assert!(removed.status.success(), "{}", stderr(&removed));
    assert!(stdout(&removed).contains("Removed stream-trial-1-0-"));
    let listed = stream(&store, &["addons", "list"]);
    assert!(listed.status.success());
    assert!(stdout(&listed).contains("No add-ons installed"));
    assert!(!files[0].exists());
    let removed_again = stream(&store, &["addons", "remove", "stream::trial::1.0"]);
    assert!(!removed_again.status.success());
    assert!(stderr(&removed_again).contains("no installed add-on matches"));
    let _ = std::fs::remove_dir_all(&store);
}

#[test]
fn cli_reports_unreadable_files_without_panicking() {
    let store = temp_store("errors");
    let bad = store.join("not_an_addon.hda");
    std::fs::write(&bad, b"this is not a Houdini add-on file").unwrap();
    let bad_text = bad.display().to_string();

    let failed = stream(&store, &["addons", "install", &bad_text]);
    assert!(!failed.status.success());
    let error = stderr(&failed);
    assert!(error.contains("install failed"), "{error}");
    assert!(error.contains("not_an_addon.hda"), "{error}");
    assert!(!error.contains("panicked"), "{error}");

    let missing = stream(&store, &["addons", "install", "/nonexistent/nope.hda"]);
    assert!(!missing.status.success());
    assert!(
        stderr(&missing).contains("nope.hda"),
        "{}",
        stderr(&missing)
    );

    let sections = stream(&store, &["addons", "sections", &bad_text]);
    assert!(!sections.status.success());
    assert!(
        stderr(&sections).contains("unknown add-on file format"),
        "{}",
        stderr(&sections)
    );
    assert!(!store.join("registry.json").exists());

    // Nothing was installed by the failed attempts.
    let listed = stream(&store, &["addons", "list"]);
    assert!(listed.status.success());
    assert!(stdout(&listed).contains("No add-ons installed"));
    let _ = std::fs::remove_dir_all(&store);
}
