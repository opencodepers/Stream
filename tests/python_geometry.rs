//! End-to-end checks for geometry built and edited by Python SOP scripts.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "stream-python-geometry-{name}-{}-{}",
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

#[test]
fn script_builds_a_triangle_with_right_point_and_polygon_counts() {
    let home = temp_dir("triangle");
    let scene = home.join("scene.json");
    let script = format!(
        r#"import hou
obj = hou.node("/obj")
py = obj.createNode("Python", "py1")
py.parm("Python").set("""geo = hou.pwd().geometry()
pts = geo.createPoints([(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0)])
geo.createPolygon(pts)
if geo.numPoints() != 3 or geo.numPrims() != 1:
    raise RuntimeError("bad triangle counts")
""")
py.parm("Run over").set(0)
py.setDisplayFlag(True)
hou.hipFile.save({:?})
"#,
        scene.display().to_string()
    );
    let script_path = home.join("build.py");
    std::fs::write(&script_path, script).expect("write build script");
    let output = hython(&home, &[script_path.to_str().expect("path")]);
    assert!(
        output.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(cook(&home, &scene), "points 3 prims 1");
    let stdout = read_geometry(
        &home,
        &scene,
        "import hou\ng = hou.node('/obj/py1').geometry()\nprint('TRI', g.numPoints(), g.numPrims(), [len(p.points()) for p in g.prims()])\n",
    );
    assert!(stdout.contains("TRI 3 1 [3]"), "readback was: {stdout}");
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn point_run_python_sop_moves_every_point_by_its_index() {
    let home = temp_dir("points");
    let scene = home.join("scene.json");
    let script = format!(
        r#"import hou
obj = hou.node("/obj")
src = obj.createNode("Python", "src")
src.parm("Python").set("""geo = hou.pwd().geometry()
pts = geo.createPoints([(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (0.0, 0.0, 1.0)])
geo.createPolygon(pts)
""")
move = obj.createNode("Python", "py_move")
move.parm("Python").set("""p = pt.position()
pt.setPosition((p[0], p[1] + 10.0 + pt.number(), p[2]))
""")
move.parm("Run over").set(2)
move.parm("Number of iterations").set(1)
move.setInput(0, src)
move.setDisplayFlag(True)
hou.hipFile.save({:?})
"#,
        scene.display().to_string()
    );
    let script_path = home.join("build.py");
    std::fs::write(&script_path, script).expect("write build script");
    let output = hython(&home, &[script_path.to_str().expect("path")]);
    assert!(
        output.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(cook(&home, &scene), "points 3 prims 1");
    let stdout = read_geometry(
        &home,
        &scene,
        "import hou\ng = hou.node('/obj/py_move').geometry()\nys = [p.position()[1] for p in g.points()]\nassert ys == [10.0, 11.0, 12.0], ys\nprint('MOVED', ys)\n",
    );
    assert!(
        stdout.contains("MOVED [10.0, 11.0, 12.0]"),
        "readback was: {stdout}"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn vertex_run_with_iterations_runs_the_expected_number_of_times() {
    let home = temp_dir("vertices");
    let scene = home.join("scene.json");
    let script = format!(
        r#"import hou
obj = hou.node("/obj")
src = obj.createNode("Python", "src")
src.parm("Python").set("""geo = hou.pwd().geometry()
pts, prims = geo.createBox((2.0, 2.0, 2.0), (0.0, 0.0, 0.0))
geo.addAttrib(hou.attribType.Point, "runs", 0)
if geo.numPoints() != 8 or geo.numPrims() != 6:
    raise RuntimeError("bad box counts")
""")
loop = obj.createNode("Python", "py_loop")
loop.parm("Python").set("""geo.addAttrib(hou.attribType.Point, "runs", 0)
p = vtx.point()
p.setAttribValue("runs", p.attribValue("runs") + 1)
""")
loop.parm("Run over").set(3)
loop.parm("Number of iterations").set(2)
loop.parm("Merge").set(True)
loop.setInput(0, src)
loop.setDisplayFlag(True)
hou.hipFile.save({:?})
"#,
        scene.display().to_string()
    );
    let script_path = home.join("build.py");
    std::fs::write(&script_path, script).expect("write build script");
    let output = hython(&home, &[script_path.to_str().expect("path")]);
    assert!(
        output.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let cooked = cook(&home, &scene);
    assert!(cooked.starts_with("points 8 "), "cook was: {cooked}");
    let stdout = read_geometry(
        &home,
        &scene,
        "import hou\ng = hou.node('/obj/py_loop').geometry()\nvals = [p.attribValue('runs') for p in g.points()]\nassert g.numVertices() == 24, g.numVertices()\nassert vals == [6] * 8, vals\nprint('VERTEX RUN', int(sum(vals)), [int(v) for v in vals], g.numVertices())\n",
    );
    assert!(
        stdout.contains("VERTEX RUN 48 [6, 6, 6, 6, 6, 6, 6, 6] 24"),
        "readback was: {stdout}"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn string_dict_and_string_array_attributes_survive_save_and_load() {
    let home = temp_dir("attrs");
    let scene = home.join("scene.json");
    let script = format!(
        r#"import hou
obj = hou.node("/obj")
py = obj.createNode("Python", "py1")
py.parm("Python").set("""geo = hou.pwd().geometry()
pts = geo.createPoints([(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0)])
geo.addAttrib(hou.attribType.Point, "label", "")
geo.addAttrib(hou.attribType.Point, "info", {{}})
geo.addAttrib(hou.attribType.Prim, "mat", {{}})
geo.addAttrib(hou.attribType.Vertex, "tags", [])
prim = geo.createPolygon(pts)
geo.points()[0].setAttribValue("label", "hello")
geo.points()[0].setAttribValue("info", {{"a": 1, "b": [2, 3], "c": "x"}})
prim.setAttribValue("mat", {{"shader": "principled", "rough": 0.25}})
for index, vertex in enumerate(prim.vertices()):
    vertex.setAttribValue("tags", ["t%d" % index, "shared"])
""")
py.parm("Run over").set(0)
py.setDisplayFlag(True)
hou.hipFile.save({:?})
"#,
        scene.display().to_string()
    );
    let script_path = home.join("build.py");
    std::fs::write(&script_path, script).expect("write build script");
    let output = hython(&home, &[script_path.to_str().expect("path")]);
    assert!(
        output.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let saved = std::fs::read_to_string(&scene).expect("read scene");
    assert!(saved.contains("hello"), "scene lacks the string value");
    assert!(saved.contains("principled"), "scene lacks the dict value");
    assert!(
        saved.contains("shared"),
        "scene lacks the string-array value"
    );
    let stdout = read_geometry(
        &home,
        &scene,
        r#"import hou
g = hou.node('/obj/py1').geometry()
p = g.points()[0]
assert p.attribValue('label') == 'hello'
assert p.attribValue('info') == {'a': 1, 'b': [2, 3], 'c': 'x'}
prim = g.prims()[0]
assert prim.attribValue('mat') == {'shader': 'principled', 'rough': 0.25}
tags = [v.attribValue('tags') for v in prim.vertices()]
assert tags == [['t0', 'shared'], ['t1', 'shared'], ['t2', 'shared']], tags
print('ATTRS OK', p.attribValue('label'), p.attribValue('info'), prim.attribValue('mat'), tags)
"#,
    );
    assert!(stdout.contains("ATTRS OK"), "readback was: {stdout}");
    assert!(
        stdout.contains("'shader': 'principled'"),
        "readback was: {stdout}"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn vex_reads_and_writes_string_dict_and_string_array_attributes() {
    let home = temp_dir("vex");
    let scene = home.join("scene.json");
    let script = format!(
        r#"import hou
obj = hou.node("/obj")
py = obj.createNode("Python", "py1")
py.parm("Python").set("""geo = hou.pwd().geometry()
pts = geo.createPoints([(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0)])
geo.createPolygon(pts)
geo.addAttrib(hou.attribType.Point, "label", "")
geo.addAttrib(hou.attribType.Point, "info", {{}})
for index, point in enumerate(pts):
    point.setAttribValue("label", "v%d" % index)
    point.setAttribValue("info", {{"word": "w%d" % index, "n": index}})
""")
wr = obj.createNode("AttributeWrangle", "wr1")
wr.parm("VEXpression").set("""s@copied = s@label;
s@word = d@info.word;
d@copy = d@info;
s[]@tags = {{"alpha", "beta"}};
""")
wr.setInput(0, py)
wr.setDisplayFlag(True)
hou.hipFile.save({:?})
"#,
        scene.display().to_string()
    );
    let script_path = home.join("build.py");
    std::fs::write(&script_path, script).expect("write build script");
    let output = hython(&home, &[script_path.to_str().expect("path")]);
    assert!(
        output.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = read_geometry(
        &home,
        &scene,
        "import hou\np = hou.node('/obj/wr1').geometry().points()[1]\nprint('VEXATTR', p.attribValue('copied'), p.attribValue('word'), p.attribValue('copy'), p.attribValue('tags'))\n",
    );
    assert!(
        stdout.contains("VEXATTR v1 w1 {'n': 1, 'word': 'w1'} ['alpha', 'beta']"),
        "readback was: {stdout}"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn box_built_in_python_renders_headless() {
    let home = temp_dir("box");
    let scene = home.join("scene.json");
    let script = format!(
        r#"import hou
obj = hou.node("/obj")
py = obj.createNode("Python", "py1")
py.parm("Python").set("""geo = hou.pwd().geometry()
pts, prims = geo.createBox((2.0, 2.0, 2.0), (0.0, 0.0, 0.0))
if geo.numPoints() != 8 or geo.numPrims() != 6:
    raise RuntimeError("bad box counts")
""")
py.parm("Run over").set(0)
py.setDisplayFlag(True)
hou.hipFile.save({:?})
"#,
        scene.display().to_string()
    );
    let script_path = home.join("build.py");
    std::fs::write(&script_path, script).expect("write build script");
    let output = hython(&home, &[script_path.to_str().expect("path")]);
    assert!(
        output.status.success(),
        "build failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = read_geometry(
        &home,
        &scene,
        "import hou\ng = hou.node('/obj/py1').geometry()\nprint('BOX', g.numPoints(), g.numPrims())\n",
    );
    assert!(stdout.contains("BOX 8 6"), "readback was: {stdout}");
    let png = home.join("box.png");
    let output = stream(
        &home,
        &[
            "shot",
            scene.to_str().expect("scene path"),
            "--out",
            png.to_str().expect("png path"),
            "--size",
            "800x500",
        ],
    );
    assert!(
        output.status.success(),
        "shot failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = std::fs::read(&png).expect("read rendered png");
    assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']), "not a PNG");
    assert!(
        bytes.len() > 5000,
        "render looks empty: {} bytes",
        bytes.len()
    );
    let _ = std::fs::remove_dir_all(home);
}
