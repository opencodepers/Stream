//! End-to-end VOP network: a Grid moves in Y by a sine of Time and takes its
//! colour from the point normal, run through the real binary and Python HOM.

use std::path::Path;
use std::process::Command;

fn graph_json() -> &'static str {
    r#"{"nodes":[
        {"id":1,"kind":"Global","inputs":[],"values":[3.0],"text":["Time"],"pos":[0.0,0.0]},
        {"id":2,"kind":"Sin","inputs":[1],"values":[],"text":[],"pos":[150.0,0.0]},
        {"id":3,"kind":"Constant","inputs":[],"values":[1.0,0.0,0.5,0.0],"text":[],"pos":[0.0,66.0]},
        {"id":4,"kind":"Multiply","inputs":[2,3],"values":[],"text":[],"pos":[300.0,33.0]},
        {"id":5,"kind":"Global","inputs":[],"values":[0.0],"text":["P"],"pos":[0.0,132.0]},
        {"id":6,"kind":"Add","inputs":[5,4],"values":[],"text":[],"pos":[450.0,70.0]},
        {"id":7,"kind":"Global","inputs":[],"values":[1.0],"text":["N"],"pos":[0.0,198.0]},
        {"id":8,"kind":"Output","inputs":[6],"values":[],"text":["P"],"pos":[600.0,70.0]},
        {"id":9,"kind":"Output","inputs":[7],"values":[],"text":["Cd"],"pos":[600.0,180.0]}
    ],"outputs":[]}"#
}

fn scene_json() -> String {
    let escaped = graph_json()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    format!(
        r#"{{
        "app": "stream",
        "version": 2,
        "nodes": [
            {{"title": "grid", "kind": "Grid", "params": [{{"Vec3": [4.0, 0.0, 4.0]}}, {{"Int": 10}}], "pos": [0.0, 0.0]}},
            {{"title": "vop", "kind": "VopNetwork", "params": [{{"Text": "vop"}}, {{"Text": "amount"}}, {{"Enum": 0}}, {{"Text": "{escaped}"}}], "pos": [250.0, 0.0]}}
        ],
        "edges": [{{"from": 0, "to": 1, "slot": 0}}],
        "display": 1,
        "playback": {{"start": 1.0, "end": 120.0, "fps": 24.0, "frame": 1.0}}
    }}"#
    )
}

fn hython(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("hython")
        .args(["--no-startup-scripts"])
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("STREAM_NO_PYTHON")
        .output()
        .expect("run hython")
}

#[test]
fn vop_network_moves_a_grid_by_sine_time_and_colours_it_from_the_normal() {
    let dir = std::env::temp_dir().join(format!("stream-vop-network-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let scene = dir.join("scene.json");
    std::fs::write(&scene, scene_json()).expect("write scene");
    let script = r#"import hou, math
g = hou.node('/obj/vop').geometry()
assert g.numPoints() == 121, g.numPoints()
assert g.numPrims() == 100, g.numPrims()
expected = 0.5 * math.sin(1.0 / 24.0)
for point in g.points():
    assert abs(point.position()[1] - expected) < 1e-4, (point.position(), expected)
    cd = point.attribValue('Cd')
    assert abs(cd[0]) < 1e-4 and abs(cd[1] - 1.0) < 1e-4 and abs(cd[2]) < 1e-4, cd
print('VOP OK', g.numPoints(), round(expected, 4))
"#;
    let output = hython(
        &dir,
        &["--scene", scene.to_str().expect("scene path"), "-c", script],
    );
    assert!(
        output.status.success(),
        "readback failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("VOP OK 121"), "readback was: {stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}
