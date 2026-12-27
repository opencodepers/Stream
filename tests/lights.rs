//! Proof tests for light types and light linking: rectangle and disk area
//! lights with width/height, spot cone angle with penumbra and falloff,
//! intensity units (intensity, Watts, Lumens), per-light Include/Exclude node
//! linking in the renderer, legacy scene defaults, and the CLI/MCP linkers.

use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-lights-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos())
    ));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("create temp home");
    home
}

fn run_stream(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .output()
        .expect("run stream")
}

fn run_ok(home: &Path, args: &[&str]) -> String {
    let output = run_stream(home, args);
    assert!(
        output.status.success(),
        "stream {args:?} failed\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn write_scene(
    dir: &Path,
    name: &str,
    nodes: Vec<Value>,
    edges: Vec<Value>,
    display: usize,
    camera: Option<usize>,
) -> PathBuf {
    let scene = json!({
        "app": "stream", "version": 3, "nodes": nodes, "edges": edges,
        "display": display, "active_camera": camera,
        "playback": {"start": 1.0, "end": 24.0, "fps": 24.0, "frame": 1.0}
    });
    let path = dir.join(name);
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&scene).expect("scene json"),
    )
    .expect("write scene");
    path
}

#[allow(clippy::too_many_arguments)]
fn light_params(
    kind: usize,
    intensity: f32,
    position: [f32; 3],
    target: [f32; 3],
    cone: f32,
    width: f32,
    height: f32,
    units: usize,
    shape: usize,
    penumbra: f32,
    falloff: f32,
    include: &str,
    exclude: &str,
) -> Vec<Value> {
    vec![
        json!({"Enum": kind}),
        json!({"Color": [1.0, 0.94, 0.82]}),
        json!({"Float": intensity}),
        json!({"Vec3": position}),
        json!({"Vec3": target}),
        json!({"Float": cone}),
        json!({"Float": width}),
        json!({"Float": height}),
        json!({"Enum": 0}),
        json!({"Text": ""}),
        json!({"Enum": 0}),
        json!({"Text": ""}),
        json!({"Enum": units}),
        json!({"Enum": shape}),
        json!({"Float": penumbra}),
        json!({"Float": falloff}),
        json!({"Text": include}),
        json!({"Text": exclude}),
    ]
}

fn camera_node() -> Value {
    json!({
        "title": "camera", "kind": "Camera",
        "params": [
            {"Vec3": [0.0, 5.0, 10.0]}, {"Vec3": [0.0, 0.0, 0.0]},
            {"Float": 50.0}, {"Float": 36.0}, {"Bool": true}
        ],
        "pos": [0.0, 180.0]
    })
}

/// A lit floor grid, one light and a camera looking at the origin.
fn floor_scene(dir: &Path, name: &str, light: Value) -> PathBuf {
    let nodes = vec![
        json!({
            "title": "floor", "kind": "Grid",
            "params": [{"Vec3": [24.0, 0.0, 24.0]}, {"Int": 48}], "pos": [0.0, 0.0]
        }),
        json!({
            "title": "floor_color", "kind": "Color",
            "params": [{"Color": [0.23, 0.25, 0.29]}, {"Color": [0.23, 0.25, 0.29]}, {"Enum": 1}, {"Enum": 1}],
            "pos": [120.0, 0.0]
        }),
        light,
        camera_node(),
    ];
    let edges = vec![json!({"from": 0, "to": 1, "slot": 0})];
    write_scene(dir, name, nodes, edges, 1, Some(3))
}

fn floor_light(params: Vec<Value>) -> Value {
    json!({
        "title": "key", "kind": "Light", "params": params, "pos": [180.0, 0.0]
    })
}

fn load_pixels(path: &Path) -> (usize, usize, Vec<u8>) {
    let bytes =
        std::fs::read(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let image = image::load_from_memory(&bytes)
        .expect("decode png")
        .to_rgba8();
    (
        image.width() as usize,
        image.height() as usize,
        image.into_raw(),
    )
}

fn luma(pixels: &[u8], width: usize, x: usize, y: usize) -> f32 {
    let index = (y * width + x) * 4;
    0.2126 * pixels[index] as f32
        + 0.7152 * pixels[index + 1] as f32
        + 0.0722 * pixels[index + 2] as f32
}

/// Mean luma in an image-fraction rectangle.
fn region_luma(
    pixels: &[u8],
    width: usize,
    height: usize,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
) -> f32 {
    let left = (x0 * width as f32).round() as usize;
    let right = ((x1 * width as f32).round() as usize).min(width);
    let top = (y0 * height as f32).round() as usize;
    let bottom = ((y1 * height as f32).round() as usize).min(height);
    let mut sum = 0.0;
    let mut count = 0usize;
    for y in top..bottom {
        for x in left..right {
            sum += luma(pixels, width, x, y);
            count += 1;
        }
    }
    sum / count.max(1) as f32
}

fn whole_luma(pixels: &[u8], width: usize, height: usize) -> f32 {
    region_luma(pixels, width, height, 0.0, 1.0, 0.0, 1.0)
}

fn differing_pixels(first: &[u8], second: &[u8]) -> usize {
    first
        .chunks_exact(4)
        .zip(second.chunks_exact(4))
        .filter(|(a, b)| {
            (a[0] as i32 - b[0] as i32).abs()
                + (a[1] as i32 - b[1] as i32).abs()
                + (a[2] as i32 - b[2] as i32).abs()
                > 12
        })
        .count()
}

fn render_png(home: &Path, scene: &Path, name: &str, extra: &[&str]) -> PathBuf {
    let out = home.join(name);
    let mut args = vec![
        "render",
        scene.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--width",
        "240",
        "--height",
        "135",
        "--samples",
        "4",
    ];
    args.extend_from_slice(extra);
    run_ok(home, &args);
    out
}

#[test]
fn area_light_shape_and_size_change_shading() {
    let dir = temp_home("area");
    let area = |name: &str, width: f32, height: f32, shape: usize| {
        floor_scene(
            &dir,
            name,
            floor_light(light_params(
                3,
                5.0,
                [1.2, 2.4, 1.6],
                [0.0, 0.0, 0.0],
                45.0,
                width,
                height,
                0,
                shape,
                0.0,
                1.0,
                "",
                "",
            )),
        )
    };
    let wide = render_png(&dir, &area("wide.json", 4.0, 1.0, 0), "wide.png", &[]);
    let narrow = render_png(&dir, &area("narrow.json", 0.3, 1.0, 0), "narrow.png", &[]);
    let tall = render_png(&dir, &area("tall.json", 1.0, 4.0, 0), "tall.png", &[]);
    let (width, height, wide_px) = load_pixels(&wide);
    let (_, _, narrow_px) = load_pixels(&narrow);
    let (_, _, tall_px) = load_pixels(&tall);
    let shadow = |name: &str, shape: usize| {
        let nodes = vec![
            json!({
                "title": "floor", "kind": "Grid",
                "params": [{"Vec3": [24.0, 0.0, 24.0]}, {"Int": 48}], "pos": [0.0, 0.0]
            }),
            json!({
                "title": "floor_color", "kind": "Color",
                "params": [{"Color": [0.23, 0.25, 0.29]}, {"Color": [0.23, 0.25, 0.29]}, {"Enum": 1}, {"Enum": 1}],
                "pos": [120.0, 0.0]
            }),
            json!({
                "title": "merge", "kind": "Merge",
                "params": [{"Int": 2}], "pos": [240.0, 0.0]
            }),
            json!({
                "title": "blocker_move", "kind": "Transform",
                "params": [{"Vec3": [0.0, 1.7, 0.0]}], "pos": [60.0, 160.0]
            }),
            json!({
                "title": "blocker", "kind": "Sphere",
                "params": [{"Float": 0.55}, {"Int": 32}], "pos": [0.0, 160.0]
            }),
            json!({
                "title": "blocker_color", "kind": "Color",
                "params": [{"Color": [0.4, 0.42, 0.46]}, {"Color": [0.4, 0.42, 0.46]}, {"Enum": 1}, {"Enum": 1}],
                "pos": [120.0, 160.0]
            }),
            floor_light(light_params(
                3,
                1.2,
                [0.0, 3.4, 0.3],
                [0.0, 0.0, 0.0],
                45.0,
                1.0,
                1.0,
                0,
                shape,
                0.0,
                1.0,
                "",
                "",
            )),
            camera_node(),
        ];
        let edges = vec![
            json!({"from": 0, "to": 1, "slot": 0}),
            json!({"from": 1, "to": 2, "slot": 0}),
            json!({"from": 4, "to": 3, "slot": 0}),
            json!({"from": 3, "to": 5, "slot": 0}),
            json!({"from": 5, "to": 2, "slot": 1}),
        ];
        let scene = write_scene(&dir, name, nodes, edges, 2, Some(7));
        let out = render_png(&dir, &scene, &format!("{name}.png"), &[]);
        load_pixels(&out).2
    };
    let rect_shadow = shadow("rect-shadow", 0);
    let disk_shadow = shadow("disk-shadow", 1);
    assert!(
        differing_pixels(&rect_shadow, &disk_shadow) > 10,
        "rect and disk area shapes must cast different soft shadows"
    );
    assert!(
        whole_luma(&wide_px, width, height) > 12.0,
        "the area light must light the floor"
    );
    assert!(
        differing_pixels(&wide_px, &narrow_px) > 80,
        "area width must change the lit result"
    );
    assert!(
        differing_pixels(&wide_px, &tall_px) > 80,
        "area height must change the lit result"
    );
}

#[test]
fn spot_cone_penumbra_and_falloff_shape_the_beam() {
    let dir = temp_home("spot");
    let spot = |name: &str, cone: f32, penumbra: f32, falloff: f32| {
        floor_scene(
            &dir,
            name,
            floor_light(light_params(
                1,
                18.0,
                [0.0, 3.2, 0.6],
                [0.0, 0.0, 0.0],
                cone,
                1.5,
                1.0,
                0,
                0,
                penumbra,
                falloff,
                "",
                "",
            )),
        )
    };
    let narrow = render_png(
        &dir,
        &spot("narrow.json", 22.0, 0.0, 1.0),
        "narrow.png",
        &[],
    );
    let wide = render_png(&dir, &spot("wide.json", 65.0, 0.0, 1.0), "wide.png", &[]);
    let hard = render_png(&dir, &spot("hard.json", 40.0, 0.0, 1.0), "hard.png", &[]);
    let soft = render_png(&dir, &spot("soft.json", 40.0, 0.85, 1.0), "soft.png", &[]);
    let fall = render_png(&dir, &spot("fall.json", 40.0, 0.5, 4.0), "fall.png", &[]);
    let fall_one = render_png(&dir, &spot("fall1.json", 40.0, 0.5, 1.0), "fall1.png", &[]);
    let (width, height, narrow_px) = load_pixels(&narrow);
    let (_, _, wide_px) = load_pixels(&wide);
    let (_, _, hard_px) = load_pixels(&hard);
    let (_, _, soft_px) = load_pixels(&soft);
    let (_, _, fall_px) = load_pixels(&fall);
    let (_, _, fall_one_px) = load_pixels(&fall_one);

    let warmer = |first: &[u8], second: &[u8]| -> usize {
        first
            .chunks_exact(4)
            .zip(second.chunks_exact(4))
            .enumerate()
            .filter(|(_, (a, b))| {
                a[0] as i32 + a[1] as i32 + a[2] as i32 - (b[0] as i32 + b[1] as i32 + b[2] as i32)
                    > 20
            })
            .count()
    };
    assert!(
        warmer(&wide_px, &narrow_px) > 200,
        "a wider spot cone must light more of the floor"
    );

    // Transition width along the centre row: soft penumbra spreads the beam
    // edge across more midtone pixels than the hard legacy edge.
    let midtones = |pixels: &[u8]| -> usize {
        let y = height / 2;
        let row: Vec<f32> = (0..width).map(|x| luma(pixels, width, x, y)).collect();
        let low = row.iter().copied().fold(f32::INFINITY, f32::min);
        let peak = row.iter().copied().fold(0.0f32, f32::max);
        let span = (peak - low).max(0.001);
        row.iter()
            .filter(|value| **value > low + span * 0.2 && **value < low + span * 0.8)
            .count()
    };
    let hard_width = midtones(&hard_px);
    let soft_width = midtones(&soft_px);
    assert!(
        (soft_width as f32) > hard_width.max(2) as f32 * 1.25,
        "penumbra must widen the spot edge: soft {soft_width} vs hard {hard_width}"
    );
    assert!(
        differing_pixels(&hard_px, &soft_px) > 150,
        "penumbra must change the spot edge"
    );

    // Falloff darkens the cone rim without moving the hot centre much.
    let center_a = region_luma(&fall_one_px, width, height, 0.42, 0.58, 0.42, 0.58);
    let center_b = region_luma(&fall_px, width, height, 0.42, 0.58, 0.42, 0.58);
    assert!(
        (center_a - center_b).abs() < 12.0,
        "falloff must leave the cone centre nearly unchanged: {center_a:.1} vs {center_b:.1}"
    );
    assert!(
        whole_luma(&fall_one_px, width, height) > whole_luma(&fall_px, width, height) * 1.02,
        "higher falloff must darken the beam rim"
    );
}

#[test]
fn intensity_units_convert_watts_and_lumens() {
    let dir = temp_home("units");
    let scene = |name: &str, units: usize, intensity: f32| {
        floor_scene(
            &dir,
            name,
            floor_light(light_params(
                2,
                intensity,
                [0.0, 2.5, 0.0],
                [0.0, 0.0, 0.0],
                45.0,
                1.5,
                1.0,
                units,
                0,
                0.0,
                1.0,
                "",
                "",
            )),
        )
    };
    let plain = render_png(&dir, &scene("plain.json", 0, 0.2), "plain.png", &[]);
    let watts = render_png(&dir, &scene("watts.json", 1, 0.2), "watts.png", &[]);
    let watts_one = render_png(&dir, &scene("w1.json", 1, 1.0), "w1.png", &[]);
    let lumens = render_png(&dir, &scene("lumens.json", 2, 683.0), "lumens.png", &[]);
    let (width, height, plain_px) = load_pixels(&plain);
    let (_, _, watts_px) = load_pixels(&watts);
    let (_, _, watts_one_px) = load_pixels(&watts_one);
    let (_, _, lumens_px) = load_pixels(&lumens);
    let plain_mean = whole_luma(&plain_px, width, height);
    let watts_mean = whole_luma(&watts_px, width, height);
    assert!(
        watts_mean > plain_mean * 1.4,
        "Watts at the same number must be brighter than unitless intensity: {watts_mean:.1} vs {plain_mean:.1}"
    );
    assert_eq!(watts_one_px, lumens_px, "683 Lumens must match 1 Watt");
}

/// Two balls left and right, a merge, one scene light and a camera.
fn linking_scene(dir: &Path, name: &str, lights: Vec<Value>) -> PathBuf {
    let mut nodes = vec![
        json!({
            "title": "ball_left", "kind": "Sphere",
            "params": [{"Float": 0.6}, {"Int": 32}], "pos": [0.0, 0.0]
        }),
        json!({
            "title": "shift_left", "kind": "Transform",
            "params": [{"Vec3": [-1.3, 0.0, 0.0]}], "pos": [120.0, 0.0]
        }),
        json!({
            "title": "ball_right", "kind": "Sphere",
            "params": [{"Float": 0.6}, {"Int": 32}], "pos": [0.0, 80.0]
        }),
        json!({
            "title": "shift_right", "kind": "Transform",
            "params": [{"Vec3": [1.3, 0.0, 0.0]}], "pos": [120.0, 80.0]
        }),
        json!({
            "title": "merge", "kind": "Merge",
            "params": [{"Int": 2}], "pos": [240.0, 0.0]
        }),
        json!({
            "title": "ball_color", "kind": "Color",
            "params": [{"Color": [0.25, 0.27, 0.31]}, {"Color": [0.25, 0.27, 0.31]}, {"Enum": 1}, {"Enum": 1}],
            "pos": [340.0, 0.0]
        }),
    ];
    let mut edges = vec![
        json!({"from": 0, "to": 1, "slot": 0}),
        json!({"from": 1, "to": 4, "slot": 0}),
        json!({"from": 2, "to": 3, "slot": 0}),
        json!({"from": 3, "to": 4, "slot": 1}),
        json!({"from": 4, "to": 5, "slot": 0}),
    ];
    let light_start = nodes.len();
    for light in lights {
        nodes.push(light);
    }
    let camera_index = nodes.len();
    nodes.push(json!({
        "title": "camera", "kind": "Camera",
        "params": [
            {"Vec3": [0.0, 0.0, 6.0]}, {"Vec3": [0.0, 0.0, 0.0]},
            {"Float": 50.0}, {"Float": 36.0}, {"Bool": true}
        ],
        "pos": [0.0, 180.0]
    }));
    let _ = light_start;
    edges.push(json!({"from": 5, "to": camera_index, "slot": 0}));
    write_scene(dir, name, nodes, edges, 5, Some(camera_index))
}

fn key_light(include: &str, exclude: &str) -> Value {
    json!({
        "title": "key", "kind": "Light",
        "params": light_params(
            0, 10.0, [0.0, 2.0, 2.5], [0.0, 0.0, 0.0], 45.0, 1.5, 1.0, 0, 0, 0.0,
            1.0, include, exclude
        ),
        "pos": [180.0, 0.0]
    })
}

fn left_right(pixels: &[u8], width: usize, height: usize) -> (f32, f32) {
    (
        region_luma(pixels, width, height, 0.13, 0.27, 0.42, 0.58),
        region_luma(pixels, width, height, 0.73, 0.87, 0.42, 0.58),
    )
}

#[test]
fn light_linking_include_exclude_reaches_renderer() {
    let dir = temp_home("link");
    let render =
        |name: &str, include: &str, exclude: &str, extra: &[&str]| -> (usize, usize, Vec<u8>) {
            let scene = linking_scene(
                &dir,
                &format!("{name}.json"),
                vec![key_light(include, exclude)],
            );
            let out = render_png(&dir, &scene, &format!("{name}.png"), extra);
            load_pixels(&out)
        };
    let (w, h, all) = render("all", "", "", &[]);
    let (left_all, right_all) = left_right(&all, w, h);
    assert!(
        left_all > 30.0 && right_all > 30.0,
        "both balls must be lit with no link: {left_all:.1}, {right_all:.1}"
    );

    let (_, _, only_left) = render("left", "ball_left", "", &[]);
    let (left_only, right_only) = left_right(&only_left, w, h);
    assert!(
        left_only > right_only * 1.4,
        "Include ball_left must light only the left ball: {left_only:.1} vs {right_only:.1}"
    );

    let (_, _, not_left) = render("exclude", "*", "ball_right", &[]);
    let (left_ex, right_ex) = left_right(&not_left, w, h);
    assert!(
        left_ex > right_ex * 1.4,
        "Exclude must win over an Include wildcard: {left_ex:.1} vs {right_ex:.1}"
    );

    let (_, _, only_left_trace) = render(
        "trace",
        "ball_*",
        "ball_right",
        &["--path-trace", "--samples", "2"],
    );
    let (left_trace, right_trace) = left_right(&only_left_trace, w, h);
    assert!(
        left_trace > right_trace * 1.3,
        "the path tracer must respect light linking: {left_trace:.1} vs {right_trace:.1}"
    );

    // A second light linked by pattern adds light only to the right ball.
    let fill = json!({
        "title": "fill", "kind": "Light",
        "params": light_params(
            0, 10.0, [0.0, 1.0, 3.0], [0.0, 0.0, 0.0], 45.0, 1.5, 1.0, 0, 0, 0.0,
            1.0, "ball_right", ""
        ),
        "pos": [260.0, 0.0]
    });
    let scene = linking_scene(&dir, "two.json", vec![key_light("ball_left", ""), fill]);
    let out = render_png(&dir, &scene, "two.png", &[]);
    let (_, _, two_pix) = load_pixels(&out);
    let (left_two, right_two) = left_right(&two_pix, w, h);
    assert!(
        left_two > 30.0 && right_two > 30.0,
        "two linked lights must each light their own ball: {left_two:.1}, {right_two:.1}"
    );
    assert!(
        (left_two - left_all).abs() < 25.0,
        "each linked key light should match the unlinked brightness"
    );
}

#[test]
fn old_scenes_keep_legacy_light_defaults() {
    let dir = temp_home("legacy");
    let legacy_params = vec![
        json!({"Enum": 3}),
        json!({"Color": [1.0, 0.94, 0.82]}),
        json!({"Float": 2.0}),
        json!({"Vec3": [1.2, 2.4, 1.6]}),
        json!({"Vec3": [0.0, 0.0, 0.0]}),
        json!({"Float": 45.0}),
        json!({"Float": 2.0}),
        json!({"Float": 1.0}),
        json!({"Enum": 0}),
        json!({"Text": ""}),
        json!({"Enum": 0}),
        json!({"Text": ""}),
    ];
    let legacy = floor_scene(&dir, "legacy.json", floor_light(legacy_params));
    let explicit = floor_scene(
        &dir,
        "explicit.json",
        floor_light(light_params(
            3,
            2.0,
            [1.2, 2.4, 1.6],
            [0.0, 0.0, 0.0],
            45.0,
            2.0,
            1.0,
            0,
            0,
            0.0,
            1.0,
            "",
            "",
        )),
    );
    let a = render_png(&dir, &legacy, "legacy.png", &[]);
    let b = render_png(&dir, &explicit, "explicit.png", &[]);
    let (_, _, pa) = load_pixels(&a);
    let (_, _, pb) = load_pixels(&b);
    assert_eq!(
        pa, pb,
        "a light saved before units, shape, penumbra, falloff and linking existed must use their defaults"
    );
}

#[test]
fn cli_lights_and_mcp_light_linker_edit_scene() {
    let dir = temp_home("tools");
    let scene = linking_scene(&dir, "scene.json", vec![key_light("", "")]);

    let listed = run_ok(&dir, &["lights", scene.to_str().unwrap()]);
    assert!(listed.contains("key [Light]"), "lights list: {listed}");
    assert!(listed.contains("type=Point"), "lights list: {listed}");

    run_ok(
        &dir,
        &[
            "lights",
            scene.to_str().unwrap(),
            "--node",
            "key",
            "--include",
            "ball_left",
            "--exclude",
            "*right",
            "--shape",
            "Disk",
            "--units",
            "Watts",
            "--intensity",
            "2",
            "--cone",
            "45",
            "--penumbra",
            "0.3",
            "--falloff",
            "2",
            "--width",
            "3",
            "--height",
            "1.5",
            "--save",
        ],
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&scene).unwrap()).unwrap();
    let key = saved["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["title"] == "key")
        .expect("key light");
    let params = key["params"].as_array().unwrap();
    assert_eq!(params.len(), 22);
    assert_eq!(params[12]["Enum"], 1, "Intensity units = Watts");
    assert_eq!(params[13]["Enum"], 1, "Area shape = Disk");
    assert!((params[14]["Float"].as_f64().unwrap() - 0.3).abs() < 1e-6);
    assert!((params[15]["Float"].as_f64().unwrap() - 2.0).abs() < 1e-6);
    assert_eq!(params[16]["Text"], "ball_left");
    assert_eq!(params[17]["Text"], "*right");
    assert_eq!(params[18], json!({"Text": ""}), "Env map default");
    assert_eq!(params[19], json!({"Float": 1.0}), "Env intensity default");
    assert_eq!(params[20], json!({"Float": 0.0}), "Env rotation default");
    assert_eq!(
        params[21],
        json!({"Color": [1.0, 1.0, 1.0]}),
        "Env tint default"
    );

    // `parm --set` accepts choice labels as well as numeric indexes.
    run_ok(
        &dir,
        &[
            "parm",
            scene.to_str().unwrap(),
            "--node",
            "key",
            "--set",
            "Intensity units=Lumens",
            "--save",
        ],
    );
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&scene).unwrap()).unwrap();
    let key = saved["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["title"] == "key")
        .expect("key light");
    assert_eq!(key["params"][12]["Enum"], 2, "choice label parsed");

    // MCP: open, link with patterns, set a choice by label, save.
    let out_path = dir.join("mcp-saved.json");
    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("--mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut send = |request: &str| {
        writeln!(stdin, "{request}").unwrap();
        stdin.flush().unwrap();
    };
    let mut recv = || {
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        line
    };
    send(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
    );
    assert!(recv().contains("\"result\""));
    send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    send(&format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"stream_open","arguments":{{"path":"{}"}}}}}}"#,
        scene.display().to_string().replace('\\', "\\\\")
    ));
    let opened = recv();
    assert!(
        opened.contains("\"result\"") && !opened.contains("\"isError\":true"),
        "{opened}"
    );
    send(
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"stream_light_link","arguments":{"node":"key","include":"ball_*","exclude":"ball_right"}}}"#,
    );
    let linked = recv();
    assert!(
        linked.contains("linked key") && !linked.contains("\"isError\":true"),
        "{linked}"
    );
    send(
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"stream_set_parm","arguments":{"node":"key","name":"Area shape","value":"Disk"}}}"#,
    );
    let shaped = recv();
    assert!(
        shaped.contains("\"result\"") && !shaped.contains("\"isError\":true"),
        "{shaped}"
    );
    send(&format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{{"name":"stream_save","arguments":{{"path":"{}"}}}}}}"#,
        out_path.display().to_string().replace('\\', "\\\\")
    ));
    let saved_reply = recv();
    assert!(
        saved_reply.contains("\"result\"") && !saved_reply.contains("\"isError\":true"),
        "{saved_reply}"
    );
    let _ = child.kill();
    let _ = child.wait();
    let mcp_saved: Value =
        serde_json::from_str(&std::fs::read_to_string(&out_path).unwrap()).unwrap();
    let key = mcp_saved["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["title"] == "key")
        .expect("mcp key light");
    assert_eq!(key["params"][13]["Enum"], 1, "MCP choice label parsed");
    assert_eq!(key["params"][16]["Text"], "ball_*");
    assert_eq!(key["params"][17]["Text"], "ball_right");
}
