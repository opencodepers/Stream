use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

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
fn hython_repl_prints_results_survives_errors_and_keeps_history() {
    let home = temp_home("repl");
    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(["hython", "--no-startup-scripts"])
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env_remove("STREAM_NO_PYTHON")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn hython repl");
    {
        let stdin = child.stdin.as_mut().expect("repl stdin");
        stdin
            .write_all(
                b"x = 2\nx + 3\n1/0\nx * 4\n\ndef twice(v):\n    return v * 2\n\ntwice(21)\nimport hou\nprint('history', len(hou.replHistory()) > 0)\n",
            )
            .expect("feed repl");
    }
    let output = child.wait_with_output().expect("repl output");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "repl exited with {:?}; stderr: {stderr}",
        output.status
    );
    assert!(stdout.contains(">>> "), "stdout was: {stdout}");
    assert!(stdout.contains("... "), "stdout was: {stdout}");
    assert!(stdout.contains("5"), "stdout was: {stdout}");
    assert!(stdout.contains("8"), "stdout was: {stdout}");
    assert!(stdout.contains("42"), "stdout was: {stdout}");
    assert!(stdout.contains("history True"), "stdout was: {stdout}");
    assert!(stderr.contains("ZeroDivisionError"), "stderr was: {stderr}");
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn hython_builds_wires_saves_and_a_second_run_reads_the_vector3() {
    let home = temp_home("scene");
    let out = home.join("built.json");
    let script = home.join("build.py");
    let script_text = format!(
        "import hou\nobj = hou.node('/obj')\nbox = obj.createNode('Box', 'box1')\nxform = obj.createNode('Transform', 'transform1')\ntint = obj.createNode('Color', 'tint1')\nxform.setInput(0, box)\ntint.setInput(0, xform)\nassert xform.input(0).path() == '/obj/box1'\nxform.parm('Translate').set(hou.Vector3(1.5, 2.5, -0.5))\ntint.setDisplayFlag(True)\nhou.hipFile.save({:?})\n",
        out.display().to_string()
    );
    std::fs::write(&script, script_text).expect("write build script");
    let first = hython(
        &home,
        &[
            "--no-startup-scripts",
            script.to_str().expect("script path"),
        ],
    );
    let first_err = String::from_utf8_lossy(&first.stderr);
    assert!(first.status.success(), "build run failed: {first_err}");
    assert!(out.is_file(), "hipFile.save did not write the scene");
    let second = hython(
        &home,
        &[
            "--no-startup-scripts",
            "--scene",
            out.to_str().expect("scene path"),
            "-c",
            "import hou\nv = hou.node('/obj/transform1').parm('Translate').eval()\nprint('readback', v.x, v.y, v.z, [n.name() for n in hou.node('/obj').children()])\n",
        ],
    );
    let stdout = String::from_utf8_lossy(&second.stdout);
    let stderr = String::from_utf8_lossy(&second.stderr);
    assert!(second.status.success(), "read run failed: {stderr}");
    assert!(
        stdout.contains("readback 1.5 2.5 -0.5 ['box1', 'transform1', 'tint1']"),
        "stdout was: {stdout}"
    );

    // One command loads a scene, runs a script and writes the result.
    let edit = home.join("edit.py");
    std::fs::write(
        &edit,
        "import hou\nhou.node('/obj/transform1').parm('Translate').set(hou.Vector3(4.0, 0.0, 0.5))\n",
    )
    .expect("write edit script");
    let resaved = home.join("edited.json");
    let third = hython(
        &home,
        &[
            "--no-startup-scripts",
            edit.to_str().expect("edit path"),
            "--scene",
            out.to_str().expect("scene path"),
            "--save",
            resaved.to_str().expect("save path"),
        ],
    );
    let third_err = String::from_utf8_lossy(&third.stderr);
    assert!(third.status.success(), "edit run failed: {third_err}");
    let fourth = hython(
        &home,
        &[
            "--no-startup-scripts",
            "--scene",
            resaved.to_str().expect("resaved path"),
            "-c",
            "import hou\nv = hou.node('/obj/transform1').parm('Translate').eval()\nprint('edited', v.x, v.y, v.z)\n",
        ],
    );
    let stdout = String::from_utf8_lossy(&fourth.stdout);
    assert!(fourth.status.success(), "resaved run failed");
    assert!(
        stdout.contains("edited 4.0 0.0 0.5"),
        "stdout was: {stdout}"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn hython_destroy_removes_a_node_and_its_wire() {
    let home = temp_home("destroy");
    let script = home.join("destroy.py");
    std::fs::write(
        &script,
        "import hou\nobj = hou.node('/obj')\nbox = obj.createNode('Box', 'box1')\nxform = obj.createNode('Transform', 'xform1')\nxform.setInput(0, box)\nassert xform.input(0).name() == 'box1'\nbox.destroy()\nassert xform.input(0) is None\nassert [n.name() for n in obj.children()] == ['xform1']\nprint('destroyed', [n.name() for n in obj.children()])\n",
    )
    .expect("write destroy script");
    let output = hython(
        &home,
        &[
            "--no-startup-scripts",
            script.to_str().expect("script path"),
        ],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "destroy run failed: {stderr}");
    assert!(
        stdout.contains("destroyed ['xform1']"),
        "stdout was: {stdout}"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn hython_vector_and_matrix_maths_and_vector_parameters() {
    let home = temp_home("maths");
    let script = home.join("maths.py");
    std::fs::write(
        &script,
        r#"import hou
import math
v = hou.Vector3(1, 2, 3)
w = hou.Vector3(4, 5, 6)
assert v + w == hou.Vector3(5, 7, 9)
assert w - v == hou.Vector3(3, 3, 3)
assert v * 2 == hou.Vector3(2, 4, 6)
assert abs(v.dot(w) - 32.0) < 1e-6
assert v.cross(w) == hou.Vector3(-3, 6, -3)
assert abs(v.length() - math.sqrt(14.0)) < 1e-6
assert abs(hou.Vector3(3, 4, 0).normalized().length() - 1.0) < 1e-6
a = hou.Vector2(1, 2)
b = hou.Vector2(3, 4)
assert a + b == hou.Vector2(4, 6)
assert b - a == hou.Vector2(2, 2)
assert a * 3 == hou.Vector2(3, 6)
assert a.dot(b) == 11.0
assert abs(a.length() - math.sqrt(5.0)) < 1e-6
assert abs(hou.Vector2(3, 4).normalized().length() - 1.0) < 1e-6
m = hou.Matrix4()
assert m.identity() == hou.Matrix4.identity()
t = hou.Matrix4((1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 2, 3, 4, 1))
s = hou.Matrix4((2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 1))
assert t.transform(v) == hou.Vector3(3, 5, 6 + 1)
assert t * v == hou.Vector3(3, 5, 7)
assert (t * s).transform(v) == hou.Vector3(6, 10, 14)
assert hou.Matrix4.translation(hou.Vector3(1, 2, 3)) * hou.Vector3(1, 1, 1) == hou.Vector3(2, 3, 4)
xform = hou.node('/obj').createNode('Transform', 'xform1')
xform.parm('Translate').set(hou.Vector3(1.5, 2.5, -0.5))
value = xform.parm('Translate').eval()
assert isinstance(value, hou.Vector3)
assert value == hou.Vector3(1.5, 2.5, -0.5)
print('maths ok', value)
"#,
    )
    .expect("write maths script");
    let output = hython(
        &home,
        &[
            "--no-startup-scripts",
            script.to_str().expect("script path"),
        ],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "maths run failed: {stderr}");
    assert!(
        stdout.contains("maths ok Vector3(1.5, 2.5, -0.5)"),
        "stdout was: {stdout}"
    );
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
