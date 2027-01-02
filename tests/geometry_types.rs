//! Round trips, conversion and real renders for curves, volumes and packed
//! primitives.

#![allow(dead_code)]

#[path = "../src/attributes.rs"]
mod attributes;
#[path = "../src/png.rs"]
mod png;

// Stubs for payload types that geometry carries but this test never builds.
mod cloth {
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct Wind;
}
mod fluid {
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct FluidState;
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct FluidSource;
}
mod fracture {
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct FractureInfo;
}
mod heightfield {
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct Heightfield;
}
mod rigid {
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct GlueInfo;
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct GroundPlane;
}
mod vdb {
    use glam::Vec3;
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct VdbTransform {
        pub origin: Vec3,
        pub voxel_size: Vec3,
    }
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct VdbGrid {
        pub transform: VdbTransform,
    }
    pub fn preview_geometry(
        _geometry: &crate::geometry::Geometry,
    ) -> Option<crate::geometry::Geometry> {
        None
    }
}

mod pointcloud {
    #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct PointCloud;
}

#[path = "../src/geodata.rs"]
mod geodata;
#[path = "../src/geometry.rs"]
mod geometry;
#[path = "../src/geometry_types.rs"]
mod geometry_types;
#[path = "../src/nurbs.rs"]
mod nurbs;
#[path = "../src/sop_spline.rs"]
mod sop_spline;

use geometry::Geometry;
use geometry_types::{
    PackedPrim, convert_curves, curve_geometry, gltf_json, iso_surface, pack_geometry,
    rebuild_packed, transform_packed, unpack_geometry, volume_primitive,
};
use glam::{Mat4, Vec3};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn work_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("stream-geometry-types-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_scene(
    dir: &Path,
    name: &str,
    nodes: &[(&str, &str, Value)],
    edges: &[(usize, usize)],
    display: usize,
) -> PathBuf {
    let nodes: Vec<Value> = nodes
        .iter()
        .enumerate()
        .map(|(index, (kind, title, params))| {
            json!({
                "title": title,
                "kind": kind,
                "params": params,
                "pos": [index as f32 * 140.0, 40.0]
            })
        })
        .collect();
    let edges: Vec<Value> = edges
        .iter()
        .map(|(from, to)| json!({"from": from, "to": to, "slot": 0}))
        .collect();
    let scene = json!({
        "app": "stream",
        "version": 3,
        "nodes": nodes,
        "edges": edges,
        "display": display,
        "active_camera": null,
        "playback": {"start": 1.0, "end": 120.0, "fps": 24.0, "frame": 1.0}
    });
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_string_pretty(&scene).unwrap()).unwrap();
    path
}

fn stream(args: &[&str]) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(args)
        .output()
        .expect("run stream");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

fn cook(scene: &Path) -> (usize, usize) {
    let (ok, out, err) = stream(&["cook", scene.to_str().unwrap()]);
    assert!(ok, "cook failed: {err}");
    let parts: Vec<&str> = out.split_whitespace().collect();
    let points = parts
        .iter()
        .position(|part| *part == "points")
        .and_then(|index| parts.get(index + 1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let prims = parts
        .iter()
        .position(|part| *part == "prims")
        .and_then(|index| parts.get(index + 1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    (points, prims)
}

/// Render a real PNG through the CLI shot path and check that geometry is
/// visibly different from the background corner.
fn render_and_check(scene: &Path, dir: &Path, name: &str) -> png::Decoded {
    let out = dir.join(name);
    let (ok, _, err) = stream(&[
        "shot",
        scene.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--size",
        "480x360",
    ]);
    assert!(ok, "shot failed: {err}");
    let bytes = std::fs::read(&out).expect("render output exists");
    let image = png::decode(&bytes).expect("valid PNG render");
    assert_eq!((image.width, image.height), (480, 360));
    let background = &image.rgba[0..4];
    let changed = image
        .rgba
        .chunks_exact(4)
        .filter(|pixel| {
            pixel
                .iter()
                .zip(background.iter())
                .map(|(a, b)| (*a as i32 - *b as i32).abs())
                .sum::<i32>()
                > 24
        })
        .count();
    assert!(
        changed > 600,
        "{name}: render has only {changed} non-background pixels"
    );
    image
}

fn text(value: &str) -> Value {
    json!({"Text": value})
}
fn float(value: f32) -> Value {
    json!({"Float": value})
}
fn int(value: i32) -> Value {
    json!({"Int": value})
}
fn boolean(value: bool) -> Value {
    json!({"Bool": value})
}
fn choice(value: usize) -> Value {
    json!({"Enum": value})
}
fn vec3(value: [f32; 3]) -> Value {
    json!({"Vec3": value})
}

fn tetrahedron() -> Geometry {
    let mut geo = Geometry::new();
    let points = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    ];
    for point in points {
        geo.add_point(point, Vec3::Y, Vec3::ONE, 1.0);
    }
    for (a, b, c) in [(0, 2, 1), (0, 1, 3), (0, 3, 2), (1, 2, 3)] {
        geo.add_tri(a, b, c);
    }
    geo
}

#[test]
fn curve_round_trip_attributes_conversion_and_render() {
    let dir = work_dir("curve");
    let controls = [
        Vec3::new(-2.0, 0.0, 0.0),
        Vec3::new(-1.0, 0.0, 1.4),
        Vec3::new(1.0, 0.0, -1.1),
        Vec3::new(2.0, 0.3, 0.2),
        Vec3::new(1.5, 0.8, 1.2),
    ];
    let curve = curve_geometry("nurbs", &controls, 4, false, 24);
    assert_eq!(curve.curves.len(), 1);
    let payload = &curve.curves[0];
    assert_eq!(payload.kind, "nurbs");
    assert_eq!(payload.handles.len(), controls.len());
    assert!(payload.points.len() > 20);
    assert_eq!(curve.prim_count(), 1);
    assert_eq!(curve.topology.as_ref().unwrap().prims[0].kind, "nurbs");
    assert_eq!(curve.marker_geometry().point_count(), controls.len() * 6);

    // Point and primitive attributes live on the curve.
    let mut attributed = curve.clone();
    attributed
        .attributes
        .floats
        .insert("lift".to_string(), vec![0.25; attributed.point_count()]);
    attributed
        .prim_attributes
        .floats
        .insert("weight".to_string(), vec![0.8]);
    assert_eq!(attributed.prim_storage_count(), 1);
    let json = serde_json::to_string(&attributed).unwrap();
    let back: Geometry = serde_json::from_str(&json).unwrap();
    assert_eq!(back.curves, attributed.curves);
    assert_eq!(back.positions, attributed.positions);
    assert_eq!(back.attributes.floats["lift"].len(), back.point_count());
    assert_eq!(back.prim_attributes.floats["weight"], vec![0.8]);

    // Convert turns the sampled curve into polygons and keeps point attributes.
    let polygons = convert_curves(&back, true);
    assert!(polygons.curves.is_empty());
    assert!(polygons.tri_count() > 0);
    assert_eq!(polygons.topology.as_ref().unwrap().prims[0].kind, "polygon");
    assert!(polygons.attributes.floats["lift"].len() == polygons.point_count());

    // Carve takes the curve path and returns a polyline span.
    let carved = geometry::carve(&back, 0.25, 0.75);
    assert!(carved.point_count() >= 2);
    assert!(!carved.curves.is_empty() || carved.prim_count() == 1);
    assert_eq!(carved.topology.as_ref().unwrap().prims[0].kind, "polyline");

    // Bezier curves sample real curve points too.
    let bezier = curve_geometry("bezier", &controls, 4, false, 24);
    assert_eq!(bezier.curves[0].kind, "bezier");
    assert!(bezier.curves[0].points.len() > 20);
    let bezier_json = serde_json::to_string(&bezier).unwrap();
    let bezier_back: Geometry = serde_json::from_str(&bezier_json).unwrap();
    assert_eq!(bezier_back.curves[0].kind, "bezier");

    let scene = write_scene(
        &dir,
        "curve.json",
        &[(
            "Curve",
            "curve1",
            json!([
                text("-2, 0, 0; -1, 0, 1.4; 0, 0.2, -1.2; 1, 0.4, 1.2; 2, 0, 0"),
                boolean(false),
                choice(0),
                int(4),
                int(32)
            ]),
        )],
        &[],
        0,
    );
    let (points, prims) = cook(&scene);
    assert!(points > 20, "curve points {points}");
    assert_eq!(prims, 1);
    let curve_png = render_and_check(&scene, &dir, "curve.png");

    let convert_scene = write_scene(
        &dir,
        "curve_convert.json",
        &[
            (
                "Curve",
                "curve1",
                json!([
                    text("-2, 0, 0; -1, 0, 1.4; 0, 0.2, -1.2; 1, 0.4, 1.2; 2, 0, 0"),
                    boolean(false),
                    choice(1),
                    int(4),
                    int(32)
                ]),
            ),
            ("Convert", "convert1", json!([choice(0)])),
        ],
        &[(0, 1)],
        1,
    );
    let (poly_points, poly_prims) = cook(&convert_scene);
    assert!(poly_points >= 3);
    assert!(poly_prims >= 1);
    let convert_png = render_and_check(&convert_scene, &dir, "curve_convert.png");
    assert_ne!(curve_png.rgba, convert_png.rgba);
    assert_eq!(
        std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().and_then(|e| e.to_str()) == Some("png"))
            .count(),
        2
    );
}

#[test]
fn volume_round_trip_sampling_isosurface_and_render() {
    let dir = work_dir("volume");
    let volume = volume_primitive("Sphere", Vec3::ONE, 0.65, 12, 0.0, "density", "Slice");
    assert_eq!(volume.volumes.len(), 1);
    let field = &volume.volumes[0];
    assert_eq!(field.name, "density");
    assert_eq!(field.resolution, [12, 12, 12]);
    assert_eq!(field.values.len(), 13 * 13 * 13);
    assert_eq!(volume.prim_count(), 1);
    assert_eq!(volume.topology.as_ref().unwrap().prims[0].kind, "volume");
    let center = volume.volumes[0].sample(Vec3::ZERO);
    let corner = volume.volumes[0].sample(Vec3::splat(0.6));
    assert!(center > 0.9, "center density {center}");
    assert!(corner < 0.1, "corner density {corner}");
    let proxy = volume.display_proxy().expect("volume preview");
    assert!(proxy.tri_count() > 0);

    let json = serde_json::to_string(&volume).unwrap();
    let back: Geometry = serde_json::from_str(&json).unwrap();
    assert_eq!(back.volumes, volume.volumes);
    assert_eq!(back.volumes[0].sample(Vec3::ZERO), center);

    // IsoSurface/Convert Volume polygons the dense grid back to a mesh.
    let mesh = iso_surface(&back, "density", 0.5);
    assert!(mesh.tri_count() > 50, "iso triangles {}", mesh.tri_count());
    assert!(mesh.volumes.is_empty());
    let bounds = mesh.bounds();
    assert!(bounds.radius() > 0.2 && bounds.radius() < 1.0);
    // The mesh is ordinary polygon geometry that serializes on its own.
    let mesh_json = serde_json::to_string(&mesh).unwrap();
    let mesh_back: Geometry = serde_json::from_str(&mesh_json).unwrap();
    assert_eq!(mesh_back.indices, mesh.indices);

    let box_volume = volume_primitive("Box", Vec3::new(1.4, 1.0, 1.0), 0.5, 10, 0.0, "heat", "Box");
    assert_eq!(box_volume.volumes[0].shape, "Box");
    assert_eq!(box_volume.volumes[0].name, "heat");
    assert_eq!(box_volume.volumes[0].display, "Box");
    let box_back: Geometry =
        serde_json::from_str(&serde_json::to_string(&box_volume).unwrap()).unwrap();
    assert!(box_back.display_proxy().unwrap().tri_count() > 0);
    let box_mesh = iso_surface(&box_back, "heat", 0.5);
    assert!(box_mesh.tri_count() > 20);
    let rotated = box_volume.transformed(Mat4::from_rotation_y(0.7), Vec3::ONE);
    assert_eq!(rotated.volumes.len(), 1);

    let sphere_scene = write_scene(
        &dir,
        "volume_sphere.json",
        &[(
            "Volume",
            "volume1",
            json!([
                int(14),
                float(0.65),
                float(0.2),
                choice(1),
                vec3([1.4, 1.4, 1.4]),
                text("density"),
                float(0.0),
                choice(0)
            ]),
        )],
        &[],
        0,
    );
    let (points, prims) = cook(&sphere_scene);
    assert!(points >= 8);
    assert_eq!(prims, 1);
    let volume_png = render_and_check(&sphere_scene, &dir, "volume.png");

    let box_scene = write_scene(
        &dir,
        "volume_iso.json",
        &[
            (
                "Volume",
                "volume1",
                json!([
                    int(10),
                    float(0.5),
                    float(0.2),
                    choice(0),
                    vec3([1.4, 1.2, 1.0]),
                    text("heat"),
                    float(0.0),
                    choice(1)
                ]),
            ),
            ("IsoSurface", "iso1", json!([text("heat"), float(0.5)])),
        ],
        &[(0, 1)],
        1,
    );
    let (iso_points, iso_prims) = cook(&box_scene);
    assert!(iso_points > 50, "iso points {iso_points}");
    assert!(iso_prims > 20, "iso prims {iso_prims}");
    let iso_png = render_and_check(&box_scene, &dir, "volume_iso.png");
    assert_ne!(volume_png.rgba, iso_png.rgba);
}

#[test]
fn packed_round_trip_transform_unpack_gltf_instancing_and_render() {
    let dir = work_dir("packed");
    let source = tetrahedron();
    let packed = pack_geometry(
        &source,
        "inst",
        Vec3::new(0.5, 0.0, 0.0),
        Vec3::new(0.0, 35.0, 0.0),
        Vec3::splat(0.9),
    );
    assert_eq!(packed.packed.len(), 1);
    assert_eq!(packed.prim_count(), 1);
    let top = packed.topology.as_ref().unwrap();
    assert_eq!(top.prims.len(), 1);
    assert_eq!(top.prims[0].kind, "packed");
    assert_eq!(top.prims[0].triangles.len(), 4);
    assert_eq!(packed.tri_count(), 4);

    let json = serde_json::to_string(&packed).unwrap();
    let back: Geometry = serde_json::from_str(&json).unwrap();
    assert_eq!(back.packed.len(), 1);
    assert_eq!(back.packed[0].name, "inst");
    assert_eq!(back.packed[0].transform, packed.packed[0].transform);
    assert_eq!(back.packed[0].source.indices, source.indices);
    assert_eq!(back.positions, packed.positions);

    // Editing the packed primitive transform moves its cooked points.
    let moved = transform_packed(
        &back,
        0,
        Vec3::new(-1.0, 0.5, 0.0),
        Vec3::new(20.0, 10.0, 0.0),
        Vec3::splat(0.5),
    );
    assert_eq!(moved.packed[0].name, "inst");
    assert_ne!(moved.packed[0].transform, back.packed[0].transform);
    assert_ne!(moved.positions, back.positions);
    assert_eq!(moved.prim_count(), 1);

    // Unpack returns ordinary polygon geometry.
    let unpacked = unpack_geometry(&moved);
    assert!(unpacked.packed.is_empty());
    assert_eq!(unpacked.point_count(), source.point_count());
    assert_eq!(unpacked.tri_count(), source.tri_count());
    assert_eq!(unpacked.topology.as_ref().unwrap().prims.len(), 4);

    // Two packed prims sharing one source export as instanced glTF nodes.
    let mut second = packed.packed[0].clone();
    second.name = "inst_b".to_string();
    second.transform = Mat4::from_translation(Vec3::new(-1.0, 0.0, 0.0));
    let instanced = rebuild_packed(vec![packed.packed[0].clone(), second]);
    assert_eq!(instanced.prim_count(), 2);
    let gltf: Value = serde_json::from_str(&gltf_json(&instanced).unwrap()).unwrap();
    assert_eq!(gltf["asset"]["version"], "2.0");
    assert_eq!(gltf["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(gltf["meshes"].as_array().unwrap().len(), 1);
    assert_eq!(gltf["nodes"][0]["mesh"], gltf["nodes"][1]["mesh"]);
    assert_eq!(gltf["nodes"][0]["name"], "inst");
    assert_eq!(gltf["nodes"][1]["name"], "inst_b");
    assert!(gltf["nodes"][0]["matrix"].is_array());
    assert!(
        gltf["buffers"][0]["uri"]
            .as_str()
            .unwrap()
            .starts_with("data:application/octet-stream;base64,")
    );

    let scene = write_scene(
        &dir,
        "packed.json",
        &[
            ("Box", "box1", json!([vec3([1.2, 1.2, 1.2]), int(1)])),
            (
                "Pack",
                "pack1",
                json!([
                    text("inst"),
                    vec3([0.3, 0.0, 0.0]),
                    vec3([0.0, 35.0, 0.0]),
                    vec3([1.0, 1.0, 1.0]),
                    int(2)
                ]),
            ),
            (
                "PackedTransform",
                "xform1",
                json!([
                    int(0),
                    vec3([0.0, 0.25, 0.0]),
                    vec3([20.0, 45.0, 15.0]),
                    vec3([0.75, 0.75, 0.75])
                ]),
            ),
        ],
        &[(0, 1), (1, 2)],
        2,
    );
    let (points, prims) = cook(&scene);
    assert!(points >= 8);
    assert_eq!(prims, 2);
    let packed_png = render_and_check(&scene, &dir, "packed.png");

    let gltf_path = dir.join("packed.gltf");
    let (ok, _, err) = stream(&[
        "export",
        scene.to_str().unwrap(),
        "--gltf",
        gltf_path.to_str().unwrap(),
    ]);
    assert!(ok, "glTF export failed: {err}");
    let exported: Value =
        serde_json::from_str(&std::fs::read_to_string(&gltf_path).unwrap()).unwrap();
    assert_eq!(exported["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(exported["meshes"].as_array().unwrap().len(), 1);
    assert_eq!(exported["nodes"][0]["name"], "inst_0");
    assert!(exported["nodes"][0]["mesh"].is_number());
    assert_eq!(exported["nodes"][0]["mesh"], exported["nodes"][1]["mesh"]);

    let unpack_scene = write_scene(
        &dir,
        "unpack.json",
        &[
            ("Box", "box1", json!([vec3([1.2, 1.2, 1.2]), int(1)])),
            (
                "Pack",
                "pack1",
                json!([
                    text("inst"),
                    vec3([0.2, 0.0, 0.0]),
                    vec3([0.0, 20.0, 0.0]),
                    vec3([0.8, 0.8, 0.8]),
                    int(1)
                ]),
            ),
            ("Unpack", "unpack1", json!([])),
        ],
        &[(0, 1), (1, 2)],
        2,
    );
    let (unpacked_points, unpacked_prims) = cook(&unpack_scene);
    assert_eq!(unpacked_points, 24);
    assert_eq!(unpacked_prims, 6);
    let _ = packed_png;
}

#[test]
fn scene_json_saves_and_mcp_reaches_the_new_types() {
    let dir = work_dir("mcp");
    let scene = write_scene(
        &dir,
        "scene.json",
        &[
            (
                "Curve",
                "curve1",
                json!([
                    text("-1.5, 0, 0; -0.5, 0, 1.0; 0.5, 0, -1.0; 1.5, 0, 0.3"),
                    boolean(false),
                    choice(0),
                    int(4),
                    int(24)
                ]),
            ),
            ("Convert", "convert1", json!([choice(0)])),
        ],
        &[(0, 1)],
        1,
    );
    // Save through the CLI parm path, reload and cook the modified scene.
    let (ok, _, err) = stream(&[
        "parm",
        scene.to_str().unwrap(),
        "--node",
        "convert1",
        "--set",
        "Output=1",
        "--save",
    ]);
    assert!(ok, "parm save failed: {err}");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&scene).unwrap()).unwrap();
    assert_eq!(saved["version"], 3);
    let saved_params = saved["nodes"][1]["params"].as_array().unwrap();
    assert_eq!(saved_params[0], json!({"Enum": 1}));
    let (poly_points, poly_prims) = cook(&scene);
    assert!(poly_points > 10);
    assert_eq!(poly_prims, 1);

    // Re-open a fresh scene for MCP: add every new node kind, set parameters,
    // cook, export glTF and render a shot.
    let blank = dir.join("blank.json");
    std::fs::write(
        &blank,
        r#"{"app":"stream","version":3,"nodes":[],"edges":[],"display":null,"active_camera":null,"playback":{"start":1.0,"end":120.0,"fps":24.0,"frame":1.0}}"#,
    )
    .unwrap();
    let scene_path = write_scene(
        &dir,
        "mcp_scene.json",
        &[
            ("Box", "box1", json!([vec3([1.0, 1.0, 1.0]), int(1)])),
            (
                "Pack",
                "pack1",
                json!([
                    text("inst"),
                    vec3([0.0, 0.0, 0.0]),
                    vec3([0.0, 0.0, 0.0]),
                    vec3([1.0, 1.0, 1.0])
                ]),
            ),
        ],
        &[(0, 1)],
        1,
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("--mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn mcp");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut send = |request: String| {
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
    };
    let mut recv = || {
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        line
    };
    let call = |id: u32, name: &str, args: Value| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {"name": name, "arguments": args}
        })
        .to_string()
    };

    send(
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}
        })
        .to_string(),
    );
    assert!(recv().contains("\"result\""));
    send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string());

    let escape = |path: &Path| path.display().to_string().replace('\\', "\\\\");
    send(call(2, "stream_open", json!({"path": escape(&blank)})));
    assert!(!recv().contains("\"isError\":true"));
    let mut id = 3;
    for kind in [
        "Curve",
        "Convert Curves",
        "Volume",
        "Volume IsoSurface",
        "Pack Geometry",
        "Unpack Geometry",
        "Packed Transform",
    ] {
        send(call(
            id,
            "stream_add_node",
            json!({"kind": kind, "title": format!("mcp_{}", kind.replace(' ', "_"))}),
        ));
        let response = recv();
        assert!(
            response.contains("added node") && !response.contains("\"isError\":true"),
            "MCP add_node {kind} failed: {response}"
        );
        id += 1;
    }
    send(call(
        id,
        "stream_set_parm",
        json!({"node": "mcp_Volume", "name": "Source", "value": "1"}),
    ));
    id += 1;
    let response = recv();
    assert!(response.contains("set") && !response.contains("\"isError\":true"));
    send(call(id, "stream_list_node_types", json!({})));
    let listed = recv();
    for label in [
        "Convert Curves",
        "Volume IsoSurface",
        "Pack Geometry",
        "Unpack Geometry",
        "Packed Transform",
    ] {
        assert!(listed.contains(label), "tools/list missing {label}");
    }
    id += 1;
    send(call(
        id,
        "stream_open",
        json!({"path": escape(&scene_path)}),
    ));
    assert!(!recv().contains("\"isError\":true"));
    id += 1;
    send(call(
        id,
        "stream_set_parm",
        json!({"node": "pack1", "name": "Translate", "value": "0.2, 0.1, 0"}),
    ));
    let response = recv();
    assert!(
        response.contains("set") && !response.contains("\"isError\":true"),
        "MCP set Vec3 failed: {response}"
    );
    id += 1;
    send(call(id, "stream_cook", json!({})));
    let cooked = recv();
    assert!(
        cooked.contains("points 24") && cooked.contains("prims 1"),
        "{cooked}"
    );
    id += 1;
    let gltf_path = dir.join("mcp.gltf");
    send(call(
        id,
        "stream_export",
        json!({"format": "gltf", "path": escape(&gltf_path)}),
    ));
    let exported = recv();
    assert!(exported.contains("wrote") && !exported.contains("\"isError\":true"));
    let gltf: Value = serde_json::from_str(&std::fs::read_to_string(&gltf_path).unwrap()).unwrap();
    assert_eq!(gltf["nodes"].as_array().unwrap().len(), 1);
    id += 1;
    let shot_path = dir.join("mcp.png");
    send(call(
        id,
        "stream_shot",
        json!({"path": escape(&shot_path), "width": 320, "height": 240}),
    ));
    let shot = recv();
    assert!(
        (shot.contains("rendered") || shot.contains("wrote")) && !shot.contains("\"isError\":true"),
        "{shot}"
    );
    let bytes = std::fs::read(&shot_path).unwrap();
    assert!(png::decode(&bytes).is_ok());
    let _ = child.kill();
}
