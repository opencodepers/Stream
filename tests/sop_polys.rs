//! Logical polygons from the remaining polygon and font SOPs.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "stream-sop-polys-{name}-{}-{}",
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

fn rings(home: &Path, scene: &Path, node: &str) -> String {
    let snippet = format!(
        r#"import hou
g = hou.node('/obj/{node}').geometry()
lens = [len(p.points()) for p in g.prims()]
print('RINGS {node}', g.numPoints(), g.numPrims(), lens.count(3), lens.count(4))
"#
    );
    read_geometry(home, scene, &snippet)
}

fn assert_rings(
    home: &Path,
    scene: &Path,
    node: &str,
    points: usize,
    prims: usize,
    triangles: usize,
    quads: usize,
) {
    let stdout = rings(home, scene, node);
    let expected = format!("RINGS {node} {points} {prims} {triangles} {quads}");
    assert!(
        stdout.contains(&expected),
        "expected {expected}, got {stdout}"
    );
}

#[test]
fn refine_keeps_a_quad_grid_all_quads() {
    let home = temp_dir("refine");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
grid = obj.createNode("Grid", "grid")
refine = obj.createNode("Refine", "refine")
refine.setInput(0, grid)
refine.setDisplayFlag(True)
"#,
    );
    assert_eq!(cook(&home, &scene), "points 441 prims 400");
    assert_rings(&home, &scene, "refine", 441, 400, 0, 400);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn poly_split_keeps_a_quad_grid_all_quads() {
    let home = temp_dir("split");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
grid = obj.createNode("Grid", "grid")
split = obj.createNode("PolySplit", "split")
split.parm("Position").set(0.7)
split.parm("Axis").set(2)
split.setInput(0, grid)
split.setDisplayFlag(True)
"#,
    );
    // Plane z = 0.7 cuts the ten quads of the middle row in half: eleven new
    // points along the cut, ten extra quads, every polygon still a quad.
    assert_eq!(cook(&home, &scene), "points 132 prims 110");
    assert_rings(&home, &scene, "split", 132, 110, 0, 110);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn poly_cut_splits_box_faces_into_quads() {
    let home = temp_dir("cut");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
box = obj.createNode("Box", "box")
cut = obj.createNode("PolyCut", "cut")
cut.parm("Position").set(0.0)
cut.setInput(0, box)
cut.setDisplayFlag(True)
"#,
    );
    // Four side faces split into two quads each, plus the two end faces.
    assert_eq!(cook(&home, &scene), "points 32 prims 10");
    assert_rings(&home, &scene, "cut", 32, 10, 0, 10);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn poly_soup_keeps_each_grid_quad_as_a_piece() {
    let home = temp_dir("soup");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
grid = obj.createNode("Grid", "grid")
soup = obj.createNode("PolySoup", "soup")
soup.setInput(0, grid)
soup.setDisplayFlag(True)
"#,
    );
    assert_eq!(cook(&home, &scene), "points 400 prims 100");
    assert_rings(&home, &scene, "soup", 400, 100, 0, 100);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn poly_reduce_on_a_quad_grid_keeps_every_remaining_polygon_a_quad() {
    let home = temp_dir("reduce");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
grid = obj.createNode("Grid", "grid")
reduce = obj.createNode("PolyReduce", "reduce")
reduce.parm("Percent").set(50.0)
reduce.setInput(0, grid)
reduce.setDisplayFlag(True)
"#,
    );
    let result = cook(&home, &scene);
    assert!(result.ends_with("prims 50"), "{result}");
    assert_rings(&home, &scene, "reduce", 110, 50, 0, 50);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn boolean_subtract_of_two_quad_cubes_returns_quads_and_no_stray_triangles() {
    let home = temp_dir("boolean");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
first = obj.createNode("Box", "first")
second = obj.createNode("Box", "second")
move = obj.createNode("Transform", "move")
move.parm("Translate").set((0.8, 0.0, 0.0))
move.setInput(0, second)
boolean = obj.createNode("Boolean", "boolean")
boolean.parm("Operation").set(1)
boolean.setInput(0, first)
boolean.setInput(1, move)
boolean.setDisplayFlag(True)
"#,
    );
    // The overlapping half removes one face of each side; every face of the
    // half box remains a quad and no triangle is created by the cut.
    assert_eq!(cook(&home, &scene), "points 24 prims 6");
    assert_rings(&home, &scene, "boolean", 24, 6, 0, 6);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn poly_wire_makes_quads_along_edges_with_quads_caps() {
    let home = temp_dir("wire");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
box = obj.createNode("Box", "box")
wire = obj.createNode("PolyWire", "wire")
wire.setInput(0, box)
wire.setDisplayFlag(True)
"#,
    );
    // Twelve cube edges, each a four-sided tube of four side quads and two
    // quad caps: 12 * 6 = 72 quads with 12 * 8 = 96 points.
    assert_eq!(cook(&home, &scene), "points 96 prims 72");
    assert_rings(&home, &scene, "wire", 96, 72, 0, 72);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn font_glyph_keeps_its_hole_as_a_separate_polygon() {
    let home = temp_dir("font");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
font = obj.createNode("Font", "font")
font.parm("Text").set("O")
font.setDisplayFlag(True)
"#,
    );
    let stdout = read_geometry(
        &home,
        &scene,
        r#"import hou
g = hou.node('/obj/font').geometry()
front = [p for p in g.prims() if all(pt.position()[2] > 0.05 for pt in p.points())]
lens = [len(p.points()) for p in g.prims()]
assert len(front) == 2, ('front caps', len(front))
assert min(len(p.points()) for p in front) > 8, [len(p.points()) for p in front]
assert lens.count(3) == 0, lens
print('FONT', g.numPrims(), len(front), sorted(len(p.points()) for p in front))
"#,
    );
    assert!(stdout.contains("FONT"), "{stdout}");
    let _ = std::fs::remove_dir_all(home);
}
