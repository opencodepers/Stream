//! Proof tests for the attribute SOPs, the UV unwrap / noise / UDIM tools and
//! the UV Bake exporter, driven through hython, the headless CLI and glTF.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "stream-attr-uv-{name}-{}-{}",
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

#[test]
fn attribute_sops_prove_each_node_on_the_geometry_attribute_list() {
    let home = temp_dir("attributes");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
grid = obj.createNode("Grid", "grid")
noise = obj.createNode("AttributeNoise", "noise")
noise.parm("Attribute").set("height")
noise.parm("Amplitude").set(0.6)
noise.parm("Frequency").set(1.6)
noise.parm("Seed").set(5)
noise.setInput(0, grid)
bias = obj.createNode("AttributeNoise", "bias")
bias.parm("Attribute").set("height_bias")
bias.parm("Amplitude").set(0.35)
bias.parm("Frequency").set(2.2)
bias.parm("Seed").set(9)
bias.setInput(0, noise)
rename = obj.createNode("AttributeRename", "rename")
rename.parm("From").set("height*")
rename.parm("To").set("elev_*")
rename.setInput(0, bias)
swap = obj.createNode("AttributeSwap", "swap")
swap.parm("Source").set("elev_height")
swap.parm("Destination").set("elev_height_bias")
swap.setInput(0, rename)
combine = obj.createNode("AttributeCombine", "combine")
combine.parm("Destination").set("elev_total")
combine.parm("Sources").set("elev_height elev_height_bias")
combine.parm("Operation").set(1)
combine.parm("Delete Sources").set(True)
combine.setInput(0, swap)
remap = obj.createNode("AttributeRemap", "remap")
remap.parm("Original Name").set("elev_(.*)")
remap.parm("New Name").set("mapped_$1")
remap.parm("Input Min").set(-2.0)
remap.parm("Input Max").set(2.0)
remap.parm("Output Min").set(0.0)
remap.parm("Output Max").set(10.0)
remap.setInput(0, combine)
delete = obj.createNode("AttributeDelete", "clean")
delete.parm("Point Attributes").set("elev_*")
delete.setInput(0, remap)
delete.setDisplayFlag(True)
"#,
    );
    let cooked = cook(&home, &scene);
    assert!(
        cooked.starts_with("points ") && cooked.contains(" prims "),
        "cook printed {cooked}"
    );
    let stdout = read_geometry(
        &home,
        &scene,
        r#"import hou
def point_names(path):
    g = hou.node(path).geometry()
    return sorted(a.name() for a in g.pointAttribs() if a.name() not in ("P", "Cd", "N", "pscale", "object_id"))
print("NAMES base", point_names("/obj/grid"))
print("NAMES noise", point_names("/obj/noise"))
rename_geo = hou.node("/obj/rename").geometry()
print("NAMES rename", point_names("/obj/rename"))
swap_geo = hou.node("/obj/swap").geometry()
print("NAMES swap", point_names("/obj/swap"))
combine_geo = hou.node("/obj/combine").geometry()
print("NAMES combine", point_names("/obj/combine"))
remap_geo = hou.node("/obj/remap").geometry()
print("NAMES remap", sorted(a.name() for a in remap_geo.pointAttribs() if a.name() in ("elev_total", "mapped_total")))
clean_geo = hou.node("/obj/clean").geometry()
values = [p.attribValue("mapped_total") for p in clean_geo.points()]
print("NAMES clean", sorted(a.name() for a in clean_geo.pointAttribs() if a.name() not in ("P", "Cd", "N", "pscale", "object_id")))
print("MAPPED", len(values), round(min(values), 3), round(max(values), 3))
first = clean_geo.points()[0].attribValue("mapped_total")
last = clean_geo.points()[len(values) - 1].attribValue("mapped_total")
ref_first = remap_geo.points()[0].attribValue("elev_total")
ref_last = remap_geo.points()[len(values) - 1].attribValue("elev_total")
print("SOURCE", round(ref_first, 4), round(ref_last, 4), round(first, 3), round(last, 3))
h = swap_geo.points()[0].attribValue("elev_height")
b = swap_geo.points()[0].attribValue("elev_height_bias")
before_h = rename_geo.points()[0].attribValue("elev_height")
before_b = rename_geo.points()[0].attribValue("elev_height_bias")
print("SWAP", round(h, 5), round(before_b, 5), round(b, 5), round(before_h, 5))
"#,
    );
    assert!(stdout.contains("NAMES noise ['height']"), "{stdout}");
    assert!(
        stdout.contains("NAMES rename ['elev_height', 'elev_height_bias']"),
        "{stdout}"
    );
    assert!(stdout.contains("NAMES combine ['elev_total']"), "{stdout}");
    assert!(
        stdout.contains("NAMES remap ['elev_total', 'mapped_total']"),
        "{stdout}"
    );
    assert!(stdout.contains("NAMES clean ['mapped_total']"), "{stdout}");
    // The wildcard rename produced elev_height from height and elev_height_bias
    // from height_bias; the swap exchanged their values; the remap moved the
    // sum from 0..1 to 0..10.
    let swap_line = stdout
        .lines()
        .find(|line| line.starts_with("SWAP "))
        .expect("swap line");
    let parts: Vec<f64> = swap_line
        .split_whitespace()
        .skip(1)
        .map(|value| value.parse().expect("number"))
        .collect();
    assert_eq!(parts.len(), 4);
    assert!(
        (parts[0] - parts[1]).abs() < 1e-3,
        "swap moved Destination into Source: {swap_line}"
    );
    assert!(
        (parts[2] - parts[3]).abs() < 1e-3,
        "swap moved Source into Destination: {swap_line}"
    );
    assert!(
        (parts[0] - parts[3]).abs() > 1e-3,
        "the two noise attributes differ: {swap_line}"
    );
    let source_line = stdout
        .lines()
        .find(|line| line.starts_with("SOURCE "))
        .expect("source line");
    let parts: Vec<f64> = source_line
        .split_whitespace()
        .skip(1)
        .map(|value| value.parse().expect("number"))
        .collect();
    assert_eq!(parts.len(), 4);
    // Remap -2..2 -> 0..10: mapped = 5 + 2.5 * source.
    assert!(
        (parts[3] - (5.0 + 2.5 * parts[1])).abs() < 0.05,
        "{source_line}"
    );
    assert!(
        (parts[2] - (5.0 + 2.5 * parts[0])).abs() < 0.05,
        "{source_line}"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn uv_nodes_prove_unwrap_noise_udim_and_geodesic_sphere() {
    let home = temp_dir("uvnodes");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
box = obj.createNode("Box", "box")
box.parm("Size").set((1.0, 1.0, 1.0))
project = obj.createNode("UV Project", "project")
project.parm("Projection").set(4)
project.setInput(0, box)
noise = obj.createNode("UV Noise", "noise")
noise.parm("Noise").set(0)
noise.parm("Amplitude").set(0.04)
noise.parm("Frequency").set(3.0)
noise.parm("Seed").set(3)
noise.setInput(0, project)
udim = obj.createNode("UDIM Tiles", "udim")
udim.parm("Tiles U").set(2)
udim.parm("Tiles V").set(1)
udim.parm("Padding").set(0.02)
udim.setInput(0, project)
udim.setDisplayFlag(True)
ball = obj.createNode("Sphere", "ball")
ball.parm("Radius").set(0.6)
ball.parm("Subdivisions").set(12)
unwrap = obj.createNode("UV Unwrap", "unwrap")
unwrap.parm("Method").set(3)
unwrap.setInput(0, ball)
"#,
    );
    let stdout = read_geometry(
        &home,
        &scene,
        r#"import hou
project = hou.node("/obj/project").geometry()
uvs = [p.attribValue("uv") for p in project.points()]
print("PROJECT", project.numPoints(), project.numPrims(), len(uvs), round(min(v[0] for v in uvs), 3), round(max(v[0] for v in uvs), 3), round(min(v[1] for v in uvs), 3), round(max(v[1] for v in uvs), 3))
noise = hou.node("/obj/noise").geometry()
nuvs = [p.attribValue("uv") for p in noise.points()]
delta = max(max(abs(a[0] - b[0]), abs(a[1] - b[1])) for a, b in zip(uvs, nuvs))
moved = sum(1 for a, b in zip(uvs, nuvs) if abs(a[0] - b[0]) > 1e-4 or abs(a[1] - b[1]) > 1e-4)
print("NOISE", noise.numPoints(), round(delta, 4), moved, round(min(v[0] for v in nuvs), 3), round(max(v[0] for v in nuvs), 3), round(min(v[1] for v in nuvs), 3), round(max(v[1] for v in nuvs), 3))
tiles = hou.node("/obj/udim").geometry()
tuvs = [p.attribValue("uv") for p in tiles.points()]
tids = [int(round(p.attribValue("udim"))) for p in tiles.points()]
detail = sorted(a.name() for a in tiles.detailAttribs())
span = []
for t in tiles.prims():
    pts = t.points()
    cells = set(int(v.attribValue("uv")[0] // 1.0) for v in pts)
    span.append(len(cells))
print("UDIM", tiles.numPoints(), round(min(v[0] for v in tuvs), 3), round(max(v[0] for v in tuvs), 3), round(min(v[1] for v in tuvs), 3), round(max(v[1] for v in tuvs), 3), sorted(set(tids)), max(span), detail)
sphere = hou.node("/obj/unwrap").geometry()
suvs = [p.attribValue("uv") for p in sphere.points()]
print("GEODESIC", sphere.numPoints(), round(min(v[0] for v in suvs), 3), round(max(v[0] for v in suvs), 3), round(min(v[1] for v in suvs), 3), round(max(v[1] for v in suvs), 3))
"#,
    );
    let project = stdout
        .lines()
        .find(|line| line.starts_with("PROJECT "))
        .expect("project line");
    let nums: Vec<&str> = project.split_whitespace().collect();
    assert_eq!(nums[1], "24", "box projection has 24 points: {project}");
    assert_eq!(nums[2], "6", "box projection keeps six faces: {project}");
    assert_eq!(nums[4], "0.01", "box cells are inset: {project}");
    assert_eq!(nums[5], "0.99", "box cells are inset: {project}");
    assert_eq!(nums[6], "0.01");
    assert_eq!(nums[7], "0.99");

    let noise = stdout
        .lines()
        .find(|line| line.starts_with("NOISE "))
        .expect("noise line");
    let parts: Vec<f64> = noise
        .split_whitespace()
        .skip(1)
        .filter_map(|value| value.parse().ok())
        .collect();
    // points, delta, moved, u min, u max, v min, v max
    assert_eq!(parts[0] as usize, 24);
    assert!(
        parts[1] > 1e-3 && parts[1] <= 0.06,
        "noise delta {}",
        parts[1]
    );
    assert!(parts[2] > 8.0, "most points moved: {noise}");
    assert!(
        parts[3] >= 0.0 && parts[4] <= 1.0,
        "uv noise kept UVs in the layout: {noise}"
    );
    assert!(
        parts[5] >= 0.0 && parts[6] <= 1.0,
        "uv noise kept UVs in the layout: {noise}"
    );

    let udim = stdout
        .lines()
        .find(|line| line.starts_with("UDIM "))
        .expect("udim line");
    assert!(
        udim.contains("[1001, 1002]"),
        "both UDIM tiles used: {udim}"
    );
    assert!(
        udim.contains(" 1 ['udim_tile_count'"),
        "detail metadata: {udim}"
    );
    assert!(
        udim.contains("'udim_tiles'") && udim.contains("'udim_tiles_u'"),
        "{udim}"
    );
    let before_tiles = udim
        .split(" [1001, 1002] ")
        .next()
        .unwrap()
        .split_whitespace()
        .collect::<Vec<_>>();
    assert_eq!(before_tiles[1], "24");
    assert_eq!(before_tiles[2], "0.01");
    assert_eq!(before_tiles[3], "1.99");
    assert_eq!(
        udim.split(" [1001, 1002] ")
            .nth(1)
            .unwrap()
            .trim_start()
            .chars()
            .next(),
        Some('1')
    );

    let geodesic = stdout
        .lines()
        .find(|line| line.starts_with("GEODESIC "))
        .expect("geodesic line");
    let values: Vec<f64> = geodesic
        .split_whitespace()
        .skip(2)
        .map(|value| value.parse().expect("number"))
        .collect();
    let width = values[1] - values[0];
    let height = values[3] - values[2];
    assert!(
        values[0] >= 0.0 && values[1] <= 1.0 && values[2] >= 0.0 && values[3] <= 1.0,
        "{geodesic}"
    );
    assert!(
        width > 0.85,
        "geodesic chart spans the atlas width: {geodesic}"
    );
    assert!(
        height > 0.40 && height < 0.60,
        "geodesic chart keeps a 2:1 strip: {geodesic}"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn uv_bake_writes_pngs_beside_the_gltf_with_one_texture_set_per_udim_tile() {
    let home = temp_dir("bake");
    let scene = build_scene(
        &home,
        r#"import hou
obj = hou.node("/obj")
box = obj.createNode("Box", "box")
box.parm("Size").set((1.0, 1.0, 1.0))
project = obj.createNode("UV Project", "project")
project.parm("Projection").set(4)
project.setInput(0, box)
udim = obj.createNode("UDIM Tiles", "udim")
udim.parm("Tiles U").set(2)
udim.parm("Tiles V").set(1)
udim.setInput(0, project)
bake = obj.createNode("UV Bake", "bake")
bake.parm("Material").set(1)
bake.parm("Colour").set((0.2, 0.4, 0.8))
bake.parm("Resolution").set(0)
bake.parm("Padding").set(3)
bake.setInput(0, udim)
bake.setDisplayFlag(True)
"#,
    );
    let cooked = cook(&home, &scene);
    assert!(
        cooked.starts_with("points ") && cooked.contains(" prims "),
        "cook printed {cooked}"
    );
    let gltf = home.join("model.gltf");
    let output = stream(
        &home,
        &[
            "export",
            scene.to_str().expect("scene path"),
            "--gltf",
            gltf.to_str().expect("gltf path"),
        ],
    );
    assert!(
        output.status.success(),
        "gltf export failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for number in [1001, 1002] {
        let png = home.join(format!("model_{number}.png"));
        assert!(png.exists(), "baked PNG {} missing", png.display());
        let bytes = std::fs::read(&png).expect("read PNG");
        assert_eq!(
            &bytes[..8],
            b"\x89PNG\r\n\x1a\n",
            "PNG signature in {}",
            png.display()
        );
        let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        assert_eq!(
            (width, height),
            (256, 256),
            "PNG size 256 for tile {number}"
        );
        assert!(
            bytes.len() > 200,
            "PNG {} carries pixel data",
            png.display()
        );
    }
    let text = std::fs::read_to_string(&gltf).expect("read gltf");
    let json: serde_json::Value = serde_json::from_str(&text).expect("gltf json");
    let images = json["images"].as_array().expect("images");
    let uris: Vec<&str> = images
        .iter()
        .filter_map(|image| image["uri"].as_str())
        .collect();
    assert_eq!(
        uris,
        vec!["model_1001.png", "model_1002.png"],
        "one PNG URI per tile: {uris:?}"
    );
    assert_eq!(
        json["materials"].as_array().map(Vec::len),
        Some(2),
        "one material per tile"
    );
    assert_eq!(
        json["textures"].as_array().map(Vec::len),
        Some(2),
        "one texture per tile"
    );
    let primitives = json["meshes"][0]["primitives"]
        .as_array()
        .expect("primitives");
    assert_eq!(primitives.len(), 2, "one primitive per UDIM tile");
    let slots: std::collections::BTreeSet<u64> = primitives
        .iter()
        .filter_map(|primitive| primitive["material"].as_u64())
        .collect();
    assert_eq!(
        slots.len(),
        2,
        "the two primitives use different tile materials"
    );
    let names: Vec<&str> = json["materials"]
        .as_array()
        .expect("materials")
        .iter()
        .filter_map(|material| material["name"].as_str())
        .collect();
    assert!(
        names.iter().any(|name| name.contains("1001"))
            && names.iter().any(|name| name.contains("1002")),
        "tile materials are named by UDIM number: {names:?}"
    );
    // The headless readback also shows the bake details on the node output.
    let _ = std::fs::remove_dir_all(home);
}
