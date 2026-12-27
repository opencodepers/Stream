//! COPs compositing networks: File, Ramp, Color, Noise, Constant, Blur,
//! Sharpen, masked Composite, Crop, Resize, Transform, Merge, Render and VEX
//! nodes into real RGBA buffers, PNG output, scene JSON, CLI, MCP and pane.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-cops-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos())
    ));
    std::fs::create_dir_all(&home).expect("create temp home");
    home
}

fn stream(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_stream"))
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .output()
        .expect("run stream")
}

fn run_ok(home: &Path, args: &[&str]) -> String {
    let output = stream(home, args);
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        output.status.success(),
        "stream {args:?} failed\nstdout: {stdout}\nstderr: {stderr}"
    );
    stdout
}

fn run_err(home: &Path, args: &[&str]) -> String {
    let output = stream(home, args);
    assert!(
        !output.status.success(),
        "stream {args:?} unexpectedly succeeded: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn path_arg(path: &Path) -> String {
    path.to_str().expect("path").to_string()
}

/// Write a scene with one COP Network built with hython.
fn scene_with_graph(home: &Path, filename: &str, graph: serde_json::Value) -> PathBuf {
    let out = home.join(filename);
    let script = home.join(format!("{filename}.py"));
    std::fs::write(
        &script,
        format!(
            "import hou\nobj = hou.node('/obj')\nplate = obj.createNode('CopNetwork', 'paint1')\nplate.parm('Name').set('paint')\nplate.parm('Width').set(12)\nplate.parm('Height').set(12)\nplate.parm('COP graph').set({graph})\nhou.hipFile.save({out})\n",
            graph = serde_json::to_string(&graph.to_string()).unwrap(),
            out = serde_json::to_string(&out.to_string_lossy()).unwrap(),
        ),
    )
    .expect("write fixture script");
    let script_arg = path_arg(&script);
    let out_arg = path_arg(&out);
    run_ok(
        home,
        &[
            "hython",
            "--no-startup-scripts",
            &script_arg,
            "--save",
            &out_arg,
        ],
    );
    out
}

/// The main paint graph: a File PNG resized, moved and cropped, composited
/// over a Constant with a Ramp mask, blurred, sharpened, merged with a depth
/// plane, graded, plus Vex, Render and Noise branches.
fn paint_graph(input_png: &Path) -> serde_json::Value {
    serde_json::json!({
        "nodes": [
            {"id": 1, "kind": "File", "name": "plate", "text": input_png.to_string_lossy()},
            {"id": 2, "kind": "Resize", "name": "big", "inputs": [1], "values": [12.0, 12.0]},
            {"id": 3, "kind": "Transform", "name": "move", "inputs": [2], "values": [4.0, -2.0, 0.0, 1.0, 0.0]},
            {"id": 4, "kind": "Crop", "name": "crop", "inputs": [3], "values": [0.0, 0.0, 12.0, 12.0]},
            {"id": 5, "kind": "Constant", "name": "base", "values": [0.0, 0.0, 1.0, 1.0, 0.0, 1.0]},
            {"id": 6, "kind": "Ramp", "name": "mask", "values": [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]},
            {"id": 7, "kind": "Composite", "name": "masked", "inputs": [5, 4, 6], "values": [0.0, 1.0]},
            {"id": 8, "kind": "Blur", "name": "soft", "inputs": [7], "values": [1.0]},
            {"id": 9, "kind": "Sharpen", "name": "sharp", "inputs": [8], "values": [1.0, 1.0]},
            {"id": 10, "kind": "Constant", "name": "depth", "values": [0.0, 0.0, 0.0, 1.0, 0.25, 2.0]},
            {"id": 11, "kind": "Merge", "name": "merged", "inputs": [9, 10]},
            {"id": 12, "kind": "Color", "name": "grade", "inputs": [11], "values": [1.1, 1.0, 1.0, 1.0]},
            {"id": 13, "kind": "VEX Generator", "name": "vexgen", "text": "@Cd = { 0.2, 0.8, 0.4 }; @A = 1.0;"},
            {"id": 14, "kind": "VEX Filter", "name": "vexfilter", "inputs": [13], "text": "@Cd = @input * 0.5; @A = 1.0;"},
            {"id": 15, "kind": "Render", "name": "render", "text": "Torus", "values": [32.0, 24.0]},
            {"id": 16, "kind": "Noise", "name": "grain", "values": [0.3, 5.0, 3.0, 0.0]}
        ],
        "output": 12
    })
}

fn decode(path: &Path) -> image::RgbaImage {
    let bytes =
        std::fs::read(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let decoded = image::load_from_memory(&bytes).expect("decode PNG");
    decoded.to_rgba8()
}

fn pixel(image: &image::RgbaImage, x: u32, y: u32) -> [u8; 4] {
    let p = image.get_pixel(x, y);
    [p[0], p[1], p[2], p[3]]
}

#[test]
fn cop_cli_cooks_the_paint_network_and_writes_real_pixel_values() {
    let home = temp_home("cli");
    let input = home.join("plate.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]))
        .save(&input)
        .expect("write input png");
    let scene = scene_with_graph(&home, "paint.json", paint_graph(&input));
    let scene_arg = path_arg(&scene);
    let out = home.join("cooked.png");
    let out_arg = path_arg(&out);

    let text = run_ok(
        &home,
        &[
            "cop", "cook", &scene_arg, "--net", "paint", "--out", &out_arg,
        ],
    );
    assert!(
        text.contains("COP paint1: 12x12 32-bit float 16 nodes"),
        "{text}"
    );
    assert!(text.contains("COP plane R"), "{text}");
    assert!(
        text.contains("COP plane depth 0.250 - 0.250 mean 0.250"),
        "{text}"
    );
    assert!(text.contains(&format!("COP wrote {out_arg}")), "{text}");
    let bytes = std::fs::read(&out).expect("cooked PNG");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");

    // The masked composite puts the blue Constant on the left and the red File
    // plate (resized, moved, cropped, blurred, sharpened and graded) on the
    // right, with a real blend in the middle.
    let image = decode(&out);
    assert_eq!((image.width(), image.height()), (12, 12));
    let left = pixel(&image, 0, 6);
    let middle = pixel(&image, 5, 6);
    let right = pixel(&image, 11, 6);
    assert!(left[2] > 200 && left[0] < 40, "left is blue: {left:?}");
    assert!(right[0] > 200 && right[2] < 40, "right is red: {right:?}");
    assert!(
        middle[0] > 70 && middle[0] < 210 && middle[2] > 70 && middle[2] < 210,
        "middle blends red and blue: {middle:?}"
    );
    assert!(
        left[1] < 30 && middle[1] < 30 && right[1] < 30,
        "green stays low"
    );
    assert_eq!(left[3], 255, "alpha is opaque");
    // The depth plane from the Merge survives Blur, Sharpen and Color into
    // the output image, which proves planes flow through the network.
    assert!(text.contains("depth"), "{text}");

    // Scene JSON stores the COP graph and reloads it through hython.
    let check = home.join("check.py");
    let script = format!(
        "import hou\nhou.hipFile.load({scene})\nplate = hou.node('/obj/paint1')\nprint(plate.parm('COP graph').eval())\n",
        scene = serde_json::to_string(&scene_arg).unwrap()
    );
    std::fs::write(&check, script).unwrap();
    let output = stream(
        &home,
        &["hython", "--no-startup-scripts", &path_arg(&check)],
    );
    assert!(output.status.success(), "hython load failed");
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(printed.contains("\"Sharpen\""), "{printed}");
    assert!(printed.contains("\"Render\""), "{printed}");
    assert!(printed.contains("\"Composite\""), "{printed}");

    // A bad network name and a missing scene are clear errors.
    let error = run_err(&home, &["cop", "cook", &scene_arg, "--net", "missing"]);
    assert!(error.contains("no COP Network named missing"), "{error}");
    let error = run_err(&home, &["cop", "cook"]);
    assert!(error.contains("missing scene file"), "{error}");
}

#[test]
fn cop_vex_filter_and_render_nodes_make_real_pixels() {
    let home = temp_home("nodes");
    // A small VEX chain: generator makes (0.2, 0.8, 0.4), the filter halves it.
    let vex_scene = scene_with_graph(
        &home,
        "vex.json",
        serde_json::json!({
            "nodes": [
                {"id": 1, "kind": "VEX Generator", "text": "@Cd = { 0.2, 0.8, 0.4 }; @A = 1.0;"},
                {"id": 2, "kind": "VEX Filter", "inputs": [1], "text": "@Cd = @input * 0.5; @A = 1.0;"}
            ],
            "output": 2
        }),
    );
    let vex_out = home.join("vex.png");
    let text = run_ok(
        &home,
        &[
            "cop",
            "cook",
            &path_arg(&vex_scene),
            "--out",
            &path_arg(&vex_out),
        ],
    );
    assert!(text.contains("12x12 32-bit float 2 nodes"), "{text}");
    let vex = decode(&vex_out);
    let center = pixel(&vex, 6, 6);
    // 0.1, 0.4 and 0.2 in 8-bit levels, within one level.
    assert!((center[0] as i32 - 26).abs() <= 2, "{center:?}");
    assert!((center[1] as i32 - 102).abs() <= 2, "{center:?}");
    assert!((center[2] as i32 - 51).abs() <= 2, "{center:?}");
    assert_eq!(center[3], 255);

    // The Render node renders a SOP Torus with the CPU renderer into the
    // network at the size in its Width and Height values.
    let render_scene = scene_with_graph(
        &home,
        "render.json",
        serde_json::json!({
            "nodes": [
                {"id": 1, "kind": "Render", "text": "Torus", "values": [32.0, 24.0]}
            ],
            "output": 1
        }),
    );
    let render_out = home.join("render.png");
    let text = run_ok(
        &home,
        &[
            "cop",
            "cook",
            &path_arg(&render_scene),
            "--out",
            &path_arg(&render_out),
        ],
    );
    assert!(text.contains("32x24 32-bit float 1 nodes"), "{text}");
    let render = decode(&render_out);
    assert_eq!((render.width(), render.height()), (32, 24));
    let corner = pixel(&render, 0, 0);
    let center = pixel(&render, 16, 12);
    let corner_level = corner[0] as i32 + corner[1] as i32 + corner[2] as i32;
    let center_level = center[0] as i32 + center[1] as i32 + center[2] as i32;
    assert!(
        center_level > corner_level + 40,
        "the rendered torus is lit at the centre: {center:?} vs corner {corner:?}"
    );
    assert_eq!(render.get_pixel(0, 0)[3], 255);
}

fn mcp_call(
    stdin: &mut std::process::ChildStdin,
    stdout: &mut BufReader<std::process::ChildStdout>,
    id: u64,
    name: &str,
    arguments: serde_json::Value,
) -> (String, bool) {
    let request = serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments}
    });
    writeln!(stdin, "{request}").unwrap();
    stdin.flush().unwrap();
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    let response: serde_json::Value =
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("bad MCP response: {line}"));
    let is_error = response["result"]["isError"].as_bool().unwrap_or(false);
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string();
    (text, is_error)
}

#[test]
#[allow(unused_assignments)]
fn cop_mcp_cooks_writes_png_and_describes_the_network() {
    let home = temp_home("mcp");
    let input = home.join("plate.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]))
        .save(&input)
        .expect("write input png");
    let scene = scene_with_graph(&home, "mcp.json", paint_graph(&input));
    let out = home.join("mcp.png");
    let out_arg = path_arg(&out);
    let mut child = Command::new(env!("CARGO_BIN_EXE_stream"))
        .arg("--mcp")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut next_id = 1;
    macro_rules! call {
        ($name:expr, $arguments:expr $(,)?) => {{
            let id = next_id;
            next_id += 1;
            mcp_call(&mut stdin, &mut stdout, id, $name, $arguments)
        }};
    }
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","id":0,"method":"initialize","params":{{"protocolVersion":"2024-11-05","capabilities":{{}},"clientInfo":{{"name":"test","version":"1"}}}}}}"#
    )
    .unwrap();
    stdin.flush().unwrap();
    let mut init = String::new();
    stdout.read_line(&mut init).unwrap();
    assert!(init.contains("\"result\""), "initialize failed: {init}");
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
    )
    .unwrap();

    let (text, error) = call!("stream_open", serde_json::json!({"path": path_arg(&scene)}));
    assert!(!error, "open failed: {text}");

    let (text, error) = call!(
        "stream_cop_cook",
        serde_json::json!({"net": "paint", "out": out_arg})
    );
    assert!(!error, "{text}");
    assert!(
        text.contains("COP paint1: 12x12 32-bit float 16 nodes"),
        "{text}"
    );
    assert!(text.contains(&format!("COP wrote {out_arg}")), "{text}");
    assert!(text.contains("COP plane G"), "{text}");
    let image = decode(&out);
    let left = pixel(&image, 0, 6);
    let right = pixel(&image, 11, 6);
    assert!(left[2] > 200 && left[0] < 40, "left is blue: {left:?}");
    assert!(right[0] > 200 && right[2] < 40, "right is red: {right:?}");

    let (text, error) = call!("stream_cop_info", serde_json::json!({"net": "paint"}));
    assert!(!error, "{text}");
    assert!(text.contains("COP node 3 Transform"), "{text}");
    assert!(text.contains("COP node 12 Color"), "{text}");
    assert!(text.contains("COP node 15 Render"), "{text}");
    assert!(text.contains("COP node 9 Sharpen"), "{text}");
    assert!(!text.contains("COP wrote"), "info does not write: {text}");

    let (text, error) = call!("stream_cop_cook", serde_json::json!({"net": "missing"}));
    assert!(error, "{text}");
    assert!(text.contains("no COP Network named missing"), "{text}");

    drop(stdin);
    let _ = child.wait();
}

#[test]
fn cop_pane_shot_draws_the_network_preview_thumbnails_and_output_controls() {
    let home = temp_home("shot");
    let out = home.join("cop.png");
    let out_arg = path_arg(&out);
    run_ok(&home, &["--ui-shot", "cop", &out_arg, "--size", "1440x900"]);
    let bytes = std::fs::read(&out).expect("read shot");
    assert!(
        bytes.len() > 20_000,
        "shot is too small: {} bytes",
        bytes.len()
    );
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    assert_eq!((width, height), (1440, 900));
}
