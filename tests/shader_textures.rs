//! Proof tests for texture files in shaders: real PNG/JPEG pixels, inline
//! base64, wrap modes, normal maps, missing-texture placeholder, GLB image
//! export and MaterialX export round-trip.

use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "stream-textures-{name}-{}-{}",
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

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let value = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((value >> 18) & 63) as usize] as char);
        out.push(TABLE[((value >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((value >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(value & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Build a VOP graph: UV -> base Texture -> Output Cd, with an optional
/// tangent-space normal map Texture -> Output N.
fn vop_graph(
    base: &str,
    wrap: f32,
    tiling: [f32; 2],
    offset: [f32; 2],
    uv_set: f32,
    normal: Option<&str>,
) -> Value {
    let mut nodes = vec![
        json!({
            "id": 1, "kind": "UV", "name": "UV Set", "inputs": [],
            "values": [], "text": [if uv_set > 0.5 { "uv2" } else { "uv" }],
            "pos": [20.0, 40.0]
        }),
        json!({
            "id": 2, "kind": "Texture", "name": "Base Colour", "inputs": [1],
            "values": [tiling[0], tiling[1], offset[0], offset[1], uv_set, wrap, 0.0, 1.0],
            "text": [base], "pos": [200.0, 20.0]
        }),
        json!({
            "id": 3, "kind": "Output", "name": "Surface Colour", "inputs": [2],
            "values": [], "text": ["Cd"], "pos": [430.0, 20.0]
        }),
    ];
    if let Some(normal_path) = normal {
        nodes.push(json!({
            "id": 4, "kind": "Texture", "name": "Normal Map", "inputs": [1],
            "values": [2.0, 2.0, 0.0, 0.0, uv_set, 0.0, 1.0, 1.0],
            "text": [normal_path], "pos": [200.0, 150.0]
        }));
        nodes.push(json!({
            "id": 5, "kind": "Output", "name": "Shading Normal", "inputs": [4],
            "values": [], "text": ["N"], "pos": [430.0, 150.0]
        }));
    }
    json!({"nodes": nodes, "outputs": []})
}

fn write_scene(dir: &Path, name: &str, graph: &Value, uv_texture: bool) -> PathBuf {
    let mut nodes = vec![json!({
        "title": "ball", "kind": "Sphere",
        "params": [{"Float": 1.0}, {"Int": 24}], "pos": [0.0, 0.0]
    })];
    let mut edges = Vec::new();
    let material_index;
    if uv_texture {
        nodes.push(json!({
            "title": "uvs", "kind": "UvTexture",
            "params": [{"Enum": 1}, {"Float": 1.5}], "pos": [125.0, 0.0]
        }));
        edges.push(json!({"from": 0, "to": 1, "slot": 0}));
        material_index = 2;
    } else {
        material_index = 1;
    }
    nodes.push(json!({
        "title": "textured", "kind": "MatNetwork",
        "params": [
            {"Text": "mat"},
            {"Text": graph.to_string()},
            {"Enum": 2},
            {"Text": ""},
            {"Enum": 0},
            {"Text": ""},
            {"Float": 1.0}
        ],
        "pos": [250.0, 0.0]
    }));
    edges.push(json!({"from": material_index - 1, "to": material_index, "slot": 0}));
    let scene = json!({
        "app": "stream", "version": 2, "nodes": nodes, "edges": edges,
        "display": material_index
    });
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_string_pretty(&scene).unwrap()).expect("write scene");
    path
}

fn render(home: &Path, scene: &Path, out: &Path) -> std::process::Output {
    let args = vec![
        "--scene".to_string(),
        path_arg(scene),
        "--render".to_string(),
        path_arg(out),
        "--width".to_string(),
        "240".to_string(),
        "--height".to_string(),
        "180".to_string(),
    ];
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    stream(home, &refs)
}

fn render_ok(home: &Path, scene: &Path, out: &Path) -> String {
    let output = render(home, scene, out);
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        output.status.success(),
        "render failed\nstdout: {stdout}\nstderr: {stderr}"
    );
    stderr
}

fn pixels(path: &Path) -> Vec<[u8; 3]> {
    let image = image::open(path)
        .unwrap_or_else(|error| panic!("decode {}: {error}", path.display()))
        .to_rgb8();
    image
        .pixels()
        .map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect()
}

fn lit_pixels(path: &Path) -> Vec<[u8; 3]> {
    pixels(path)
        .into_iter()
        .filter(|pixel| pixel[0].max(pixel[1]).max(pixel[2]) > 24)
        .collect()
}

fn mean_channel(pixels: &[[u8; 3]], channel: usize) -> f64 {
    if pixels.is_empty() {
        return 0.0;
    }
    pixels
        .iter()
        .map(|pixel| pixel[channel] as f64)
        .sum::<f64>()
        / pixels.len() as f64
}

fn mean_abs_difference(a: &[[u8; 3]], b: &[[u8; 3]]) -> f64 {
    assert_eq!(a.len(), b.len());
    if a.is_empty() {
        return 0.0;
    }
    let mut total = 0u64;
    for (left, right) in a.iter().zip(b) {
        for channel in 0..3 {
            total += (left[channel] as i32 - right[channel] as i32).unsigned_abs() as u64;
        }
    }
    total as f64 / (a.len() * 3) as f64
}

#[test]
fn texture_reads_real_png_jpg_pixels_and_base64_matches_path() {
    let home = temp_home("pixels");
    let red_png = home.join("red.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]))
        .save(&red_png)
        .expect("write red png");
    let blue_jpg = home.join("blue.jpg");
    image::RgbImage::from_pixel(8, 8, image::Rgb([0, 0, 255]))
        .save(&blue_jpg)
        .expect("write blue jpg");

    let red_scene = write_scene(
        &home,
        "red.json",
        &vop_graph(&path_arg(&red_png), 0.0, [1.0, 1.0], [0.0, 0.0], 0.0, None),
        false,
    );
    let red_out = home.join("red-render.png");
    render_ok(&home, &red_scene, &red_out);
    let red_lit = lit_pixels(&red_out);
    assert!(red_lit.len() > 500, "the sphere should cover many pixels");
    let red_mean = mean_channel(&red_lit, 0);
    let green_mean = mean_channel(&red_lit, 1);
    let blue_mean = mean_channel(&red_lit, 2);
    assert!(
        red_mean > green_mean + 50.0 && red_mean > blue_mean + 50.0,
        "red PNG pixels should shade red, got means R={red_mean:.1} G={green_mean:.1} B={blue_mean:.1}"
    );

    // The same PNG in a data URI gives the same picture as the file path.
    let inline = format!(
        "data:image/png;base64,{}",
        base64(&std::fs::read(&red_png).unwrap())
    );
    let inline_scene = write_scene(
        &home,
        "inline.json",
        &vop_graph(&inline, 0.0, [1.0, 1.0], [0.0, 0.0], 0.0, None),
        false,
    );
    let inline_out = home.join("inline-render.png");
    render_ok(&home, &inline_scene, &inline_out);
    let difference = mean_abs_difference(&pixels(&red_out), &pixels(&inline_out));
    assert!(
        difference < 2.0,
        "base64 texture should match the file path render (mean diff {difference:.2})"
    );

    let blue_scene = write_scene(
        &home,
        "blue.json",
        &vop_graph(&path_arg(&blue_jpg), 0.0, [1.0, 1.0], [0.0, 0.0], 0.0, None),
        false,
    );
    let blue_out = home.join("blue-render.png");
    render_ok(&home, &blue_scene, &blue_out);
    let blue_lit = lit_pixels(&blue_out);
    let jpg_blue = mean_channel(&blue_lit, 2);
    let jpg_red = mean_channel(&blue_lit, 0);
    assert!(
        jpg_blue > jpg_red + 50.0,
        "blue JPG pixels should shade blue, got R={jpg_red:.1} B={jpg_blue:.1}"
    );
}

#[test]
fn wrap_repeat_and_clamp_sample_the_edge_differently() {
    let home = temp_home("wrap");
    // Left texel red, right texel blue.
    let edge = home.join("edge.png");
    let mut image = image::RgbaImage::new(2, 1);
    image.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
    image.put_pixel(1, 0, image::Rgba([0, 0, 255, 255]));
    image.save(&edge).expect("write edge png");

    // Offset -0.25 pushes the left side of the sphere below u = 0. Repeat
    // wraps that to the blue right texel; clamp sticks on the red left texel.
    let repeat_scene = write_scene(
        &home,
        "repeat.json",
        &vop_graph(&path_arg(&edge), 0.0, [1.0, 1.0], [-0.25, 0.0], 0.0, None),
        false,
    );
    let clamp_scene = write_scene(
        &home,
        "clamp.json",
        &vop_graph(&path_arg(&edge), 1.0, [1.0, 1.0], [-0.25, 0.0], 0.0, None),
        false,
    );
    let mirror_scene = write_scene(
        &home,
        "mirror.json",
        &vop_graph(&path_arg(&edge), 2.0, [1.0, 1.0], [-0.25, 0.0], 0.0, None),
        false,
    );
    let repeat_out = home.join("repeat-render.png");
    let clamp_out = home.join("clamp-render.png");
    let mirror_out = home.join("mirror-render.png");
    render_ok(&home, &repeat_scene, &repeat_out);
    render_ok(&home, &clamp_scene, &clamp_out);
    render_ok(&home, &mirror_scene, &mirror_out);

    let repeat_lit = lit_pixels(&repeat_out);
    let clamp_lit = lit_pixels(&clamp_out);
    let mirror_lit = lit_pixels(&mirror_out);
    let repeat_blue = mean_channel(&repeat_lit, 2) - mean_channel(&repeat_lit, 0);
    let clamp_blue = mean_channel(&clamp_lit, 2) - mean_channel(&clamp_lit, 0);
    let mirror_blue = mean_channel(&mirror_lit, 2) - mean_channel(&mirror_lit, 0);
    assert!(
        repeat_blue > clamp_blue + 12.0,
        "repeat wrap should reach the blue texel more than clamp (repeat {repeat_blue:.1}, clamp {clamp_blue:.1})"
    );
    // Mirror at -0.25 reflects to +0.25 (red), like clamp at this edge.
    assert!(
        clamp_blue > mirror_blue + 4.0 || mirror_blue < repeat_blue - 8.0,
        "mirror wrap should reflect the edge instead of repeating (mirror {mirror_blue:.1})"
    );
}

#[test]
fn normal_map_changes_the_shaded_normal() {
    let home = temp_home("normal");
    let gray = home.join("gray.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 200, 200, 255]))
        .save(&gray)
        .expect("write gray png");
    let flat = home.join("flat-normal.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([128, 128, 255, 255]))
        .save(&flat)
        .expect("write flat normal png");
    let tilted = home.join("tilted-normal.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 128, 128, 255]))
        .save(&tilted)
        .expect("write tilted normal png");

    let flat_scene = write_scene(
        &home,
        "flat.json",
        &vop_graph(
            &path_arg(&gray),
            0.0,
            [1.0, 1.0],
            [0.0, 0.0],
            0.0,
            Some(&path_arg(&flat)),
        ),
        false,
    );
    let tilted_scene = write_scene(
        &home,
        "tilted.json",
        &vop_graph(
            &path_arg(&gray),
            0.0,
            [1.0, 1.0],
            [0.0, 0.0],
            0.0,
            Some(&path_arg(&tilted)),
        ),
        false,
    );
    let flat_out = home.join("flat-render.png");
    let tilted_out = home.join("tilted-render.png");
    render_ok(&home, &flat_scene, &flat_out);
    render_ok(&home, &tilted_scene, &tilted_out);
    let difference = mean_abs_difference(&pixels(&flat_out), &pixels(&tilted_out));
    assert!(
        difference > 5.0,
        "a tilted tangent-space normal map should change the shading (mean diff {difference:.2})"
    );
}

#[test]
fn glb_contains_texture_images_uvs_and_normal_map() {
    let home = temp_home("glb");
    let base = home.join("base.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 40, 20, 255]))
        .save(&base)
        .expect("write base png");
    let normal = home.join("normal.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([128, 200, 255, 255]))
        .save(&normal)
        .expect("write normal png");
    let graph = vop_graph(
        &path_arg(&base),
        2.0,
        [2.0, 2.0],
        [0.125, 0.25],
        1.0,
        Some(&path_arg(&normal)),
    );
    let scene = write_scene(&home, "scene.json", &graph, true);
    let glb = home.join("export.glb");
    let scene_arg = path_arg(&scene);
    let glb_arg = path_arg(&glb);
    run_ok(&home, &["shader", "export", &scene_arg, "--gltf", &glb_arg]);

    let bytes = std::fs::read(&glb).expect("read glb");
    assert_eq!(&bytes[0..4], b"glTF", "GLB magic");
    assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 2);
    assert_eq!(
        u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize,
        bytes.len()
    );
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    let document: Value =
        serde_json::from_slice(&bytes[20..20 + json_len]).expect("parse GLB JSON chunk");
    let bin_tag = 20 + json_len;
    assert_eq!(&bytes[bin_tag + 4..bin_tag + 8], b"BIN\0");
    let bin_len = u32::from_le_bytes(bytes[bin_tag..bin_tag + 4].try_into().unwrap()) as usize;
    let bin = &bytes[bin_tag + 8..bin_tag + 8 + bin_len];

    let images = document["images"].as_array().expect("GLB images");
    assert_eq!(images.len(), 2, "base colour and normal images embedded");
    let materials = document["materials"].as_array().expect("GLB materials");
    let pbr = &materials[0]["pbrMetallicRoughness"];
    let base_info = &pbr["baseColorTexture"];
    assert_eq!(
        base_info["texCoord"], 1,
        "uv2 set chosen as texture coordinate"
    );
    assert_eq!(
        pbr["baseColorTexture"]["extensions"]["KHR_texture_transform"]["scale"],
        json!([2.0, 2.0])
    );
    let normal_info = &materials[0]["normalTexture"];
    assert!(
        normal_info["index"].is_number(),
        "normal map texture attached"
    );
    assert_eq!(normal_info["texCoord"], 1);

    let primitive = &document["meshes"][0]["primitives"][0];
    assert!(primitive["attributes"]["NORMAL"].is_number());
    assert!(
        primitive["attributes"]["TEXCOORD_0"].is_number(),
        "base UV set exported"
    );
    assert!(
        primitive["attributes"]["TEXCOORD_1"].is_number(),
        "second UV set exported"
    );

    for (index, expected) in [(0usize, [255u8, 40, 20]), (1usize, [128, 200, 255])] {
        let texture_index = if index == 0 {
            base_info["index"].as_u64().unwrap() as usize
        } else {
            normal_info["index"].as_u64().unwrap() as usize
        };
        let image_index = document["textures"][texture_index]["source"]
            .as_u64()
            .unwrap() as usize;
        let view_index = images[image_index]["bufferView"].as_u64().unwrap() as usize;
        assert_eq!(images[image_index]["mimeType"], "image/png");
        let view = &document["bufferViews"][view_index];
        let offset = view["byteOffset"].as_u64().unwrap() as usize;
        let length = view["byteLength"].as_u64().unwrap() as usize;
        let png = &bin[offset..offset + length];
        assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n", "embedded image is a PNG");
        let decoded = image::load_from_memory(png)
            .expect("decode embedded image")
            .to_rgb8();
        let pixel = decoded.get_pixel(0, 0);
        assert_eq!([pixel[0], pixel[1], pixel[2]], expected);
    }
}

fn xml_attributes(text: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let mut chars = text.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let mut key = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' || c.is_whitespace() {
                break;
            }
            key.push(c);
            chars.next();
        }
        if key.is_empty() {
            break;
        }
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        assert_eq!(chars.next(), Some('='), "attribute {key} has =");
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let quote = chars.next().expect("quote");
        let mut value = String::new();
        for c in chars.by_ref() {
            if c == quote {
                break;
            }
            value.push(c);
        }
        let value = value
            .replace("&quot;", "\"")
            .replace("&gt;", ">")
            .replace("&lt;", "<")
            .replace("&amp;", "&");
        attrs.push((key, value));
    }
    attrs
}

struct ParsedMtlx {
    version: String,
    names: HashSet<String>,
    connections: Vec<(String, String)>,
    images: Vec<String>,
    tags: HashSet<String>,
    output: Option<String>,
}

/// Parse the exported MaterialX XML: read tags and attributes, collect nodes
/// and check that every connection points at a declared node.
fn parse_mtlx(text: &str) -> ParsedMtlx {
    let mut parsed = ParsedMtlx {
        version: String::new(),
        names: HashSet::new(),
        connections: Vec::new(),
        images: Vec::new(),
        tags: HashSet::new(),
        output: None,
    };
    let mut stack: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        let end = rest.find('>').expect("closed tag");
        let token = rest[..end].trim().to_string();
        rest = &rest[end + 1..];
        if token.starts_with('?') || token.starts_with('!') {
            continue;
        }
        if let Some(closing) = token.strip_prefix('/') {
            let open = stack.pop().expect("matching open tag");
            assert_eq!(open, closing.trim(), "XML tags balance");
            continue;
        }
        let self_closing = token.ends_with('/');
        let body = token.trim_end_matches('/').trim();
        let (tag, attrs_text) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        let attrs = xml_attributes(attrs_text);
        let get = |key: &str| {
            attrs
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
        };
        parsed.tags.insert(tag.to_string());
        if tag == "materialx" {
            parsed.version = get("version").expect("version attribute");
        }
        if tag == "output" {
            parsed.output = get("nodename");
        }
        if tag == "input" {
            if let Some(nodename) = get("nodename") {
                parsed
                    .connections
                    .push((stack.last().cloned().unwrap_or_default(), nodename));
            }
            if stack.last().map(String::as_str) == Some("image")
                && get("name").as_deref() == Some("file")
                && let Some(file) = get("value")
            {
                parsed.images.push(file);
            }
        } else if let Some(name) = get("name") {
            parsed.names.insert(name.clone());
            if tag == "image"
                && let Some(file) = get("file")
            {
                parsed.images.push(file);
            }
        }
        if !self_closing {
            stack.push(tag.to_string());
        }
    }
    assert!(stack.is_empty(), "all XML tags closed");
    parsed
}

#[test]
fn materialx_export_round_trips_through_parse() {
    let home = temp_home("mtlx");
    let base = home.join("checker.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([220, 180, 40, 255]))
        .save(&base)
        .expect("write checker png");
    let normal = home.join("normal.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([128, 128, 255, 255]))
        .save(&normal)
        .expect("write normal png");
    let graph = vop_graph(
        &path_arg(&base),
        1.0,
        [2.0, 3.0],
        [0.5, 0.25],
        1.0,
        Some(&path_arg(&normal)),
    );
    let scene = write_scene(&home, "scene.json", &graph, true);
    let mtlx = home.join("material.mtlx");
    let scene_arg = path_arg(&scene);
    let mtlx_arg = path_arg(&mtlx);
    run_ok(
        &home,
        &["shader", "export", &scene_arg, "--mtlx", &mtlx_arg],
    );

    let text = std::fs::read_to_string(&mtlx).expect("read mtlx");
    let parsed = parse_mtlx(&text);
    assert_eq!(parsed.version, "1.38");
    assert!(parsed.tags.contains("materialx"));
    assert!(parsed.tags.contains("texcoord"), "UV node exported");
    assert!(parsed.tags.contains("image"), "texture image node exported");
    assert!(
        parsed.tags.contains("normalmap"),
        "normal map node exported"
    );
    assert!(parsed.tags.contains("standard_surface"));
    assert!(parsed.tags.contains("surfacematerial"));
    assert_eq!(
        parsed.images.len(),
        2,
        "base colour and normal images listed"
    );
    for image in &parsed.images {
        assert!(
            Path::new(image).exists(),
            "MaterialX image reference exists: {image}"
        );
    }
    let output = parsed.output.clone().expect("root output");
    assert!(parsed.names.contains(&output), "output points at a node");
    for (parent, target) in &parsed.connections {
        assert!(
            parsed.names.contains(target),
            "{parent} connects to missing node {target}"
        );
    }
    assert!(
        parsed
            .connections
            .iter()
            .any(|(parent, _)| parent == "standard_surface"),
        "surface inputs carry connections"
    );
    assert!(
        text.contains("value=\"clamp\"")
            && text.contains("value=\"2, 3\"")
            && text.contains("value=\"0.5, 0.25\""),
        "wrap, tiling and offset reach the image node"
    );
    assert!(
        text.contains("name=\"index\" type=\"integer\" value=\"1\""),
        "uv2 selection is written as texcoord index 1"
    );
}

#[test]
fn missing_texture_warns_and_uses_magenta_placeholder() {
    let home = temp_home("missing");
    let missing = home.join("not-there.png");
    let scene = write_scene(
        &home,
        "missing.json",
        &vop_graph(&path_arg(&missing), 0.0, [1.0, 1.0], [0.0, 0.0], 0.0, None),
        false,
    );
    let out = home.join("missing-render.png");
    let stderr = render_ok(&home, &scene, &out);
    assert!(
        stderr.contains("Texture") && stderr.contains("not-there.png"),
        "missing texture should report a clear error, got: {stderr}"
    );
    let lit = lit_pixels(&out);
    assert!(lit.len() > 500, "placeholder sphere still renders");
    let magenta = lit
        .iter()
        .filter(|pixel| pixel[0] > 110 && pixel[2] > 110 && pixel[1] < pixel[0] / 2)
        .count();
    assert!(
        magenta > 100,
        "missing texture should use the magenta placeholder, found {magenta} magenta pixels"
    );

    let mtlx = home.join("missing.mtlx");
    let scene_arg = path_arg(&scene);
    let mtlx_arg = path_arg(&mtlx);
    let error = run_err(
        &home,
        &["shader", "export", &scene_arg, "--mtlx", &mtlx_arg],
    );
    assert!(
        error.contains("Texture") && error.contains("not-there.png"),
        "export should fail clearly on a missing texture, got: {error}"
    );
}
