//! Logical polygons from SOP generators and topology-rebuilding modifiers.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "stream-sop-quads-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos())
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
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

fn hython(home: &Path, args: &[&str]) -> Output {
    let mut full = vec!["hython", "--no-startup-scripts"];
    full.extend_from_slice(args);
    stream(home, &full)
}

fn build_scene(home: &Path, script: &str) -> PathBuf {
    let scene = home.join("scene.json");
    let source = format!(
        "{script}\nhou.hipFile.save({:?})\n",
        scene.display().to_string()
    );
    let path = home.join("build.py");
    std::fs::write(&path, source).expect("write build script");
    let output = hython(home, &[path.to_str().expect("script path")]);
    assert!(
        output.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    scene
}

fn cook(home: &Path, scene: &Path) -> String {
    let output = stream(home, &["cook", scene.to_str().expect("scene path")]);
    assert!(
        output.status.success(),
        "cook failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn read_geometry(home: &Path, scene: &Path, snippet: &str) -> String {
    let output = hython(
        home,
        &[
            "--scene",
            scene.to_str().expect("scene path"),
            "-c",
            snippet,
        ],
    );
    assert!(
        output.status.success(),
        "readback failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn assert_ring_lengths(home: &Path, scene: &Path, node: &str, expected: &[(usize, usize)]) {
    let checks: String = expected
        .iter()
        .map(|(sides, count)| {
            format!(
                "assert lens.count({sides}) == {count}, ('{node}', {sides}, lens.count({sides}))\n"
            )
        })
        .collect();
    let snippet = format!(
        r#"import hou
g = hou.node('/obj/{node}').geometry()
lens = [len(p.points()) for p in g.prims()]
{checks}print('RINGS {node}', len(lens), lens.count(3), lens.count(4))
"#
    );
    let stdout = read_geometry(home, scene, &snippet);
    assert!(
        stdout.contains(&format!(
            "RINGS {node} {} {} {}",
            expected.iter().map(|(_, count)| count).sum::<usize>(),
            expected
                .iter()
                .find(|(sides, _)| *sides == 3)
                .map_or(0, |(_, count)| *count),
            expected
                .iter()
                .find(|(sides, _)| *sides == 4)
                .map_or(0, |(_, count)| *count)
        )),
        "ring check failed: {stdout}"
    );
}

#[test]
fn default_grid_is_100_quads_with_121_points_and_default_box_is_6_quads() {
    let home = temp_dir("defaults");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
grid = obj.createNode("Grid", "grid")
box = obj.createNode("Box", "box")
grid.setDisplayFlag(True)
box.setDisplayFlag(True)
"#,
    );
    assert_eq!(cook(&home, &scene), "points 24 prims 6");
    let stdout = read_geometry(
        &home,
        &scene,
        r#"import hou
g = hou.node('/obj/grid').geometry()
assert g.numPoints() == 121, g.numPoints()
assert g.numPrims() == 100, g.numPrims()
assert all(len(p.points()) == 4 for p in g.prims())
b = hou.node('/obj/box').geometry()
assert b.numPrims() == 6, b.numPrims()
assert all(len(p.points()) == 4 for p in b.prims())
print('GRID', g.numPoints(), g.numPrims())
print('BOX', b.numPoints(), b.numPrims())
"#,
    );
    assert!(stdout.contains("GRID 121 100"), "{stdout}");
    assert!(stdout.contains("BOX 24 6"), "{stdout}");
    assert_ring_lengths(&home, &scene, "grid", &[(4, 100)]);
    assert_ring_lengths(&home, &scene, "box", &[(4, 6)]);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn default_sphere_has_720_quads_and_80_pole_triangles() {
    let home = temp_dir("sphere");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
sphere = obj.createNode("Sphere", "sphere")
sphere.setDisplayFlag(True)
"#,
    );
    assert_eq!(cook(&home, &scene), "points 861 prims 800");
    assert_ring_lengths(&home, &scene, "sphere", &[(3, 80), (4, 720)]);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn subdivide_keeps_a_quad_grid_all_quads_and_triangulate_makes_triangles() {
    let home = temp_dir("modifiers");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
grid = obj.createNode("Grid", "grid")
sub = obj.createNode("Subdivide", "sub")
sub.setInput(0, grid)
tri = obj.createNode("Triangulate", "tri")
tri.setInput(0, grid)
sub.setDisplayFlag(True)
"#,
    );
    assert_eq!(cook(&home, &scene), "points 441 prims 400");
    assert_ring_lengths(&home, &scene, "sub", &[(4, 400)]);
    let stdout = read_geometry(
        &home,
        &scene,
        r#"import hou
sub = hou.node('/obj/sub').geometry()
assert sub.numPrims() == 400 and all(len(p.points()) == 4 for p in sub.prims())
tri = hou.node('/obj/tri').geometry()
assert tri.numPrims() == 200, tri.numPrims()
assert all(len(p.points()) == 3 for p in tri.prims())
print('TRIANGULATED', tri.numPrims())
"#,
    );
    assert!(stdout.contains("TRIANGULATED 200"), "{stdout}");
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn vex_primitives_over_sop_made_quads_runs_once_per_quad() {
    let home = temp_dir("vex");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
grid = obj.createNode("Grid", "grid")
create = obj.createNode("AttributeCreate", "create")
create.parm("Name").set("visits")
create.parm("Class").set(1)
create.parm("Value").set(0.0)
create.setInput(0, grid)
wr = obj.createNode("AttributeWrangle", "wr")
wr.parm("VEXpression").set("f@visits += 1.0;")
wr.parm("Run Over").set(1)
wr.setInput(0, create)
wr.setDisplayFlag(True)
"#,
    );
    assert_eq!(cook(&home, &scene), "points 121 prims 100");
    let stdout = read_geometry(
        &home,
        &scene,
        r#"import hou
g = hou.node('/obj/wr').geometry()
assert g.numPrims() == 100, g.numPrims()
assert all(len(p.points()) == 4 for p in g.prims())
assert abs(sum(p.attribValue('visits') for p in g.prims()) - 100.0) < 1e-4
assert all(abs(p.attribValue('visits') - 1.0) < 1e-4 for p in g.prims())
print('VEX', g.numPrims(), int(round(sum(p.attribValue('visits') for p in g.prims()))))
"#,
    );
    assert!(stdout.contains("VEX 100 100"), "{stdout}");
    let _ = std::fs::remove_dir_all(home);
}
