//! Logical polygons, generic createPrim shapes, Python groups and picking.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "stream-poly-quads-{name}-{}-{}",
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

fn run_script(home: &Path, source: &str) -> String {
    let path = home.join(format!(
        "build-{}.py",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos())
    ));
    std::fs::write(&path, source).expect("write build script");
    let output = hython(home, &[path.to_str().expect("script path")]);
    assert!(
        output.status.success(),
        "script failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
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
fn a_python_quad_stays_one_polygon_with_four_points_after_save_and_load() {
    let home = temp_dir("quad");
    let scene = home.join("scene.json");
    let resaved = home.join("resaved.json");
    run_script(
        &home,
        &format!(
            r#"import hou
obj = hou.node("/obj")
py = obj.createNode("Python", "py1")
py.parm("Python").set("""geo = hou.pwd().geometry()
pts = geo.createPoints([(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 1.0, 0.0), (0.0, 1.0, 0.0)])
prim = geo.createPolygon(pts)
if geo.numPoints() != 4 or geo.numPrims() != 1 or prim.numVertices() != 4:
    raise RuntimeError("bad quad counts")
""")
py.parm("Run over").set(0)
py.setDisplayFlag(True)
hou.hipFile.save({:?})
"#,
            scene.display().to_string()
        ),
    );
    assert_eq!(cook(&home, &scene), "points 4 prims 1");
    let snippet = r#"import hou
g = hou.node('/obj/py1').geometry()
p = g.prims()[0]
assert g.numPoints() == 4, g.numPoints()
assert g.numPrims() == 1, g.numPrims()
assert p.isPolygon()
assert len(p.points()) == 4, len(p.points())
assert g.numVertices() == 4, g.numVertices()
print('QUAD', g.numPoints(), g.numPrims(), len(p.points()))
"#;
    let stdout = read_geometry(&home, &scene, snippet);
    assert!(stdout.contains("QUAD 4 1 4"), "readback was: {stdout}");
    // Load the saved scene, save it again, and read the same logical polygon.
    let edit = home.join("resave.py");
    std::fs::write(&edit, "import hou\n").expect("write resave script");
    let loaded = hython(
        &home,
        &[
            edit.to_str().expect("resave script"),
            "--scene",
            scene.to_str().expect("scene path"),
            "--save",
            resaved.to_str().expect("resave path"),
        ],
    );
    assert!(
        loaded.status.success(),
        "resave failed: {}",
        String::from_utf8_lossy(&loaded.stderr)
    );
    let stdout = read_geometry(&home, &resaved, snippet);
    assert!(stdout.contains("QUAD 4 1 4"), "resaved was: {stdout}");
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn vex_over_a_quad_runs_once_and_primpoints_reads_four_points() {
    let home = temp_dir("vex");
    let scene = home.join("scene.json");
    run_script(
        &home,
        &format!(
            r#"import hou
obj = hou.node("/obj")
py = obj.createNode("Python", "py1")
py.parm("Python").set("""geo = hou.pwd().geometry()
pts = geo.createPoints([(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 0.0, 1.0), (0.0, 0.0, 1.0)])
geo.createPolygon(pts)
geo.addAttrib(hou.attribType.Prim, "visits", 0.0)
geo.addAttrib(hou.attribType.Prim, "count", 0.0)
geo.addAttrib(hou.attribType.Prim, "np", 0.0)
geo.addAttrib(hou.attribType.Prim, "nv", 0.0)
geo.addAttrib(hou.attribType.Prim, "verts", [])
""")
wr = obj.createNode("AttributeWrangle", "wr1")
wr.parm("VEXpression").set("""f@visits += 1.0;
f@count = len(primpoints(0, primnum));
f@np = nprims(0);
f@nv = len(primverts(0, primnum));
@verts = primpoints(0, primnum);
""")
wr.parm("Run Over").set(1)
wr.setInput(0, py)
wr.setDisplayFlag(True)
hou.hipFile.save({:?})
"#,
            scene.display().to_string()
        ),
    );
    assert_eq!(cook(&home, &scene), "points 4 prims 1");
    let stdout = read_geometry(
        &home,
        &scene,
        r#"import hou
g = hou.node('/obj/wr1').geometry()
assert g.numPrims() == 1, g.numPrims()
p = g.prims()[0]
assert int(round(p.attribValue('visits'))) == 1, p.attribValue('visits')
assert int(round(p.attribValue('count'))) == 4, p.attribValue('count')
assert int(round(p.attribValue('np'))) == 1, p.attribValue('np')
assert int(round(p.attribValue('nv'))) == 4, p.attribValue('nv')
verts = [int(v) for v in p.attribValue('verts')]
assert verts == [0, 1, 2, 3], verts
print('VEX QUAD', int(round(p.attribValue('visits'))), int(round(p.attribValue('count'))), verts)
"#,
    );
    assert!(
        stdout.contains("VEX QUAD 1 4 [0, 1, 2, 3]"),
        "readback was: {stdout}"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn viewport_pick_maps_a_triangle_back_to_its_logical_polygon() {
    let home = temp_dir("pick");
    let scene = home.join("scene.json");
    run_script(
        &home,
        &format!(
            r#"import hou
obj = hou.node("/obj")
py = obj.createNode("Python", "py1")
py.parm("Python").set("""geo = hou.pwd().geometry()
for base in (0.0, 2.0):
    pts = geo.createPoints([(base, 0.0, 0.0), (base, 0.0, 1.0), (base + 1.0, 0.0, 1.0), (base + 1.0, 0.0, 0.0)])
    geo.createPolygon(pts)
""")
py.parm("Run over").set(0)
py.setDisplayFlag(True)
hou.hipFile.save({:?})
"#,
            scene.display().to_string()
        ),
    );
    assert_eq!(cook(&home, &scene), "points 8 prims 2");
    for (x, expected) in [(0.5, "prim 0"), (2.5, "prim 1")] {
        let output = stream(
            &home,
            &[
                "pick",
                scene.to_str().expect("scene path"),
                "--at",
                &format!("{x}"),
                "0.0",
                "0.5",
            ],
        );
        assert!(
            output.status.success(),
            "pick failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains(expected),
            "pick at {x} was: {stdout} (wanted {expected})"
        );
    }
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn create_prim_makes_each_shape_with_the_expected_counts_and_point_attributes() {
    let home = temp_dir("createprim");
    let scene = home.join("scene.json");
    let cases = [
        (
            "poly",
            "[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 1.0, 0.0), (0.0, 1.0, 0.0)]",
            4,
            1,
        ),
        (
            "polyline",
            "[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 1.0, 0.0)]",
            3,
            1,
        ),
        ("mesh", "None", 1681, 1),
        (
            "tet",
            "[(0.0, 1.0, 0.0), (1.0, -1.0, 1.0), (-1.0, -1.0, 1.0), (0.0, -1.0, -1.0)]",
            4,
            1,
        ),
        ("circle", "None", 65, 1),
        ("sphere", "None", 861, 1),
        ("tube", "None", 194, 1),
    ];
    let mut build = String::from("import hou\nobj = hou.node('/obj')\n");
    for (kind, points, points_count, prims_count) in cases {
        build.push_str(&format!(
            r#"node = obj.createNode("Python", "{kind}")
node.parm("Python").set("""geo = hou.pwd().geometry()
prim = geo.createPrim("{kind}", {points})
geo.addAttrib(hou.attribType.Prim, "tag", "")
prim.setAttribValue("tag", "{kind}")
if geo.numPoints() != {points_count} or geo.numPrims() != {prims_count}:
    raise RuntimeError("{kind} counts: %d %d" % (geo.numPoints(), geo.numPrims()))
for attr in ("N", "Ng", "up"):
    if geo.findPointAttrib(attr) is None:
        raise RuntimeError("{kind} missing " + attr)
if len(geo.pointFloatAttribValues("Ng")) != 3 * geo.numPoints() or len(geo.pointFloatAttribValues("up")) != 3 * geo.numPoints():
    raise RuntimeError("{kind} bad shape attribute length")
""")
node.parm("Run over").set(0)
"#
        ));
    }
    build.push_str(&format!(
        "hou.hipFile.save({:?})\n",
        scene.display().to_string()
    ));
    run_script(&home, &build);
    let mut snippet = String::from("import hou\n");
    for (kind, _, points_count, prims_count) in cases {
        snippet.push_str(&format!(
            r#"g = hou.node('/obj/{kind}').geometry()
assert g.numPoints() == {points_count}, ('{kind}', g.numPoints())
assert g.numPrims() == {prims_count}, ('{kind}', g.numPrims())
assert g.prims()[0].attribValue('tag') == '{kind}'
for attr in ('N', 'Ng', 'up'):
    assert g.findPointAttrib(attr) is not None, ('{kind}', attr)
print('{kind}', g.numPoints(), g.numPrims())
"#
        ));
    }
    let stdout = read_geometry(&home, &scene, &snippet);
    for (kind, _, points_count, prims_count) in cases {
        let line = format!("{kind} {points_count} {prims_count}");
        assert!(stdout.contains(&line), "missing {line} in: {stdout}");
    }
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn a_python_group_selects_the_same_points_as_the_numeric_group_in_a_sop_field() {
    let home = temp_dir("group");
    let scene = home.join("scene.json");
    run_script(
        &home,
        &format!(
            r#"import hou
obj = hou.node("/obj")
py = obj.createNode("Python", "py1")
py.parm("Python").set("""geo = hou.pwd().geometry()
pts = []
for z in range(3):
    for x in range(3):
        pts.append(geo.addPoint((float(x), 0.0, float(z))))
for z in range(2):
    for x in range(2):
        a = z * 3 + x
        geo.createPolygon([pts[a], pts[a + 1], pts[a + 4], pts[a + 3]])
geo.addGroup("point", "right", [pts[2], pts[5], pts[8]])
geo.addGroup("prim", "top", [2, 3])
""")
named = obj.createNode("Delete", "del_named")
named.parm("Group").set("right")
named.setInput(0, py)
numeric = obj.createNode("Delete", "del_numeric")
numeric.parm("Group").set("2 5 8")
numeric.setInput(0, py)
numeric.setDisplayFlag(True)
hou.hipFile.save({:?})
"#,
            scene.display().to_string()
        ),
    );
    assert_eq!(cook(&home, &scene), "points 6 prims 2");
    let stdout = read_geometry(
        &home,
        &scene,
        r#"import hou
named = hou.node('/obj/del_named').geometry()
numeric = hou.node('/obj/del_numeric').geometry()
assert named.numPoints() == numeric.numPoints() == 6
assert named.numPrims() == numeric.numPrims() == 2
a = [tuple(p.position()) for p in named.points()]
b = [tuple(p.position()) for p in numeric.points()]
assert a == b, (a, b)
print('GROUP', named.numPoints(), named.numPrims(), a)
"#,
    );
    assert!(
        stdout.contains("GROUP 6 2") && stdout.contains("(0.0, 0.0, 0.0)"),
        "readback was: {stdout}"
    );
    let _ = std::fs::remove_dir_all(home);
}
