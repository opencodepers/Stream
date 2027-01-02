#![recursion_limit = "512"]
//! Stream — a native procedural 3D node graph application.
//!
//! A SOP network (generators, modifiers, combiners) feeds a wgpu viewport that
//! renders the node carrying the display flag. Everything runs in one process:
//! `cargo run`.
//!
//! `cargo run -- --shot frame.png --frame 60` renders a headless capture of
//! the window at that frame and exits, which is useful for reviews and docs.

// Release builds are GUI applications on Windows, so double-clicking the exe
// must not open a console window behind the workspace.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod addons;
mod anim;
mod apex;
mod app;
mod attr_ops;
mod attributes;
mod bgeo;
mod cache;
mod chop;
#[cfg(test)]
mod chop_scenarios;
mod cloth;
mod constraints;
mod cook;
mod cop;
#[cfg(test)]
mod cop_scenarios;
mod curve_query;
mod cvex;
mod dop;
#[cfg(test)]
mod dop_scenarios;
mod envmap;
mod expr;
mod exr;
mod farm;
mod fem;
#[cfg(test)]
mod fem_scenarios;
mod flip;
mod fluid;
mod fracture;
mod geodata;
mod geometry;
mod geometry_types;
mod graph;
mod groom;
mod hda;
mod headless;
mod heightfield;
mod help;
mod hscript;
mod icons;
mod imageio;
mod import;
mod light;
mod logo;
mod loops;
mod lop;
#[cfg(test)]
mod lop_scenarios;
mod lucide;
#[cfg(test)]
mod mat_scenarios;
mod matrender;
mod metaball;
mod network;
mod nodes;
mod nurbs;
mod ocean;
mod panels;
mod panes;
mod png;
mod pointcloud;
mod pop;
#[cfg(test)]
mod pop_scenarios;
mod pop_vop;
mod pyro;
#[cfg(not(target_arch = "wasm32"))]
mod python;
#[cfg(target_arch = "wasm32")]
#[path = "python_web.rs"]
mod python;
mod recipes;
mod render;
mod rigging;
mod rigid;
mod sculpt;
mod settings;
mod shader;
mod shader_export;
mod shelf;
mod sim;
#[cfg(test)]
mod sim_scenarios;
mod softbody;
mod sop_attr;
mod sop_attr3;
mod sop_attrs2;
mod sop_curve_tools;
mod sop_curves2;
mod sop_data;
mod sop_deform2;
mod sop_extra;
mod sop_flow;
mod sop_fracture;
mod sop_fx;
mod sop_groups;
mod sop_labs;
mod sop_ops;
mod sop_poly;
mod sop_polyedit;
mod sop_presets;
mod sop_remesh;
mod sop_spline;
mod sop_subdiv;
mod sop_uv;
mod stage;
#[cfg(test)]
mod test_harness;
mod text;
mod texture;
mod theme;
mod tokens;
mod top;
mod type_scale;
mod ui;
mod uishot;
mod uv_bake;
mod vdb;
mod vdb_io;
mod vex;
mod viewport;
mod vop;
#[cfg(target_arch = "wasm32")]
mod web;
mod workbench;

/// The browser starts through the `#[wasm_bindgen(start)]` hook in `web.rs`.
#[cfg(target_arch = "wasm32")]
fn main() {}
#[cfg(test)]
mod vop_scenarios;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let no_startup_scripts = args.iter().any(|arg| arg == "--no-startup-scripts");
    python::init();
    python::set_startup_scripts_enabled(!no_startup_scripts);
    let _ = python::run_startup(python::StartupKind::PythonRc, &python::Context::empty());
    if args.iter().any(|arg| arg == "--mcp") {
        if let Err(error) = run_mcp() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Some(command) = args.first().cloned() {
        if command == "hython" {
            match cli_hython(&args[1..]) {
                Ok(0) => return Ok(()),
                Ok(code) => std::process::exit(code),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
        }
        if command == "hscript" {
            match cli_hscript(&args[1..]) {
                Ok(0) => return Ok(()),
                Ok(code) => std::process::exit(code),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
        }
        if command == "farm" {
            match cli_farm(&args[1..]) {
                Ok(0) => return Ok(()),
                Ok(code) => std::process::exit(code),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
        }
        if command == "worker" {
            match cli_worker(&args[1..]) {
                Ok(0) => return Ok(()),
                Ok(code) => std::process::exit(code),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
        }
        if command == "addons" {
            match cli_addons(&args[1..]) {
                Ok(0) => return Ok(()),
                Ok(code) => std::process::exit(code),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
        }
        if command == "panels" {
            match cli_panels(&args[1..]) {
                Ok(0) => return Ok(()),
                Ok(code) => std::process::exit(code),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
        }
        let result = match command.as_str() {
            "cook" => cli_cook(&args),
            "export" => cli_export(&args),
            "shader" => cli_shader(&args),
            "render" => cli_render(&args),
            "parm" => cli_parm(&args),
            "lights" => cli_lights(&args),
            "bundle" => cli_bundle(&args),
            "chop" => cli_chop(&args),
            "vellum" => cli_vellum(&args),
            "flip" => cli_flip(&args),
            "pyro" => cli_pyro(&args),
            "mpm" => cli_mpm(&args),
            "fem" => cli_fem(&args),
            "ocean" => cli_ocean(&args),
            "rig" => cli_rig(&args),
            "apex" => cli_apex(&args),
            "top" => cli_top(&args),
            "cop" => cli_cop(&args),
            "info" => cli_info(&args),
            "pick" => cli_pick(&args),
            "shot" => cli_shot(&args),
            _ => Ok(()),
        };
        if matches!(
            command.as_str(),
            "cook"
                | "export"
                | "shader"
                | "render"
                | "parm"
                | "lights"
                | "bundle"
                | "chop"
                | "vellum"
                | "flip"
                | "pyro"
                | "mpm"
                | "fem"
                | "ocean"
                | "rig"
                | "apex"
                | "top"
                | "cop"
                | "info"
                | "pick"
                | "shot"
        ) {
            match result {
                Ok(()) => return Ok(()),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
        }
    }
    let mut shot_path = None;
    let mut shot_frame = 1.0f32;
    let mut scene_path = None;
    let mut index = 0;
    let mut export_icons = false;
    let mut still = headless::StillRequest::default();
    let mut render = false;
    let mut vex_bench = false;
    let mut vex_compile: Option<String> = None;
    let mut vex_vm = false;
    let mut vex_compare = false;
    let mut python_bench = false;
    let mut sim_bench = false;
    let mut dop_bench = false;
    let mut pop_bench = false;
    let mut fem_bench = false;
    let mut vop_bench = false;
    let mut chop_bench = false;
    let mut cop_bench = false;
    let mut mat_bench = false;
    let mut mat_render: Option<String> = None;
    let mut vex_surface: Option<String> = None;
    let mut vex_light: Option<String> = None;
    let mut mat_stage: Option<String> = None;
    let mut top_bench = false;
    let mut top_cook: Option<String> = None;
    let mut ui_shot: Option<(String, std::path::PathBuf)> = None;
    let mut ui_size: Option<(u32, u32)> = None;
    let mut ui_light: Option<bool> = None;
    let mut ui_comfortable: Option<bool> = None;
    let mut ui_radius: Option<u8> = None;
    let mut ui_font_scale: Option<f32> = None;
    let mut lop_bench = false;
    let mut lop_flatten: Option<(String, String)> = None;
    let mut python_script: Option<std::path::PathBuf> = None;
    let mut export_usd = None;
    while index < args.len() {
        match args[index].as_str() {
            "--export-icons" => {
                // Regenerate the checked-in Windows icon from the same glyph
                // the app paints, so the taskbar can never drift from the UI.
                export_icons = true;
                index += 1;
            }
            "--render" => {
                if let Some(path) = args.get(index + 1) {
                    still.path = std::path::PathBuf::from(path);
                    render = true;
                }
                index += 2;
            }
            "--vex-bench" => {
                vex_bench = true;
                index += 1;
            }
            "--vex-compile" => {
                if let Some(source) = args.get(index + 1) {
                    vex_compile = Some(source.clone());
                }
                index += 2;
            }
            "--vex-vm" => {
                vex_vm = true;
                index += 1;
            }
            "--vex-compare" => {
                vex_compare = true;
                index += 1;
            }
            "--python-bench" => {
                python_bench = true;
                index += 1;
            }
            "--sim-bench" => {
                sim_bench = true;
                index += 1;
            }
            "--dop-bench" => {
                dop_bench = true;
                index += 1;
            }
            "--pop-bench" => {
                pop_bench = true;
                index += 1;
            }
            "--fem-bench" => {
                fem_bench = true;
                index += 1;
            }
            "--vop-bench" => {
                vop_bench = true;
                index += 1;
            }
            "--chop-bench" => {
                chop_bench = true;
                index += 1;
            }
            "--cop-bench" => {
                cop_bench = true;
                index += 1;
            }
            "--top-bench" => {
                top_bench = true;
                index += 1;
            }
            "--top-cook" => {
                if let Some(path) = args.get(index + 1) {
                    top_cook = Some(path.clone());
                }
                index += 2;
            }
            "--ui-shot" => {
                if let (Some(what), Some(path)) = (args.get(index + 1), args.get(index + 2)) {
                    ui_shot = Some((what.clone(), std::path::PathBuf::from(path)));
                }
                index += 3;
            }
            "--density" => {
                ui_comfortable = match args.get(index + 1).map(String::as_str) {
                    Some("comfortable") => Some(true),
                    Some("dense") => Some(false),
                    other => {
                        eprintln!("--density needs dense or comfortable, got {other:?}");
                        std::process::exit(1);
                    }
                };
                index += 2;
            }
            "--theme" => {
                ui_light = match args.get(index + 1).map(String::as_str) {
                    Some("light") => Some(true),
                    Some("dark") => Some(false),
                    other => {
                        eprintln!("--theme needs light or dark, got {other:?}");
                        std::process::exit(1);
                    }
                };
                index += 2;
            }
            "--radius" => {
                if let Some(value) = args.get(index + 1) {
                    match value.parse::<u8>() {
                        Ok(radius) if radius <= 16 => ui_radius = Some(radius),
                        _ => {
                            eprintln!("--radius needs a whole number from 0 to 16, got {value:?}");
                            std::process::exit(1);
                        }
                    }
                }
                index += 2;
            }
            "--font-scale" => {
                if let Some(value) = args.get(index + 1) {
                    match value.trim_end_matches('%').parse::<f32>() {
                        Ok(percent) if (75.0..=150.0).contains(&percent) => {
                            ui_font_scale = Some(percent / 100.0);
                        }
                        _ => {
                            eprintln!("--font-scale needs a percent from 75 to 150, got {value:?}");
                            std::process::exit(1);
                        }
                    }
                }
                index += 2;
            }
            "--size" => {
                if let Some(value) = args.get(index + 1) {
                    let parts: Vec<&str> = value.split('x').collect();
                    if parts.len() == 2 {
                        ui_size = Some((
                            parts[0].parse().unwrap_or(1600),
                            parts[1].parse().unwrap_or(900),
                        ));
                    }
                }
                index += 2;
            }
            "--mat-bench" => {
                mat_bench = true;
                index += 1;
            }
            "--mat-render" => {
                if let Some(path) = args.get(index + 1) {
                    mat_render = Some(path.clone());
                }
                index += 2;
            }
            "--vex-surface" => {
                if let Some(path) = args.get(index + 1) {
                    vex_surface = Some(path.clone());
                }
                index += 2;
            }
            "--vex-light" => {
                if let Some(path) = args.get(index + 1) {
                    vex_light = Some(path.clone());
                }
                index += 2;
            }
            "--mat-stage" => {
                if let Some(path) = args.get(index + 1) {
                    mat_stage = Some(path.clone());
                }
                index += 2;
            }
            "--lop-bench" => {
                lop_bench = true;
                index += 1;
            }
            "--lop-flatten" => {
                if let (Some(graph), Some(out)) = (args.get(index + 1), args.get(index + 2)) {
                    lop_flatten = Some((graph.clone(), out.clone()));
                }
                index += 3;
            }
            "--python-script" => {
                if let Some(path) = args.get(index + 1) {
                    python_script = Some(std::path::PathBuf::from(path));
                }
                index += 2;
            }
            "--python-panel-dir" => {
                if args.get(index + 1).is_none() {
                    eprintln!("--python-panel-dir needs a folder path");
                    std::process::exit(1);
                }
                index += 2;
            }
            "--format" => {
                if let Some(value) = args.get(index + 1) {
                    still.format = value.clone();
                }
                index += 2;
            }
            "--depth" => {
                still.depth = true;
                index += 1;
            }
            "--fov" => {
                if let Some(value) = args.get(index + 1).and_then(|value| value.parse().ok()) {
                    still.fov = Some(value);
                }
                index += 2;
            }
            "--path-trace" => {
                still.path_trace = true;
                index += 1;
            }
            "--width" => {
                if let Some(value) = args.get(index + 1).and_then(|value| value.parse().ok()) {
                    still.width = value;
                }
                index += 2;
            }
            "--height" => {
                if let Some(value) = args.get(index + 1).and_then(|value| value.parse().ok()) {
                    still.height = value;
                }
                index += 2;
            }
            "--samples" => {
                if let Some(value) = args.get(index + 1).and_then(|value| value.parse().ok()) {
                    still.samples = value;
                }
                index += 2;
            }
            "--bounces" => {
                if let Some(value) = args.get(index + 1).and_then(|value| value.parse().ok()) {
                    still.bounces = value;
                }
                index += 2;
            }
            "--export-usd" => {
                if let Some(path) = args.get(index + 1) {
                    export_usd = Some(std::path::PathBuf::from(path));
                }
                index += 2;
            }
            "--shot" => {
                if let Some(path) = args.get(index + 1) {
                    shot_path = Some(std::path::PathBuf::from(path));
                }
                index += 2;
            }
            "--frame" => {
                if let Some(frame) = args
                    .get(index + 1)
                    .and_then(|value| value.parse::<f32>().ok())
                {
                    shot_frame = frame;
                }
                index += 2;
            }
            "--scene" => {
                if let Some(path) = args.get(index + 1) {
                    scene_path = Some(std::path::PathBuf::from(path));
                }
                index += 2;
            }
            "-h" | "--help" => {
                println!("Stream");
                println!("  --shot <path>   capture the window to a PNG and exit");
                println!("  --render <path> render a still with no window and exit");
                println!("  --width <n>     still width in pixels (default 960)");
                println!("  --height <n>    still height in pixels (default 540)");
                println!("  --samples <n>   rays per pixel for --render (default 8)");
                println!("  --path-trace    trace secondary bounces in --render");
                println!("  --bounces <n>   path length when --path-trace is on (default 4)");
                println!("  --export-usd <path>  write the scene as an ASCII USD stage");
                println!("  --frame <n>     frame used by --shot and --render (default 1)");
                println!("  --scene <path>  open a scene JSON at launch");
                println!("  --export-icons  rewrite assets/stream.ico from the Stream mark");
                println!("  --vex-bench     run a VEX snippet over 1,000,000 points and time it");
                println!(
                    "  --vex-compile <snippet|file|->  print the register bytecode disassembly"
                );
                println!(
                    "  --vex-vm        run VEX through the bytecode machine instead of the interpreter"
                );
                println!("  --vex-compare   time a loop and geometry query on both VEX engines");
                println!("  --python-bench  run a Python and a VEX point loop over 100,000 points");
                println!(
                    "  --sim-bench     time a 256x256 ripple cook and a frame cache round trip"
                );
                println!(
                    "  --dop-bench     time a 120-frame DOP cook with and without state files"
                );
                println!("  --pop-bench     time a POP cook, a collision cook and the state files");
                println!(
                    "  --fem-bench     time a tet build and a settling cook, and the state files"
                );
                println!("  --vop-bench     time a VOP graph over 100,000 points");
                println!(
                    "  --chop-bench    time a 10 node CHOP graph at 240 samples over 100 frames"
                );
                println!(
                    "  --cop-bench     time a 10 node COP graph at 1024x1024 and a radius 20 blur"
                );
                println!("  --mat-bench     time a 512x512 quad and a 50,000 triangle shade");
                println!("  --top-bench     time a 1,000 item TOP cook and a dependency sort");
                println!("  --top-cook <graph.json>  cook a TOP graph and report every item");
                println!("  --ui-shot <what> <out.png>  render one pane offscreen and exit");
                println!(
                    "  --mat-render <out.png>  shade SOP geometry with a material and write it"
                );
                println!("  --mat-stage <out.png>   shade a LOP stage and write it");
                println!(
                    "  --vex-surface <out.png> render the default VEX Surface material on a torus"
                );
                println!("  --vex-light <out.png>   render the VEX light and shadow demo scene");

                println!("  --lop-bench     time a 10 node LOP graph and a flatten of 100 prims");
                println!(
                    "  --lop-flatten <graph.json> <out.usda>  cook a LOP graph, flatten it and write the file"
                );
                println!("  --python-script <path>  run a Python SOP script headlessly and exit");
                println!("  --no-startup-scripts    skip pythonrc.py, ready.py and uiready.py");
                println!(
                    "  hython [--scene <path>] (-c <code> | <script.py>)  run Python with HOM"
                );
                println!("  --python-panel-dir <dir>  load Python panel scripts from a folder");
                println!("  panels list             print the loaded Python panels");
                println!(
                    "  panels check <file>     load one Python panel script and report errors"
                );
                println!(
                    "  farm serve [--port N] [--bind ADDR]  run the local render farm HTTP JSON server"
                );
                println!(
                    "  farm submit <scene.json> [--frames A-B[:step]] [--chunk-size N] [--priority N]"
                );
                println!(
                    "              [--depends ID,ID] [--output PATTERN] [--width N] [--height N] [--samples N]"
                );
                println!(
                    "              [--server HOST:PORT]  submit a render job to the farm queue"
                );
                println!(
                    "  farm list | status <id> | pause <id> | resume <id> | cancel <id> | retry <id>"
                );
                println!(
                    "  worker --server HOST:PORT [--name NAME] [--once] [--max-chunks N] [--idle-exit-ms MS]"
                );
                println!("              [--poll-ms MS]  run a render farm worker");
                return Ok(());
            }
            _ => index += 1,
        }
    }
    if export_icons {
        let path = std::path::Path::new("assets/stream.ico");
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        match std::fs::write(path, logo::ico_bytes()) {
            Ok(()) => println!("wrote {}", path.display()),
            Err(error) => eprintln!("could not write {}: {error}", path.display()),
        }
        std::fs::write(
            "assets/stream-icon.png",
            crate::png::encode(256, 256, &logo::rgba(256)),
        )
        .ok();
        return Ok(());
    }
    if vex_vm {
        vex::set_bytecode_enabled(true);
    }
    if let Some(source) = vex_compile {
        if let Err(error) = vex_compile_mode(&source) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if vex_bench {
        vex_benchmark();
        return Ok(());
    }
    if vex_compare {
        if let Err(error) = vex_compare_benchmark() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if python_bench {
        python_benchmark();
        return Ok(());
    }
    if sim_bench {
        sim_benchmark();
        return Ok(());
    }
    if dop_bench {
        dop_benchmark();
        return Ok(());
    }
    if pop_bench {
        pop_benchmark();
        return Ok(());
    }
    if fem_bench {
        fem_benchmark();
        return Ok(());
    }
    if vop_bench {
        vop_benchmark();
        return Ok(());
    }
    if chop_bench {
        chop_benchmark();
        return Ok(());
    }
    if cop_bench {
        cop_benchmark();
        return Ok(());
    }
    if top_bench {
        top_benchmark();
        return Ok(());
    }
    if let Some(path) = top_cook {
        if let Err(error) = top_cook_file(&path) {
            eprintln!("TOP cook failed: {error}");
        }
        return Ok(());
    }
    if mat_bench {
        mat_benchmark();
        return Ok(());
    }
    if let Some(path) = vex_surface {
        if let Err(error) = vex_surface_render(&path, still.width, still.height) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Some(path) = vex_light {
        if let Err(error) = vex_light_render(&path, still.width, still.height) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Some(path) = mat_render {
        if let Err(error) = mat_render_sop(&path) {
            eprintln!("MAT render failed: {error}");
        }
        return Ok(());
    }
    if let Some(path) = mat_stage {
        if let Err(error) = mat_render_stage(&path) {
            eprintln!("MAT stage render failed: {error}");
        }
        return Ok(());
    }
    if lop_bench {
        lop_benchmark();
        return Ok(());
    }
    if let Some((graph_path, out_path)) = lop_flatten {
        match flatten_graph_file(&graph_path, &out_path) {
            Ok(report) => {
                println!(
                    "LOP {} nodes, {} layers, {} prims, flatten {:.2} ms",
                    report.nodes, report.layers, report.prims, report.flatten_milliseconds
                );
                println!("{}", report.prim_list());
                println!("wrote {out_path}", out_path = out_path);
            }
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    if let Some(script_path) = python_script {
        if let Err(error) = run_python_script(&script_path, scene_path.as_deref()) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Some(path) = &scene_path {
        let loaded = std::fs::read_to_string(path)
            .map_err(|error| error.to_string())
            .and_then(|text| {
                graph::Graph::from_scene_json(&text)
                    .map(|_| ())
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = loaded {
            eprintln!("could not open scene {}: {error}", path.display());
            std::process::exit(1);
        }
    }
    still.frame = shot_frame;
    if render || export_usd.is_some() {
        let Some(scene) = scene_path.as_deref() else {
            eprintln!("--render and --export-usd need --scene <path>");
            std::process::exit(1);
        };
        if let Some(output) = &export_usd
            && let Err(error) = headless::export_usd(scene, output, still.frame)
        {
            eprintln!("{error}");
            std::process::exit(1);
        }
        if render && let Err(error) = headless::render_scene(scene, &still) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let panel_dirs = panels::dirs_from_args(&args);
    if let Err(error) = panels::load_panel_dirs(&panel_dirs) {
        eprintln!("warning: Python panels unavailable: {error}");
    }
    if let Some((what, path)) = ui_shot {
        let mut app = app::App::docs(&what).unwrap_or_else(app::App::demo);
        uishot::set_docs_mode(true);
        theme::set_dark(!ui_light.unwrap_or(false));
        let shot_density = if ui_comfortable.unwrap_or(false) {
            theme::Density::Comfortable
        } else {
            theme::Density::Dense
        };
        theme::set_density(shot_density);
        // Shot-only settings: the docs shots never read or write the user's
        // saved file. `--radius` and `--font-scale` drive the radius and type
        // specimens on the Settings screen; the band shows the same theme and
        // density the shot renders with.
        let settings = settings::Settings {
            theme: if ui_light.unwrap_or(false) {
                settings::ThemeChoice::Light
            } else {
                settings::ThemeChoice::Dark
            },
            density: shot_density,
            corner_radius: ui_radius,
            font_scale: ui_font_scale,
            ..settings::Settings::default()
        };
        settings::activate(settings::Loaded {
            settings,
            notice: None,
        });
        let (width, height) = ui_size.unwrap_or((1600, 900));
        match uishot::shot(&mut app, &what, width, height) {
            Ok(shot) => {
                if let Err(error) = shot.write(&path) {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
                println!("wrote {}", path.display());
            }
            Err(error) => {
                eprintln!("ui shot failed: {error}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }

    // Load saved settings before the first window frame; a broken or older
    // file falls back to defaults and App::new shows the notice.
    settings::load_startup();

    let shot = shot_path.map(|path| app::ShotRequest {
        path,
        frame: shot_frame,
    });

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1580.0, 950.0])
            .with_min_inner_size([1280.0, 680.0])
            .with_title(format!("Stream {}", env!("CARGO_PKG_VERSION")))
            .with_app_id("Stream")
            .with_icon(std::sync::Arc::new(logo::icon_data(64))),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "Stream",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, shot, scene_path)))),
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_panels(args: &[String]) -> Result<i32, String> {
    let Some(subcommand) = args.first().map(String::as_str) else {
        return Err("stream panels needs 'list' or 'check <file>'".to_string());
    };
    match subcommand {
        "-h" | "--help" => {
            println!("stream panels list [--python-panel-dir <dir>]");
            println!("stream panels check <file>");
            Ok(0)
        }
        "list" => {
            let extra = panels::dirs_from_args(&args[1..]);
            let loaded = panels::load_panel_dirs(&extra)?;
            if loaded.is_empty() {
                println!("No Python panels loaded.");
            } else {
                println!(
                    "Loaded {} Python panel{}:",
                    loaded.len(),
                    if loaded.len() == 1 { "" } else { "s" }
                );
                for meta in &loaded {
                    let status = if meta.error.is_some() {
                        "  (error)"
                    } else {
                        ""
                    };
                    println!("  {}  {}  {}{}", meta.name, meta.title, meta.source, status);
                }
            }
            for meta in &loaded {
                if let Some(error) = &meta.error {
                    let summary = error
                        .lines()
                        .rev()
                        .find(|line| !line.trim().is_empty())
                        .unwrap_or("panel script failed")
                        .trim();
                    eprintln!("warning: Python panel {}: {summary}", meta.name);
                }
            }
            Ok(0)
        }
        "check" => {
            let mut file: Option<String> = None;
            let mut index = 1;
            while index < args.len() {
                match args[index].as_str() {
                    "--no-startup-scripts" => index += 1,
                    "--python-panel-dir" => index += 2,
                    "-h" | "--help" => {
                        println!("stream panels check <file>");
                        return Ok(0);
                    }
                    arg if arg.starts_with('-') => {
                        return Err(format!("unknown panels check argument {arg}"));
                    }
                    arg => {
                        if file.is_some() {
                            return Err("stream panels check takes one file".to_string());
                        }
                        file = Some(arg.to_string());
                        index += 1;
                    }
                }
            }
            let Some(file) = file else {
                return Err("stream panels check needs a script path".to_string());
            };
            let report = panels::check_panel_file(std::path::Path::new(&file))?;
            if let Some(error) = report.error {
                eprintln!("{error}");
                return Ok(1);
            }
            println!("OK: {file}");
            if report.panels.is_empty() {
                println!("  No panels registered.");
            } else {
                for meta in &report.panels {
                    println!("  {}  {}", meta.name, meta.title);
                }
            }
            Ok(0)
        }
        other => Err(format!(
            "unknown panels command {other:?}; use 'stream panels list' or 'stream panels check <file>'"
        )),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_hscript(args: &[String]) -> Result<i32, String> {
    let mut code: Option<String> = None;
    let mut script: Option<std::path::PathBuf> = None;
    let mut scene: Option<std::path::PathBuf> = None;
    let mut save: Option<std::path::PathBuf> = None;
    let mut initial_frame: Option<f32> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--no-startup-scripts" => index += 1,
            "-c" => {
                let Some(text) = args.get(index + 1) else {
                    return Err("hscript -c needs commands".to_string());
                };
                if code.is_some() || script.is_some() {
                    return Err("hscript takes either a script or -c, not both".to_string());
                }
                code = Some(text.clone());
                index += 2;
            }
            "--scene" | "-scene" => {
                let Some(path) = args.get(index + 1) else {
                    return Err("hscript --scene needs a path".to_string());
                };
                scene = Some(std::path::PathBuf::from(path));
                index += 2;
            }
            "--save" | "-save" => {
                let Some(path) = args.get(index + 1) else {
                    return Err("hscript --save needs a path".to_string());
                };
                save = Some(std::path::PathBuf::from(path));
                index += 2;
            }
            "--frame" | "-frame" => {
                let Some(value) = args.get(index + 1) else {
                    return Err("hscript --frame needs a number".to_string());
                };
                initial_frame = Some(
                    value
                        .parse::<f32>()
                        .map_err(|_| format!("hscript --frame: bad number '{value}'"))?,
                );
                index += 2;
            }
            "-h" | "--help" => {
                println!(
                    "stream hscript [--scene <path>] [--save <out.json>] [--frame <n>] (-c <commands> | <script.hscript>)"
                );
                return Ok(0);
            }
            "-" if code.is_none() && script.is_none() => {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                    .map_err(|error| format!("hscript: could not read stdin: {error}"))?;
                code = Some(text);
                index += 1;
            }
            flag if flag.starts_with('-') && code.is_none() && script.is_none() => {
                return Err(format!("unknown hscript argument {flag}"));
            }
            arg => {
                if script.is_none() && code.is_none() {
                    script = Some(std::path::PathBuf::from(arg));
                } else {
                    return Err("hscript takes one script path".to_string());
                }
                index += 1;
            }
        }
    }
    let (mut graph, mut playback) = if let Some(path) = scene.as_deref() {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        graph::Graph::from_scene_json(&text)?
    } else {
        (graph::Graph::new(), anim::Playback::default())
    };
    if let Some(frame) = initial_frame {
        playback.frame = frame;
    }
    graph.set_playback(playback);
    graph.set_frame(playback.frame);

    let write_scene = |graph: &graph::Graph,
                       playback: &anim::Playback,
                       path: &std::path::Path|
     -> Result<(), String> {
        let text = graph.to_scene_json(playback)?;
        std::fs::write(path, text)
            .map_err(|error| format!("could not write {}: {error}", path.display()))
    };

    if code.is_none() && script.is_none() {
        let mut session = crate::hscript::HscriptSession::new();
        session.set_playback(&playback);
        session.frame = playback.frame;
        let stdin = std::io::stdin();
        let interactive = {
            use std::io::IsTerminal;
            stdin.is_terminal()
        };
        let exit_code;
        if interactive {
            use std::io::{BufRead, Write};
            let mut buffer = String::new();
            let mut code = 0;
            let mut lines = String::new();
            loop {
                let prompt = if buffer.trim().is_empty() {
                    "hscript> "
                } else {
                    "......> "
                };
                print!("{prompt}");
                let _ = std::io::stdout().flush();
                lines.clear();
                match stdin.lock().read_line(&mut lines) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(error) => return Err(format!("hscript: could not read stdin: {error}")),
                }
                if lines.trim() == "exit" && buffer.trim().is_empty() {
                    break;
                }
                buffer.push_str(&lines);
                if crate::hscript::needs_more_lines(&buffer) {
                    continue;
                }
                let report = session.run(&mut graph, &buffer, "<stdin>");
                print!("{}", report.stdout);
                if !report.errors.is_empty() {
                    eprintln!("{}", report.error_text());
                    code = 1;
                }
                if let Some(status) = report.exit_status {
                    if status != 0 {
                        code = status.clamp(1, 255);
                    } else if !report.errors.is_empty() {
                        code = code.max(1);
                    }
                }
                let stop = report.exit_status.is_some_and(|status| status != 0);
                buffer.clear();
                if stop {
                    break;
                }
            }
            let _ = std::io::stdout().flush();
            exit_code = code;
        } else {
            use std::io::Read;
            let mut text = String::new();
            stdin
                .lock()
                .read_to_string(&mut text)
                .map_err(|error| format!("hscript: could not read stdin: {error}"))?;
            let report = session.run(&mut graph, &text, "<stdin>");
            print!("{}", report.stdout);
            if !report.errors.is_empty() {
                eprintln!("{}", report.error_text());
            }
            exit_code = report.exit_code();
        }
        playback.frame = session.frame;
        graph.set_playback(playback);
        graph.set_frame(session.frame);
        if let Some(path) = save.as_deref() {
            write_scene(&graph, &playback, path)?;
        }
        return Ok(exit_code);
    }

    let script_path = script.clone();
    let (source, filename) = match (code, script) {
        (Some(code), None) => (code, "<hscript -c>".to_string()),
        (None, Some(path)) => {
            let source = std::fs::read_to_string(&path)
                .map_err(|error| format!("could not read {}: {error}", path.display()))?;
            (source, path.display().to_string())
        }
        (Some(_), Some(_)) => {
            return Err("hscript takes either a script or -c, not both".to_string());
        }
        (None, None) => return Err("hscript needs a script path or -c <commands>".to_string()),
    };
    let mut session = crate::hscript::HscriptSession::new();
    session.set_playback(&playback);
    session.frame = playback.frame;
    if let Some(path) = scene.as_deref().or(script_path.as_deref()) {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            session.hip = parent.display().to_string();
        }
    }
    let report = session.run(&mut graph, &source, &filename);
    print!("{}", report.stdout);
    use std::io::Write;
    let _ = std::io::stdout().flush();
    if !report.errors.is_empty() {
        eprintln!("{}", report.error_text());
    }
    playback.frame = session.frame;
    graph.set_playback(playback);
    graph.set_frame(session.frame);
    if let Some(path) = save.as_deref() {
        write_scene(&graph, &playback, path)?;
    }
    Ok(report.exit_code())
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_hython(args: &[String]) -> Result<i32, String> {
    let mut code: Option<String> = None;
    let mut script: Option<std::path::PathBuf> = None;
    let mut scene: Option<std::path::PathBuf> = None;
    let mut save: Option<std::path::PathBuf> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--no-startup-scripts" => index += 1,
            "--scene" => {
                let Some(path) = args.get(index + 1) else {
                    return Err("hython --scene needs a path".to_string());
                };
                scene = Some(std::path::PathBuf::from(path));
                index += 2;
            }
            "--save" => {
                let Some(path) = args.get(index + 1) else {
                    return Err("hython --save needs a path".to_string());
                };
                save = Some(std::path::PathBuf::from(path));
                index += 2;
            }
            "-c" => {
                let Some(text) = args.get(index + 1) else {
                    return Err("hython -c needs code".to_string());
                };
                if code.is_some() || script.is_some() {
                    return Err("hython takes either a script or -c, not both".to_string());
                }
                code = Some(text.clone());
                index += 2;
            }
            "-h" | "--help" => {
                println!(
                    "stream hython [--scene <path>] [--save <out.json>] (-c <code> | <script.py>)\nstream hython [--scene <path>] [--save <out.json>]"
                );
                return Ok(0);
            }
            flag if flag.starts_with('-') && code.is_none() && script.is_none() => {
                return Err(format!("unknown hython argument {flag}"));
            }
            arg => {
                if script.is_none() && code.is_none() {
                    script = Some(std::path::PathBuf::from(arg));
                }
                index += 1;
            }
        }
    }
    let mut graph = if let Some(path) = scene {
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        let (graph, _) = graph::Graph::from_scene_json(&text)?;
        graph
    } else {
        graph::Graph::new()
    };
    let write_scene = |graph: &graph::Graph, path: &std::path::Path| -> Result<(), String> {
        let text = graph.to_scene_json(&graph.playback)?;
        std::fs::write(path, text)
            .map_err(|error| format!("could not write {}: {error}", path.display()))
    };
    if code.is_none() && script.is_none() {
        run_hython_repl(&mut graph)?;
        if let Some(path) = save.as_deref() {
            write_scene(&graph, path)?;
        }
        return Ok(0);
    }
    let (source, filename) = match (code, script) {
        (Some(code), None) => (code, "<hython -c>".to_string()),
        (None, Some(path)) => {
            let source = std::fs::read_to_string(&path)
                .map_err(|error| format!("could not read {}: {error}", path.display()))?;
            (source, path.display().to_string())
        }
        (Some(_), Some(_)) => {
            return Err("hython takes either a script or -c, not both".to_string());
        }
        (None, None) => return Err("hython needs a script path or -c <code>".to_string()),
    };
    let run = python::run_hython_script(&mut graph, &source, &filename);
    match run.result {
        Ok(()) => {
            if let Some(path) = save.as_deref() {
                write_scene(&graph, path)?;
            }
            Ok(0)
        }
        Err(traceback) => {
            eprintln!("{traceback}");
            Ok(1)
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn run_hython_repl(graph: &mut graph::Graph) -> Result<(), String> {
    use std::io::{BufRead, Write};
    if !python::available() {
        return Err(python::status_text());
    }
    python::repl_begin(&graph.hom_context());
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut out = std::io::stdout();
    let mut buffer = String::new();
    let mut in_block = false;
    loop {
        let prompt = if in_block { "... " } else { ">>> " };
        out.write_all(prompt.as_bytes())
            .and_then(|_| out.flush())
            .map_err(|error| format!("could not write to stdout: {error}"))?;
        let mut line = String::new();
        let read = input
            .read_line(&mut line)
            .map_err(|error| format!("could not read stdin: {error}"))?;
        if read == 0 {
            let _ = out.write_all(b"\n");
            let _ = out.flush();
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if in_block {
            if trimmed.trim().is_empty() {
                if !buffer.trim().is_empty() {
                    python::run_repl_line(graph, &buffer);
                }
                buffer.clear();
                in_block = false;
            } else {
                buffer.push_str(trimmed);
                buffer.push('\n');
            }
            continue;
        }
        if trimmed.trim().is_empty() {
            continue;
        }
        buffer.clear();
        buffer.push_str(trimmed);
        buffer.push('\n');
        if python::repl_incomplete(&buffer) {
            in_block = true;
        } else {
            python::run_repl_line(graph, &buffer);
            buffer.clear();
        }
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn run_python_script(
    script_path: &std::path::Path,
    scene_path: Option<&std::path::Path>,
) -> Result<(), String> {
    let source = std::fs::read_to_string(script_path)
        .map_err(|error| format!("could not read {}: {error}", script_path.display()))?;
    let (geometry, context) = if let Some(scene_path) = scene_path {
        let text = std::fs::read_to_string(scene_path)
            .map_err(|error| format!("could not read {}: {error}", scene_path.display()))?;
        let (mut graph, playback) = graph::Graph::from_scene_json(&text)?;
        graph.set_playback(playback);
        graph.set_frame(playback.frame);
        let display = graph
            .display
            .ok_or_else(|| "the scene has no display node".to_string())?;
        let geometry = graph
            .evaluate()
            .ok_or_else(|| "the display node produced no geometry".to_string())?;
        ((*geometry).clone(), graph.python_context(display))
    } else {
        (
            geometry::grid_mesh(glam::Vec2::new(10.0, 10.0), 20),
            python::Context::empty(),
        )
    };
    python::set_context(context);
    let out = python::run_sop(&source, &geometry)?;
    println!(
        "Python script ok: {} points, {} prims",
        out.point_count(),
        out.tri_count()
    );
    Ok(())
}

/// A DOP network: 120 frames of four falling bodies, then the same run with a
/// state file written every frame.
#[cfg(not(target_arch = "wasm32"))]
fn dop_benchmark() {
    use crate::dop::{MicroSolver, Network, ObjectKind, RigidSettings};
    use glam::Vec3;
    let mut network = Network {
        name: "bench".to_string(),
        kind: ObjectKind::Rigid,
        mass: 1.0,
        lifetime: None,
        radius: 0.4,
        fps: 24.0,
        cache: String::new(),
        resume: false,
        write: false,
        solvers: vec![
            MicroSolver::Gravity(Vec3::new(0.0, -9.8, 0.0)),
            MicroSolver::Rigid(RigidSettings {
                restitution: 0.2,
                friction: 0.6,
                floor: 0.0,
                iterations: 4,
            }),
        ],
        colliders: Vec::new(),
    };
    let mut objects = Vec::new();
    for index in 0..4 {
        let mut geometry = crate::dop::ball(0.4);
        for position in &mut geometry.positions {
            *position += Vec3::new(index as f32 * 1.1 - 1.6, 3.0 + index as f32 * 0.6, 0.0);
        }
        objects.push(geometry);
    }
    let start = std::time::Instant::now();
    let cook = crate::dop::cook(&network, &objects, &[], 120).expect("dop cook");
    let plain = start.elapsed();
    println!(
        "DOP {} rigid objects, 120 frames: {:.2} ms ({:.2} ms/frame)",
        cook.state.objects.len(),
        plain.as_secs_f64() * 1000.0,
        plain.as_secs_f64() * 1000.0 / 120.0
    );

    let mut ripple = network.clone();
    ripple.kind = ObjectKind::Ripple;
    ripple.solvers = vec![
        MicroSolver::Gravity(Vec3::new(0.0, -9.8, 0.0)),
        MicroSolver::Ripple(crate::dop::RippleSettings {
            resolution: 128,
            size: 4.0,
            speed: 4.0,
            damping: 0.985,
            amplitude: 1.0,
        }),
    ];
    let source = vec![objects[0].clone()];
    let start = std::time::Instant::now();
    let cook = crate::dop::cook(&ripple, &source, &[], 60).expect("dop ripple cook");
    let plain = start.elapsed();
    println!(
        "DOP ripple object 128x128, 60 frames: {:.1} ms ({:.2} ms/frame), {} points",
        plain.as_secs_f64() * 1000.0,
        plain.as_secs_f64() * 1000.0 / 60.0,
        cook.state.objects[0].geometry.point_count()
    );

    let directory = std::env::temp_dir().join("stream-dop-bench");
    let _ = std::fs::remove_dir_all(&directory);
    network.cache = directory.to_string_lossy().to_string();
    network.write = true;
    let start = std::time::Instant::now();
    let cook = crate::dop::cook(&network, &objects, &[], 120).expect("dop cook with state");
    let saved = start.elapsed();
    let bytes: u64 = std::fs::read_dir(&directory)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.metadata().ok())
                .map(|meta| meta.len())
                .sum()
        })
        .unwrap_or(0);
    println!(
        "DOP state files: {} frames, {:.2} MB in {:.0} ms ({:.3} MB per file)",
        cook.stepped,
        bytes as f64 / 1e6,
        saved.as_secs_f64() * 1000.0,
        bytes as f64 / 1e6 / 120.0
    );
    let _ = std::fs::remove_dir_all(&directory);
}

/// A POP cook: a 64 x 64 birth source, 240 particles per second, 60 frames,
/// then the same run with a collision box, then with the state written each
/// frame.
#[cfg(not(target_arch = "wasm32"))]
fn pop_benchmark() {
    use crate::pop::{Birth, Collision, CollisionMode, EmitMode, Force, GroupFilter, Network};
    use glam::Vec3;
    let mut source = crate::geometry::grid_mesh(glam::Vec2::splat(2.0), 64);
    source.compute_normals();
    let network = Network {
        name: "bench".to_string(),
        fps: 24.0,
        cache: String::new(),
        resume: false,
        write: false,
        nodes: vec![
            crate::pop::PopNode::Birth(Birth {
                rate: 240.0,
                life: 3.0,
                life_variance: 0.2,
                mode: crate::pop::BirthMode::Surface,
                group: 2,
                radius: 0.02,
            }),
            crate::pop::PopNode::EmitVelocity(crate::pop::EmitVelocity {
                mode: EmitMode::Cone,
                speed: 2.0,
                cone_angle: 30.0,
            }),
            crate::pop::PopNode::Force(Force {
                gravity: Vec3::new(0.0, -9.8, 0.0),
                wind: Vec3::ZERO,
                drag: 0.0,
                group: GroupFilter::All,
                wind_noise: 0.0,
                wind_scale: 0.8,
                seed: 3,
                vortex: 0.0,
                vortex_axis: Vec3::Y,
                vortex_center: Vec3::ZERO,
            }),
            crate::pop::PopNode::Age(crate::pop::Age {
                increment: true,
                kill: true,
                group: GroupFilter::All,
            }),
        ],
    };
    let start = std::time::Instant::now();
    let cook = crate::pop::cook(&network, &source, &crate::geometry::Geometry::new(), 60)
        .expect("pop cook");
    let plain = start.elapsed();
    println!(
        "POP {} particles, 60 frames from 4096 source points: {:.2} ms ({:.3} ms/frame)",
        cook.state.particles.len(),
        plain.as_secs_f64() * 1000.0,
        plain.as_secs_f64() * 1000.0 / 60.0
    );

    let mut floor = crate::geometry::Geometry::new();
    floor.add_point(Vec3::new(0.0, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
    floor
        .attributes
        .vectors
        .insert("extent".to_string(), vec![Vec3::new(4.0, 0.1, 4.0)]);
    let mut colliding = network.clone();
    colliding
        .nodes
        .push(crate::pop::PopNode::Collision(Collision {
            mode: CollisionMode::Slide,
            bounce: 0.2,
            friction: 0.5,
            group: GroupFilter::All,
            ground: false,
            ground_height: 0.0,
            stick: false,
        }));
    let start = std::time::Instant::now();
    let cook = crate::pop::cook(&colliding, &source, &floor, 60).expect("pop collision cook");
    let collision_time = start.elapsed();
    println!(
        "POP with a collision box: {} particles, 60 frames: {:.2} ms",
        cook.state.particles.len(),
        collision_time.as_secs_f64() * 1000.0
    );

    let directory = std::env::temp_dir().join("stream-pop-bench");
    let _ = std::fs::remove_dir_all(&directory);
    let mut writing = network.clone();
    writing.cache = directory.to_string_lossy().to_string();
    writing.write = true;
    let start = std::time::Instant::now();
    let cook = crate::pop::cook(&writing, &source, &crate::geometry::Geometry::new(), 60)
        .expect("pop state cook");
    let saved = start.elapsed();
    let bytes: u64 = std::fs::read_dir(&directory)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.metadata().ok())
                .map(|meta| meta.len())
                .sum()
        })
        .unwrap_or(0);
    println!(
        "POP state files: {} frames, {:.2} MB in {:.0} ms ({:.3} MB per file)",
        cook.stepped,
        bytes as f64 / 1e6,
        saved.as_secs_f64() * 1000.0,
        bytes as f64 / 1e6 / 60.0
    );
    let _ = std::fs::remove_dir_all(&directory);
}

/// Cook a LOP graph from a file, flatten it and write the `.usda`.
#[cfg(not(target_arch = "wasm32"))]
fn flatten_graph_file(graph_path: &str, out_path: &str) -> Result<crate::lop::Report, String> {
    let text = std::fs::read_to_string(graph_path)
        .map_err(|error| format!("cannot read {graph_path}: {error}"))?;
    let graph = crate::lop::Graph::parse(&text)?;
    crate::lop::write_flat(out_path, &graph)
}

/// A ten node LOP graph, then a flatten of a hundred prims.
#[cfg(not(target_arch = "wasm32"))]
fn lop_benchmark() {
    use crate::lop::{self, AttrValue, Graph, Layer, LopKind, LopNode, Prim, Stage};
    let node =
        |id: u32, kind: LopKind, name: &str, inputs: Vec<Option<u32>>, values: Vec<f32>| LopNode {
            id,
            kind: kind.name().to_string(),
            name: name.to_string(),
            path: String::new(),
            attribute: if kind == LopKind::Xform {
                "Cube".to_string()
            } else {
                String::new()
            },
            value: String::new(),
            inputs,
            values: if values.is_empty() {
                kind.defaults()
            } else {
                values
            },
        };
    let graph = Graph {
        nodes: vec![
            node(1, LopKind::Stage, "root", vec![], vec![]),
            node(2, LopKind::Xform, "/root/geo/base", vec![Some(1)], vec![]),
            node(
                3,
                LopKind::Transform,
                "/root/geo",
                vec![Some(2)],
                vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            ),
            node(
                4,
                LopKind::Modify,
                "/root/geo",
                vec![Some(3)],
                vec![0.0, 2.5],
            ),
            node(5, LopKind::Xform, "/root/geo/inner", vec![Some(4)], vec![]),
            node(6, LopKind::Group, "geo", vec![Some(5)], vec![]),
            node(
                7,
                LopKind::Xform,
                "/root/materials/mat",
                vec![Some(6)],
                vec![],
            ),
            node(
                8,
                LopKind::AssignMaterial,
                "/root/materials/mat",
                vec![Some(7)],
                vec![],
            ),
            node(
                9,
                LopKind::Xform,
                "/root/lighting/key",
                vec![Some(8)],
                vec![],
            ),
            node(
                10,
                LopKind::Transform,
                "/root/lighting",
                vec![Some(9)],
                vec![0.0, 5.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            ),
        ],
        output: Some(10),
    };
    let start = std::time::Instant::now();
    let (stage, report) = lop::run(&graph).expect("lop cook");
    let elapsed = start.elapsed().as_secs_f32() * 1000.0;
    println!(
        "LOP {} nodes, {} steps, {} layers, {} prims: {:.3} ms (cook {:.3} ms, flatten {:.3} ms)",
        report.nodes,
        report.steps,
        report.layers,
        report.prims,
        elapsed,
        report.milliseconds,
        report.flatten_milliseconds
    );
    println!("LOP prims: {}", report.prim_list().replace('\n', " "));
    println!("LOP flattened {} bytes of .usda", report.flat_text.len());
    let _ = stage;

    // A stage of a hundred prims, flattened on its own.
    let mut layer = Layer::new("many");
    layer.default_prim = Some("/root".to_string());
    layer.set_prim(Prim::new("/root", "Xform"));
    for index in 0..100 {
        let mut prim = Prim::new(&format!("/root/geo/box_{index}"), "Cube");
        prim.set_transform(glam::Mat4::from_translation(glam::Vec3::new(
            index as f32,
            0.0,
            0.0,
        )));
        prim.attributes
            .insert("size".to_string(), AttrValue::Float(1.0));
        layer.set_prim(prim);
    }
    let stage = Stage::new(layer);
    let start = std::time::Instant::now();
    let flat = stage.flatten();
    let flatten = start.elapsed().as_secs_f32() * 1000.0;
    let start = std::time::Instant::now();
    let text = lop::to_usda(&flat);
    let write = start.elapsed().as_secs_f32() * 1000.0;
    let start = std::time::Instant::now();
    let parsed = lop::parse_usda(&text).expect("read the flatten back");
    let read = start.elapsed().as_secs_f32() * 1000.0;
    println!(
        "LOP flatten 100 prims: {:.3} ms, write {:.3} ms, {} bytes, read back {:.3} ms, {} prims",
        flatten,
        write,
        text.len(),
        read,
        parsed.prims.len()
    );
}

/// The two lights the demos and the bench use: a warm key and a cool fill.
#[cfg(not(target_arch = "wasm32"))]
fn demo_lights() -> [crate::shader::Light; 2] {
    [
        crate::shader::Light::new(
            glam::Vec3::new(0.5, 0.8, 0.45).normalize(),
            glam::Vec3::new(1.0, 0.96, 0.9),
            1.15,
        ),
        crate::shader::Light::new(
            glam::Vec3::new(-0.7, 0.25, 0.3).normalize(),
            glam::Vec3::new(0.8, 0.88, 1.0),
            0.4,
        ),
    ]
}

/// Time a 1,000 item TOP cook with ten nodes, and a dependency sort over the
/// same items, three runs each.
#[cfg(not(target_arch = "wasm32"))]
fn top_benchmark() {
    let cache = std::path::PathBuf::from("target/tmp/top_bench");
    let graph = crate::top::bench_graph();
    for run in 1..=3 {
        match crate::top::cook(&graph, &crate::top::Options::plan(&cache)) {
            Ok(cook) => println!(
                "TOP cook run {run}: {} output items ({} in the list) from {} nodes, {:.2} ms (order {:.2} ms)",
                cook.output_items().len(),
                cook.items.len(),
                cook.nodes,
                cook.cook_ms,
                cook.order_ms
            ),
            Err(error) => println!("TOP cook run {run} failed: {error}"),
        }
    }
    let (items, _) = crate::top::plan(&graph, &cache).expect("the bench graph plans");
    let map: std::collections::BTreeMap<u32, crate::top::WorkItem> =
        items.iter().cloned().map(|item| (item.id, item)).collect();
    let wanted: Vec<u32> = items.iter().map(|item| item.id).collect();
    for run in 1..=3 {
        let started = std::time::Instant::now();
        match crate::top::order_items(&map, &wanted) {
            Ok(order) => println!(
                "TOP order run {run}: {} items, {:.3} ms",
                order.len(),
                started.elapsed().as_secs_f32() * 1000.0
            ),
            Err(error) => println!("TOP order run {run} failed: {error}"),
        }
    }
}

/// Cook a TOP graph from a file, run every item and report the list.
#[cfg(not(target_arch = "wasm32"))]
fn top_cook_file(path: &str) -> Result<(), String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("could not read {path}: {error}"))?;
    let cook = crate::top::cook_text(&text, "cache/top")?;
    let counts = cook.counts();
    println!(
        "TOP cook: {} items, {} output items, {} nodes in {:.1} ms (order {:.1} ms), {} ran",
        cook.items.len(),
        cook.output_items().len(),
        cook.nodes,
        cook.cook_ms,
        cook.order_ms,
        cook.ran
    );
    println!(
        "TOP failed items: {}",
        cook.count_of(crate::top::State::Failed)
    );
    println!(
        "TOP states: waiting {} running {} done {} failed {} cached {} skipped {}",
        counts[0], counts[1], counts[2], counts[3], counts[4], counts[5]
    );
    println!("TOP order: {}", cook.order_text());
    for item in &cook.items {
        let files = item
            .files
            .iter()
            .map(|file| {
                std::path::Path::new(file)
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| file.clone())
            })
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "TOP item {:3} frame {:>4} partition {} index {} {:9} {}",
            item.id,
            item.frame,
            item.partition,
            item.index,
            item.state.name(),
            files
        );
    }
    Ok(())
}

/// Render the default VEX Surface material on a torus with no window. The
/// camera and lights match the Scene View and the material preview, so the
/// same material gives the same picture in the viewport and headlessly.
#[cfg(not(target_arch = "wasm32"))]
fn vex_surface_render(path: &str, width: u32, height: u32) -> Result<(), String> {
    use crate::graph::Graph as SceneGraph;
    use crate::matrender;
    use crate::nodes::NodeKind;
    use crate::shader;

    let mut scene = SceneGraph::new();
    let ring = scene.add_node(NodeKind::Torus, [0.0, 0.0]);
    if let Some(node) = scene.node_mut(ring) {
        node.params.0[0] = crate::nodes::Value::Float(1.3);
        node.params.0[1] = crate::nodes::Value::Float(0.48);
    }
    let geometry = scene
        .evaluate_node(ring)
        .ok_or_else(|| "the torus did not cook".to_string())?;
    let material = shader::SurfaceShader::compile_vex(
        shader::DEFAULT_VEX_SURFACE,
        shader::DEFAULT_VEX_DISPLACEMENT,
        shader::DEFAULT_DISPLACEMENT_SCALE,
    )?;
    let mut viewport_camera = crate::viewport::Camera::default();
    viewport_camera.frame(&geometry);
    let camera = matrender::Camera {
        eye: viewport_camera.eye(),
        target: viewport_camera.target,
        up: glam::Vec3::Y,
        fov_y: viewport_camera.fov_y,
    };
    let mesh = matrender::mesh_from_geometry(&geometry, material);
    let (frame, _) = matrender::render(
        &[mesh],
        &camera,
        &shader::preview_lights(),
        glam::Vec3::splat(0.04),
        width,
        height,
    );
    let output = std::path::PathBuf::from(path);
    frame.write_png(&output)?;
    println!("rendered {} ({}x{})", output.display(), width, height);
    Ok(())
}

/// Render the VEX light and shadow demo scene without a window. It uses the
/// same graph, camera and light as the docs shot, so the headless picture
/// matches the Scene View.
#[cfg(not(target_arch = "wasm32"))]
fn vex_light_render(path: &str, width: u32, height: u32) -> Result<(), String> {
    let mut graph = crate::light::demo_graph();
    graph.set_frame(24.0);
    let geometry = graph
        .evaluate()
        .ok_or_else(|| "the VEX light demo did not cook".to_string())?;
    let lights = graph.scene_lights(24.0);
    let mut viewport_camera = crate::viewport::Camera::default();
    viewport_camera.frame(&geometry);
    let camera = crate::render::RenderCamera {
        eye: viewport_camera.eye(),
        target: viewport_camera.target,
        up: glam::Vec3::Y,
        fov_y: viewport_camera.fov_y,
        ortho: false,
    };
    let settings = crate::render::RenderSettings {
        width,
        height,
        samples: 4,
        denoise: true,
        texture: None,
        path_trace: false,
        bounces: 4,
        ..crate::render::RenderSettings::default()
    };
    let output = crate::render::render_outputs(&geometry, &camera, &lights, &settings);
    crate::png::write(std::path::Path::new(path), width, height, &output.beauty)
        .map_err(|error| error.to_string())?;
    println!("rendered {path} ({width}x{height})");
    Ok(())
}

/// Shade the SOP geometry Stream already makes: a grid, a box and a sphere,
/// each with its own material, and write the frame as a PNG.
#[cfg(not(target_arch = "wasm32"))]
fn mat_render_sop(path: &str) -> Result<(), String> {
    use crate::graph::Graph as SceneGraph;
    use crate::matrender::{self, Camera};
    use crate::nodes::NodeKind;
    use crate::shader::{self, SurfaceShader};

    let mut scene = SceneGraph::new();
    let grid = scene.add_node(NodeKind::Grid, [0.0, 0.0]);
    let box_node = scene.add_node(NodeKind::Box, [2.0, 0.0]);
    let sphere_node = scene.add_node(NodeKind::Sphere, [4.0, 0.0]);
    let grid_geometry = scene
        .evaluate_node(grid)
        .ok_or_else(|| "the grid did not cook".to_string())?;
    let box_geometry = scene
        .evaluate_node(box_node)
        .ok_or_else(|| "the box did not cook".to_string())?;
    let sphere_geometry = scene
        .evaluate_node(sphere_node)
        .ok_or_else(|| "the sphere did not cook".to_string())?;

    // A checker floor, a metal box and a ceramic sphere. The floor is a real
    // shading graph; the other two are one Principled surface each.
    let checker = SurfaceShader::compile(&shader::Graph::default_graph())?;
    let metal = SurfaceShader::compile(&shader::principled_graph(
        glam::Vec3::new(0.9, 0.62, 0.28),
        0.32,
        0.6,
        1.0,
    ))?;
    let ceramic = SurfaceShader::compile(&shader::principled_graph(
        glam::Vec3::new(0.22, 0.55, 0.62),
        0.3,
        0.0,
        1.0,
    ))?;

    let meshes = vec![
        matrender::mesh_from_geometry(&grid_geometry, checker).transformed(
            glam::Mat4::from_scale_rotation_translation(
                glam::Vec3::new(5.0, 1.0, 5.0),
                glam::Quat::IDENTITY,
                glam::Vec3::new(0.0, -1.0, 0.0),
            ),
        ),
        matrender::mesh_from_geometry(&box_geometry, metal).transformed(
            glam::Mat4::from_scale_rotation_translation(
                glam::Vec3::splat(0.9),
                glam::Quat::from_rotation_y(0.5),
                glam::Vec3::new(-1.1, -0.55, 0.2),
            ),
        ),
        matrender::mesh_from_geometry(&sphere_geometry, ceramic).transformed(
            glam::Mat4::from_scale_rotation_translation(
                glam::Vec3::splat(0.85),
                glam::Quat::IDENTITY,
                glam::Vec3::new(1.1, -0.55, -0.2),
            ),
        ),
    ];
    let camera = Camera {
        eye: glam::Vec3::new(0.6, 2.2, 4.6),
        target: glam::Vec3::new(0.0, -0.4, 0.0),
        up: glam::Vec3::Y,
        fov_y: 42f32.to_radians(),
    };
    let (frame, stats) = matrender::render(
        &meshes,
        &camera,
        &demo_lights(),
        glam::Vec3::splat(0.05),
        640,
        400,
    );
    frame.write_png(std::path::Path::new(path))?;
    println!(
        "MAT SOP render: {} meshes, {} triangles, {}x{}, {:.1} ms",
        stats.materials, stats.triangles, stats.width, stats.height, stats.milliseconds
    );
    println!(
        "MAT SOP centre pixel: {:.3} {:.3} {:.3} -> bytes {} {} {}",
        frame.at(320, 200).x,
        frame.at(320, 200).y,
        frame.at(320, 200).z,
        frame.byte(320, 200, 0),
        frame.byte(320, 200, 1),
        frame.byte(320, 200, 2)
    );
    println!("MAT wrote {path}");
    Ok(())
}

/// A LOP stage with three prims and two materials, shaded the way the stage
/// says: each prim uses the material its `material:binding` names, and a prim
/// with no binding uses the default.
#[cfg(not(target_arch = "wasm32"))]
fn mat_render_stage(path: &str) -> Result<(), String> {
    use crate::lop::{self, LopKind, LopNode};
    use crate::matrender::{self, Camera};
    use crate::shader::{self, SurfaceShader};

    let xform = |id: u32, prim_path: &str, kind: &str, x: f32| LopNode {
        id,
        kind: LopKind::Xform.name().to_string(),
        name: prim_path.to_string(),
        attribute: kind.to_string(),
        inputs: vec![Some(id - 1)],
        values: vec![x, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        ..LopNode::default()
    };
    let material = |id: u32, prim_path: &str, values: Vec<f32>, graph: &str| LopNode {
        id,
        kind: LopKind::Material.name().to_string(),
        name: prim_path.to_string(),
        path: graph.to_string(),
        inputs: vec![Some(id - 1)],
        values,
        ..LopNode::default()
    };
    let assign = |id: u32, material_path: &str, rule: &str| LopNode {
        id,
        kind: LopKind::AssignMaterial.name().to_string(),
        name: material_path.to_string(),
        path: rule.to_string(),
        inputs: vec![Some(id - 1)],
        ..LopNode::default()
    };
    let graph = lop::Graph {
        nodes: vec![
            LopNode {
                id: 1,
                kind: LopKind::Stage.name().to_string(),
                name: "stage".to_string(),
                ..LopNode::default()
            },
            xform(2, "/root/geo/left", "Cube", -2.4),
            xform(3, "/root/geo/middle", "Cube", 0.0),
            xform(4, "/root/geo/right", "Sphere", 2.4),
            material(
                5,
                "/root/materials/metal",
                vec![0.92, 0.66, 0.32, 0.32, 0.6, 1.0, 0.0, 0.0, 0.0, 1.0],
                "",
            ),
            material(
                6,
                "/root/materials/checker",
                vec![0.8, 0.8, 0.8, 0.4, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
                &shader::Graph::default_graph().to_text(),
            ),
            assign(7, "/root/materials/metal", "left"),
            assign(8, "/root/materials/checker", "right"),
        ],
        output: Some(8),
    };
    let stage = lop::eval_graph(&graph, None)?;
    let default = SurfaceShader::fixed(shader::Shaded::diffuse(glam::Vec3::new(0.75, 0.2, 0.22)));
    let (meshes, stage_stats) = matrender::scene_from_stage(&stage, &default);
    let camera = Camera {
        eye: glam::Vec3::new(0.0, 0.6, 7.0),
        target: glam::Vec3::ZERO,
        up: glam::Vec3::Y,
        fov_y: 45f32.to_radians(),
    };
    let (frame, stats) = matrender::render(
        &meshes,
        &camera,
        &demo_lights(),
        glam::Vec3::splat(0.05),
        640,
        400,
    );
    frame.write_png(std::path::Path::new(path))?;
    println!(
        "MAT stage: {} prims, {} shaded, {} materials, {} triangles, {:.1} ms",
        stage_stats.prims,
        stage_stats.shaded,
        stage_stats.materials,
        stats.triangles,
        stats.milliseconds
    );
    let found = matrender::materials_of(&stage);
    println!(
        "MAT materials: {} ({})",
        found.len(),
        found
            .iter()
            .map(|(path, _)| path.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let composed = stage.compose();
    for (prim_path, prim) in &composed {
        let binding = match prim.attributes.get("material:binding") {
            Some(lop::AttrValue::Rel(targets)) => targets.join(","),
            _ => "-".to_string(),
        };
        println!("MAT prim {prim_path} ({}) binding {binding}", prim.kind);
    }
    println!(
        "MAT stage pixels: left {:?} middle {:?} right {:?}",
        frame
            .at(90, 200)
            .to_array()
            .map(|value| (value * 100.0).round() / 100.0),
        frame
            .at(320, 200)
            .to_array()
            .map(|value| (value * 100.0).round() / 100.0),
        frame
            .at(540, 200)
            .to_array()
            .map(|value| (value * 100.0).round() / 100.0)
    );
    println!("MAT wrote {path}");
    Ok(())
}

/// One quad at 512x512 with one Principled surface, three runs, then a 50,000
/// triangle mesh at the same size.
#[cfg(not(target_arch = "wasm32"))]
fn mat_benchmark() {
    use crate::matrender::{self, Camera};
    use crate::shader::{self, SurfaceShader};
    let material = SurfaceShader::compile(&shader::principled_graph(
        glam::Vec3::new(0.6, 0.6, 0.6),
        0.4,
        0.0,
        1.0,
    ))
    .expect("the bench material compiles");
    let camera = Camera {
        eye: glam::Vec3::new(0.0, 0.0, 2.0),
        target: glam::Vec3::ZERO,
        up: glam::Vec3::Y,
        fov_y: 90f32.to_radians(),
    };
    for run in 1..=3 {
        let mesh = matrender::quad(2.0, material.clone());
        let (frame, stats) = matrender::render(
            &[mesh],
            &camera,
            &demo_lights(),
            glam::Vec3::splat(0.05),
            512,
            512,
        );
        println!(
            "MAT quad 512x512 run {run}: {} triangles, 1 material, {:.1} ms, centre {:.3} {:.3} {:.3}",
            stats.triangles,
            stats.milliseconds,
            frame.at(256, 256).x,
            frame.at(256, 256).y,
            frame.at(256, 256).z
        );
    }
    for run in 1..=3 {
        let mesh = matrender::grid_mesh(200, 125, 2.0, 1.25, material.clone());
        let (frame, stats) = matrender::render(
            &[mesh],
            &camera,
            &demo_lights(),
            glam::Vec3::splat(0.05),
            512,
            512,
        );
        println!(
            "MAT 50,000 triangles 512x512 run {run}: {} triangles, {:.1} ms, centre {:.3} {:.3} {:.3}",
            stats.triangles,
            stats.milliseconds,
            frame.at(256, 256).x,
            frame.at(256, 256).y,
            frame.at(256, 256).z
        );
    }
}

/// A ten node COP graph at 1024x1024, then a radius 20 blur at the same size.
/// Three runs of each, so the numbers are not one lucky pass.
#[cfg(not(target_arch = "wasm32"))]
fn cop_benchmark() {
    use crate::cop::{self, CopKind, CopNode, Graph, Settings};
    let node =
        |id: u32, name: &str, kind: CopKind, inputs: Vec<Option<u32>>, values: Vec<f32>| CopNode {
            id,
            kind: kind.name().to_string(),
            name: name.to_string(),
            inputs,
            values: if values.is_empty() {
                kind.defaults()
            } else {
                values
            },
            text: String::new(),
        };
    let graph = Graph {
        nodes: vec![
            node(
                1,
                "ramp",
                CopKind::Ramp,
                vec![],
                vec![0.0, 1.0, 0.0, 0.0, 0.2, 1.0, 0.6, 0.1],
            ),
            node(2, "noise", CopKind::Noise, vec![], vec![0.6, 8.0, 7.0, 1.0]),
            node(
                3,
                "correct",
                CopKind::ColorCorrect,
                vec![Some(2)],
                vec![1.2, 1.1, 1.0, 0.8],
            ),
            node(4, "", CopKind::Blur, vec![Some(1)], vec![2.0]),
            node(
                5,
                "comp",
                CopKind::Composite,
                vec![Some(4), Some(3)],
                vec![0.0, 0.5],
            ),
            node(
                6,
                "",
                CopKind::Transform2D,
                vec![Some(5)],
                vec![12.0, 8.0, 15.0, 0.9, 0.0],
            ),
            node(
                7,
                "",
                CopKind::ColorCorrect,
                vec![Some(6)],
                vec![1.0, 1.0, 1.0, 0.5],
            ),
            node(8, "", CopKind::Blur, vec![Some(7)], vec![3.0]),
            node(
                9,
                "",
                CopKind::Crop,
                vec![Some(8)],
                vec![0.0, 0.0, 0.0, 0.0],
            ),
            node(10, "", CopKind::Switch, vec![Some(9), Some(5)], vec![0.0]),
        ],
        output: Some(10),
    };
    let settings = Settings {
        name: "bench".to_string(),
        width: 1024,
        height: 1024,
    };
    for run in 1..=3 {
        let started = std::time::Instant::now();
        let (image, report) = cop::run(&graph, &settings).expect("cop cook");
        let elapsed = started.elapsed().as_secs_f32() * 1000.0;
        println!(
            "COP run {run}: {} nodes, {} steps, {}x{} at {}x{}: {:.1} ms (cook {:.1} ms), {} planes, {} MB",
            report.nodes,
            report.steps,
            image.width,
            image.height,
            settings.width,
            settings.height,
            elapsed,
            report.milliseconds,
            report.planes.len(),
            image
                .planes
                .iter()
                .map(|plane| plane.samples.len() * 4)
                .sum::<usize>()
                / (1024 * 1024)
        );
    }

    // A radius 20 blur at the same size.
    let blur_graph = Graph {
        nodes: vec![
            node(1, "ramp", CopKind::Ramp, vec![], CopKind::Ramp.defaults()),
            node(2, "", CopKind::Blur, vec![Some(1)], vec![20.0]),
        ],
        output: Some(2),
    };
    for run in 1..=3 {
        let started = std::time::Instant::now();
        let (image, report) = cop::run(&blur_graph, &settings).expect("cop blur");
        let elapsed = started.elapsed().as_secs_f32() * 1000.0;
        println!(
            "COP blur radius 20 run {run}: {}x{}, 4 planes: {:.1} ms (cook {:.1} ms), centre {:.4}",
            image.width,
            image.height,
            elapsed,
            report.milliseconds,
            image.at("R", 512, 512).unwrap_or(0.0)
        );
    }
}

/// A ten node CHOP graph with four channels at 240 samples, cooked at 100
/// frames.
#[cfg(not(target_arch = "wasm32"))]
fn chop_benchmark() {
    use crate::chop::{self, Channel, ChopKind, ChopNode, Graph};
    let node = |id: u32, name: &str, kind: ChopKind, inputs: Vec<Option<u32>>, values: Vec<f32>| {
        ChopNode {
            id,
            kind: kind.name().to_string(),
            name: name.to_string(),
            inputs,
            values: if values.is_empty() {
                kind.defaults()
            } else {
                values
            },
            text: String::new(),
            vex: String::new(),
            channels: String::new(),
        }
    };
    let graph = Graph {
        nodes: vec![
            node(
                1,
                "wave",
                ChopKind::Wave,
                vec![],
                vec![0.0, 1.0, 1.0, 0.0, 0.0],
            ),
            node(
                2,
                "noise",
                ChopKind::Noise,
                vec![],
                vec![0.5, 4.0, 3.0, 0.0],
            ),
            node(
                3,
                "sum",
                ChopKind::Math,
                vec![Some(1), Some(2)],
                vec![0.0, 1.0, 1.0, 0.0, 1.0],
            ),
            node(4, "lagged", ChopKind::Lag, vec![Some(3)], vec![0.1, 1.0]),
            node(5, "rate", ChopKind::Slope, vec![Some(4)], vec![1.0]),
            node(6, "pulse", ChopKind::Trigger, vec![Some(5)], vec![0.5, 2.0]),
            node(7, "", ChopKind::Merge, vec![Some(5), Some(6)], vec![]),
            node(
                8,
                "triangle",
                ChopKind::Wave,
                vec![],
                vec![2.0, 0.8, 2.0, 0.25, 0.0],
            ),
            node(9, "", ChopKind::Merge, vec![Some(7), Some(8)], vec![]),
            node(10, "", ChopKind::Merge, vec![Some(9), Some(1)], vec![]),
        ],
        output: Some(10),
    };
    let settings = chop::Settings {
        name: "bench".to_string(),
        rate: 24.0,
        count: 240,
        fps: 24.0,
        start: 1.0,
    };
    let keys = |_spec: &str| -> Option<crate::anim::Channel> { None };
    let (channels, report) = chop::run(&graph, &settings, &keys).expect("chop cook");
    println!(
        "CHOP {} nodes, {} steps, {} channels at {} samples: {:.2} ms",
        report.nodes,
        report.steps,
        channels.len(),
        channels
            .first()
            .map_or(0, |channel: &Channel| channel.samples.len()),
        report.milliseconds
    );
    let names: Vec<String> = channels
        .iter()
        .map(|channel| format!("{}[{}]", channel.name, channel.samples.len()))
        .collect();
    println!("CHOP channels: {}", names.join(" "));
    println!(
        "CHOP first samples: {}",
        channels
            .iter()
            .map(|channel| format!("{:.4}", channel.samples[0]))
            .collect::<Vec<_>>()
            .join(" ")
    );

    // 100 frames of playback: each frame publishes the channels and reads the
    // sample the timeline asks for.
    let frames: Vec<f32> = (1..=100).map(|frame| frame as f32).collect();
    let start = std::time::Instant::now();
    let mut checksum = 0.0f32;
    for frame in &frames {
        chop::publish("bench", settings.start, settings.fps, channels.clone());
        checksum += chop::channel_value("wave", *frame).unwrap_or(0.0);
    }
    let elapsed = start.elapsed().as_secs_f32() * 1000.0;
    println!(
        "CHOP {} frames: {:.2} ms ({:.3} ms per frame), checksum {:.4}",
        frames.len(),
        elapsed,
        elapsed / frames.len() as f32,
        checksum
    );

    // A cook per frame, which is what a timeline scrub does.
    let start = std::time::Instant::now();
    for frame in &frames {
        let _ = frame;
        chop::run(&graph, &settings, &keys).expect("chop cook");
    }
    let elapsed = start.elapsed().as_secs_f32() * 1000.0;
    println!(
        "CHOP 100 full cooks: {:.2} ms ({:.3} ms per cook)",
        elapsed,
        elapsed / frames.len() as f32
    );
}

/// A VOP graph over 100,000 points: the default two node graph, then an eight
/// node graph with two outputs.
#[cfg(not(target_arch = "wasm32"))]
fn vop_benchmark() {
    use crate::vop::{self, Class, Graph, Settings, VopKind, VopNode, VopOutput};
    let mut geometry = crate::geometry::Geometry::with_capacity(100_000, 0);
    for index in 0..100_000 {
        let column = (index % 400) as f32 / 400.0;
        let row = (index / 400) as f32 / 250.0;
        geometry.add_point(
            glam::Vec3::new(column * 4.0 - 2.0, 0.0, row * 4.0 - 2.0),
            glam::Vec3::Y,
            glam::Vec3::ONE,
            1.0,
        );
    }
    geometry.attributes.floats.insert(
        "amount".to_string(),
        (0..100_000).map(|i| (i % 400) as f32 / 400.0).collect(),
    );
    let settings = Settings {
        name: "bench".to_string(),
        bind: "amount".to_string(),
        class: Class::Point,
    };

    let short = Graph::default_graph();
    let start = std::time::Instant::now();
    let (out, report) = vop::run(&short, &geometry, &settings).expect("vop run");
    let elapsed = start.elapsed();
    println!(
        "VOP {} nodes, {} steps, {} points, {} outputs: {:.2} ms ({:.3} us per point)",
        short.nodes.len(),
        report.steps,
        geometry.point_count(),
        report.outputs.len(),
        elapsed.as_secs_f64() * 1000.0,
        elapsed.as_secs_f64() * 1_000_000.0 / geometry.point_count() as f64
    );
    println!(
        "VOP wrote {} with {} values, first {}",
        out.attributes
            .vectors
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", "),
        out.colors.len(),
        report
            .outputs
            .first()
            .map(|output| output.samples.join(" "))
            .unwrap_or_default()
    );

    // A longer graph: noise, a ramp, arithmetic, a mix and a second output.
    let mut long = Graph {
        nodes: vec![
            VopNode {
                id: 1,
                kind: "Noise".to_string(),
                inputs: vec![None],
                values: VopKind::Noise.defaults(),
                text: Vec::new(),
                pos: [0.0, 0.0],
                name: String::new(),
                subnet: None,
            },
            VopNode {
                id: 2,
                kind: "Ramp".to_string(),
                inputs: vec![Some(1)],
                values: VopKind::Ramp.defaults(),
                text: Vec::new(),
                pos: [0.0, 0.0],
                name: String::new(),
                subnet: None,
            },
            VopNode {
                id: 3,
                kind: "Sin".to_string(),
                inputs: vec![Some(1)],
                values: Vec::new(),
                text: Vec::new(),
                pos: [0.0, 0.0],
                name: String::new(),
                subnet: None,
            },
            VopNode {
                id: 4,
                kind: "Constant".to_string(),
                inputs: vec![],
                values: vec![0.0, 0.25, 0.0, 0.0],
                text: Vec::new(),
                pos: [0.0, 0.0],
                name: String::new(),
                subnet: None,
            },
            VopNode {
                id: 5,
                kind: "Multiply".to_string(),
                inputs: vec![Some(3), Some(4)],
                values: Vec::new(),
                text: Vec::new(),
                pos: [0.0, 0.0],
                name: String::new(),
                subnet: None,
            },
            VopNode {
                id: 6,
                kind: "Add".to_string(),
                inputs: vec![Some(1), Some(5)],
                values: Vec::new(),
                text: Vec::new(),
                pos: [0.0, 0.0],
                name: String::new(),
                subnet: None,
            },
            VopNode {
                id: 7,
                kind: "Length".to_string(),
                inputs: vec![Some(2)],
                values: Vec::new(),
                text: Vec::new(),
                pos: [0.0, 0.0],
                name: String::new(),
                subnet: None,
            },
            VopNode {
                id: 8,
                kind: "Mix".to_string(),
                inputs: vec![Some(2), Some(2), Some(7)],
                values: Vec::new(),
                text: Vec::new(),
                pos: [0.0, 0.0],
                name: String::new(),
                subnet: None,
            },
        ],
        outputs: vec![
            VopOutput {
                name: "Cd".to_string(),
                from: 2,
            },
            VopOutput {
                name: "f@amount".to_string(),
                from: 6,
            },
        ],
    };
    long.nodes.shrink_to_fit();
    let start = std::time::Instant::now();
    let (_, report) = vop::run(&long, &geometry, &settings).expect("vop long run");
    let elapsed = start.elapsed();
    println!(
        "VOP {} nodes, {} steps, {} points, {} outputs: {:.2} ms ({:.3} us per point)",
        long.nodes.len(),
        report.steps,
        geometry.point_count(),
        report.outputs.len(),
        elapsed.as_secs_f64() * 1000.0,
        elapsed.as_secs_f64() * 1_000_000.0 / geometry.point_count() as f64
    );
}

/// A FEM run: the tet build for a box and a sphere, a settling cook, and the
/// same cook with the state written each frame.
#[cfg(not(target_arch = "wasm32"))]
fn fem_benchmark() {
    use crate::fem::{self, Network};
    use glam::Vec3;

    let mut values = vec![crate::nodes::Value::Float(0.0); fem::P_FRAME + 1];
    values[fem::P_NAME] = crate::nodes::Value::Text("bench".to_string());
    values[fem::P_FPS] = crate::nodes::Value::Float(24.0);
    values[fem::P_TET_ON] = crate::nodes::Value::Bool(true);
    values[fem::P_RESOLUTION] = crate::nodes::Value::Int(6);
    values[fem::P_SOURCE] = crate::nodes::Value::Int(0);
    values[fem::P_SIZE] = crate::nodes::Value::Float(1.0);
    values[fem::P_MASS] = crate::nodes::Value::Float(1.0);
    values[fem::P_PIN_ON] = crate::nodes::Value::Bool(false);
    values[fem::P_PIN_GROUP] = crate::nodes::Value::Text("pin".to_string());
    values[fem::P_PIN_RADIUS] = crate::nodes::Value::Float(0.2);
    values[fem::P_GRAVITY_ON] = crate::nodes::Value::Bool(true);
    values[fem::P_GRAVITY] = crate::nodes::Value::Vec3(Vec3::new(0.0, -9.8, 0.0));
    values[fem::P_ELASTIC_ON] = crate::nodes::Value::Bool(true);
    values[fem::P_STIFFNESS] = crate::nodes::Value::Float(100.0);
    values[fem::P_DAMPING] = crate::nodes::Value::Float(0.05);
    values[fem::P_INTEGRATE_ON] = crate::nodes::Value::Bool(true);
    values[fem::P_SUBSTEPS] = crate::nodes::Value::Int(64);
    values[fem::P_COLLIDE_ON] = crate::nodes::Value::Bool(true);
    values[fem::P_FLOOR] = crate::nodes::Value::Float(0.0);
    values[fem::P_RESTITUTION] = crate::nodes::Value::Float(0.1);
    values[fem::P_FRICTION] = crate::nodes::Value::Float(0.5);
    values[fem::P_CACHE] = crate::nodes::Value::Text(String::new());
    values[fem::P_RESUME] = crate::nodes::Value::Bool(false);
    values[fem::P_WRITE] = crate::nodes::Value::Bool(false);
    values[fem::P_FRAME] = crate::nodes::Value::Int(1);
    let network = Network::from_values(&crate::nodes::Values(values));

    for (label, surface) in [
        ("box 1x1x1", crate::geometry::box_mesh(Vec3::splat(1.0), 3)),
        ("sphere r 0.5", crate::geometry::sphere_mesh(0.5, 8)),
    ] {
        let start = std::time::Instant::now();
        let body = network.new_body("bench".to_string(), surface.clone());
        let build = start.elapsed();
        println!(
            "FEM {label}, resolution 6: {} nodes, {} tets, {} surface points in {:.2} ms",
            body.node_count(),
            body.tet_count(),
            surface.point_count(),
            build.as_secs_f64() * 1000.0
        );
    }

    let mut surface = crate::geometry::box_mesh(Vec3::splat(1.0), 3);
    for position in &mut surface.positions {
        position.y += 1.5;
    }
    let start = std::time::Instant::now();
    let cook = fem::cook(&network, &surface, &[], 60).expect("fem cook");
    let settle = start.elapsed();
    println!(
        "FEM 60 frames settling, {} tets, {} substeps per frame: {:.2} ms ({:.3} ms/frame)",
        cook.state.tet_count(),
        cook.state.substeps,
        settle.as_secs_f64() * 1000.0,
        settle.as_secs_f64() * 1000.0 / 60.0
    );

    // The frame the body first comes to rest on the floor.
    let mut settling = network.initial_state(&surface);
    let mut settled = None;
    for frame in 1..=240 {
        network.step(&mut settling, frame, &[]);
        let resting = settling
            .bodies
            .first()
            .is_some_and(|body| body.mean_speed() < 0.05);
        if resting {
            settled = Some(frame);
            break;
        }
    }
    match settled {
        Some(frame) => println!(
            "FEM comes to rest on the floor after {frame} frames ({:.2} s at 24 fps)",
            frame as f32 / 24.0
        ),
        None => println!("FEM does not come to rest within 240 frames"),
    }

    if let Some(body) = cook.state.bodies.first() {
        let mut stiff = network.clone();
        for node in &mut stiff.nodes {
            if let crate::fem::FemNode::Elastic(settings) = node {
                settings.mu = 1000.0;
            }
        }
        println!(
            "FEM substeps per frame at 24 fps: {} at stiffness 100, {} at 1000",
            network.stable_substeps(body),
            stiff.stable_substeps(body)
        );
    }

    let directory = std::env::temp_dir().join("stream-fem-bench");
    let _ = std::fs::remove_dir_all(&directory);
    let mut writing = network.clone();
    writing.cache = directory.to_string_lossy().to_string();
    writing.write = true;
    let start = std::time::Instant::now();
    let cook = fem::cook(&writing, &surface, &[], 60).expect("fem state cook");
    let saved = start.elapsed();
    let bytes: u64 = std::fs::read_dir(&directory)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.metadata().ok())
                .map(|meta| meta.len())
                .sum()
        })
        .unwrap_or(0);
    println!(
        "FEM state files: {} frames, {:.2} MB in {:.0} ms ({:.3} MB per file)",
        cook.stepped + 1,
        bytes as f64 / 1e6,
        saved.as_secs_f64() * 1000.0,
        bytes as f64 / 1e6 / (cook.stepped + 1) as f64
    );
    let _ = std::fs::remove_dir_all(&directory);
}

/// A ripple cook, cache write and cache read, and a VEX point pass over the
/// same grid. The VEX pass is a speed reference, not the same algorithm.
#[cfg(not(target_arch = "wasm32"))]
fn sim_benchmark() {
    use crate::nodes::{Value, Values};
    let params = Values(vec![
        Value::Float(2.0),
        Value::Int(256),
        Value::Float(4.0),
        Value::Float(4.0),
        Value::Float(0.985),
        Value::Float(0.25),
        Value::Float(1.0),
        Value::Bool(false),
    ]);
    let start = std::time::Instant::now();
    let geometry = sim::ripple(None, &params);
    let ripple_time = start.elapsed();
    println!(
        "Ripple 256x256: {} points, {} ms",
        geometry.point_count(),
        ripple_time.as_millis()
    );

    let directory = std::env::temp_dir().join("stream-sim-bench");
    let _ = std::fs::remove_dir_all(&directory);
    let start = std::time::Instant::now();
    cache::file_cache(&geometry, directory.to_str().unwrap(), 1, 0, true).expect("cache write");
    let write_time = start.elapsed();
    let start = std::time::Instant::now();
    cache::file_cache(&geometry, directory.to_str().unwrap(), 1, 0, false).expect("cache read");
    let read_time = start.elapsed();
    let bytes = std::fs::metadata(directory.join("sim.0001.sim"))
        .map(|meta| meta.len())
        .unwrap_or(0);
    println!(
        "Cache write: {:.1} MB in {} ms; read: {} ms",
        bytes as f64 / 1e6,
        write_time.as_millis(),
        read_time.as_millis()
    );
    let _ = std::fs::remove_dir_all(&directory);

    let start = std::time::Instant::now();
    let _ = vex::run_mode(
        "@P.y += sin(@P.x * 8.0) * 0.01;",
        &geometry,
        vex::RunMode::Points,
    )
    .expect("VEX point pass");
    println!(
        "VEX point pass over the same {} points: {} ms (reference only)",
        geometry.point_count(),
        start.elapsed().as_millis()
    );
}

/// The hundred-thousand-point Python and VEX comparison.
#[cfg(not(target_arch = "wasm32"))]
fn python_benchmark() {
    use glam::Vec3;
    const COUNT: usize = 100_000;
    let mut geometry = geometry::Geometry::with_capacity(COUNT, 0);
    for index in 0..COUNT {
        let x = index as f32 * 0.001;
        geometry.positions.push(Vec3::new(x, 0.0, 0.0));
        geometry.colors.push(Vec3::ONE);
        geometry.normals.push(Vec3::Y);
    }
    let python_source = "geo = hou.pwd().geometry()
for point in geo.points():
    p = point.position()
    point.setPosition((p[0], p[1] + 0.25, p[2]))
";
    let start = std::time::Instant::now();
    match python::run_sop(python_source, &geometry) {
        Ok(out) => {
            let elapsed = start.elapsed();
            println!(
                "Python benchmark: {} points, {} ms ({:.1} ns/point)",
                out.point_count(),
                elapsed.as_millis(),
                elapsed.as_secs_f64() * 1e9 / COUNT as f64
            );
        }
        Err(error) => {
            eprintln!("Python benchmark failed: {error}");
            std::process::exit(1);
        }
    }
    let start = std::time::Instant::now();
    match vex::run_mode("@P.y += 0.25;", &geometry, vex::RunMode::Points) {
        Ok(out) => {
            let elapsed = start.elapsed();
            println!(
                "VEX benchmark: {} points, {} ms ({:.1} ns/point)",
                out.point_count(),
                elapsed.as_millis(),
                elapsed.as_secs_f64() * 1e9 / COUNT as f64
            );
        }
        Err(error) => {
            eprintln!("VEX benchmark failed: {error}");
            std::process::exit(1);
        }
    }
}

/// Print the compiled register bytecode for a VEX snippet, file or stdin.
#[cfg(not(target_arch = "wasm32"))]
fn vex_compile_mode(source: &str) -> Result<(), String> {
    let text = if source == "-" {
        let mut buffer = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut buffer)
            .map_err(|error| format!("could not read VEX source from stdin: {error}"))?;
        buffer
    } else if !source.contains('\n') {
        let path = std::path::Path::new(source);
        if path.is_file() {
            std::fs::read_to_string(path)
                .map_err(|error| format!("could not read {}: {error}", path.display()))?
        } else {
            source.to_string()
        }
    } else {
        source.to_string()
    };
    match vex::disassemble(&text) {
        Ok(disassembly) => {
            print!("{disassembly}");
            Ok(())
        }
        Err(error) => Err(format!("VEX compile failed: {error}")),
    }
}

/// Time one loop with a geometry query on the interpreter and the bytecode
/// machine, using the same input geometry and checking both outputs match.
#[cfg(not(target_arch = "wasm32"))]
fn vex_compare_benchmark() -> Result<(), String> {
    use glam::Vec3;
    const SIDE: usize = 64;
    const COUNT: usize = SIDE * SIDE;
    const LOOP: usize = 128;
    const RUNS: usize = 3;
    let mut geometry = geometry::Geometry::with_capacity(COUNT, 0);
    geometry.positions.reserve(COUNT);
    geometry.colors.reserve(COUNT);
    geometry.normals.reserve(COUNT);
    for z in 0..SIDE {
        for x in 0..SIDE {
            let position = Vec3::new(x as f32 / SIDE as f32, 0.0, z as f32 / SIDE as f32);
            geometry.positions.push(position);
            geometry.colors.push(Vec3::ONE);
            geometry.normals.push(Vec3::Y);
        }
    }
    let source = format!(
        "float total = 0;\nfor (int i = 0; i < {LOOP}; i++) {{\n    int j = (ptnum * 131 + i * 7919) % numpt;\n    vector p = point(0, \"P\", j);\n    total += distance(p, @P);\n}}\n@Cd = {{total * 0.001, @P.x, @P.z}};\n"
    );
    vex::compile(&source).map_err(|error| format!("VEX compare snippet failed: {error}"))?;
    let run = |enabled: bool| -> Result<(geometry::Geometry, std::time::Duration), String> {
        vex::set_bytecode_enabled(enabled);
        let start = std::time::Instant::now();
        let result = vex::run_mode(&source, &geometry, vex::RunMode::Points)
            .map(|out| (out, start.elapsed()));
        vex::clear_bytecode_override();
        result.map_err(|error| format!("VEX compare run failed: {error}"))
    };
    // Warm both engines once so compile and allocator state do not skew the runs.
    let _ = run(false)?;
    let _ = run(true)?;
    let mut interpreter_times = Vec::new();
    let mut bytecode_times = Vec::new();
    let mut interpreter_out = None;
    let mut bytecode_out = None;
    for _ in 0..RUNS {
        let (out, elapsed) = run(false)?;
        interpreter_times.push(elapsed);
        interpreter_out = Some(out);
        let (out, elapsed) = run(true)?;
        bytecode_times.push(elapsed);
        bytecode_out = Some(out);
    }
    let interpreter_out = interpreter_out.expect("runs");
    let bytecode_out = bytecode_out.expect("runs");
    let same_positions = interpreter_out.positions == bytecode_out.positions;
    let same_colors = interpreter_out.colors == bytecode_out.colors;
    let best_interpreter = *interpreter_times.iter().min().expect("runs");
    let best_bytecode = *bytecode_times.iter().min().expect("runs");
    let best_interpreter_ms = best_interpreter.as_secs_f64() * 1000.0;
    let best_bytecode_ms = best_bytecode.as_secs_f64() * 1000.0;
    println!(
        "VEX compare: {COUNT} points, {LOOP} loop iterations, point(0, \"P\", j) query each iteration"
    );
    println!(
        "  interpreter: {:.2} ms (best of {RUNS})",
        best_interpreter_ms
    );
    println!("  bytecode:    {:.2} ms (best of {RUNS})", best_bytecode_ms);
    if best_bytecode_ms > 0.0 {
        println!(
            "  speedup:     {:.2}x",
            best_interpreter_ms / best_bytecode_ms
        );
    }
    println!(
        "  outputs match: positions={}, colors={}",
        if same_positions { "yes" } else { "NO" },
        if same_colors { "yes" } else { "NO" }
    );
    if !same_positions || !same_colors {
        return Err("VEX compare failed: bytecode output differs from the interpreter".to_string());
    }
    Ok(())
}

/// A reproducible micro-benchmark for the VEX interpreter: one million points,
/// a noise displacement and a colour write. Run with `--vex-bench` in release.
#[cfg(not(target_arch = "wasm32"))]
fn vex_benchmark() {
    use glam::Vec3;
    const SIDE: usize = 1000;
    const COUNT: usize = SIDE * SIDE;
    let mut geometry = geometry::Geometry::with_capacity(COUNT, 0);
    geometry.positions.reserve(COUNT);
    geometry.colors.reserve(COUNT);
    geometry.normals.reserve(COUNT);
    for z in 0..SIDE {
        for x in 0..SIDE {
            let position = Vec3::new(x as f32 / SIDE as f32, 0.0, z as f32 / SIDE as f32);
            geometry.positions.push(position);
            geometry.colors.push(Vec3::ONE);
            geometry.normals.push(Vec3::Y);
        }
    }
    let source = "float n = noise(@P * 0.25);
@P.y += n * 0.5;
@Cd = {n, @P.y * 0.1 + 0.5, 1.0 - n};
";
    let start = std::time::Instant::now();
    match vex::compile(source) {
        Ok(_) => println!(
            "VEX compile: {} us for the snippet; later cooks reuse the tree",
            start.elapsed().as_micros()
        ),
        Err(error) => {
            eprintln!("VEX benchmark snippet failed to compile: {error}");
            std::process::exit(1);
        }
    }
    let start = std::time::Instant::now();
    match vex::run_mode(source, &geometry, vex::RunMode::Points) {
        Ok(out) => {
            let elapsed = start.elapsed();
            println!(
                "VEX benchmark: {} points, {} ms ({:.1} ns/point)",
                out.positions.len(),
                elapsed.as_millis(),
                elapsed.as_secs_f64() * 1e9 / COUNT as f64
            );
        }
        Err(error) => {
            eprintln!("VEX benchmark failed: {error}");
            std::process::exit(1);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_cook(args: &[String]) -> Result<(), String> {
    let mut file = None;
    let mut frame = 1.0f32;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--frame" => {
                if let Some(value) = args.get(index + 1).and_then(|value| value.parse().ok()) {
                    frame = value;
                }
                index += 2;
            }
            _ => {
                if file.is_none() {
                    file = Some(std::path::PathBuf::from(&args[index]));
                }
                index += 1;
            }
        }
    }
    let file = file.ok_or_else(|| "cook: missing scene file".to_string())?;
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("cook: could not read {}: {error}", file.display()))?;
    let (mut graph, playback) =
        crate::graph::Graph::from_scene_json(&text).map_err(|error| format!("cook: {error}"))?;
    graph.set_playback(playback);
    graph.set_frame(frame);
    let geometry = graph
        .evaluate()
        .ok_or_else(|| "cook: the display node produced no geometry".to_string())?;
    println!(
        "points {} prims {}",
        geometry.point_count(),
        geometry.prim_count()
    );
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_pick(args: &[String]) -> Result<(), String> {
    let mut file = None;
    let mut frame = 1.0f32;
    let mut at = None;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--frame" => {
                if let Some(value) = args.get(index + 1).and_then(|value| value.parse().ok()) {
                    frame = value;
                }
                index += 2;
            }
            "--at" => {
                if index + 3 >= args.len() {
                    return Err("pick: --at needs x y z".to_string());
                }
                let x = args[index + 1]
                    .parse::<f32>()
                    .map_err(|_| "pick: bad x".to_string())?;
                let y = args[index + 2]
                    .parse::<f32>()
                    .map_err(|_| "pick: bad y".to_string())?;
                let z = args[index + 3]
                    .parse::<f32>()
                    .map_err(|_| "pick: bad z".to_string())?;
                at = Some(glam::Vec3::new(x, y, z));
                index += 4;
            }
            _ => {
                if file.is_none() {
                    file = Some(std::path::PathBuf::from(&args[index]));
                }
                index += 1;
            }
        }
    }
    let file = file.ok_or_else(|| "pick: missing scene file".to_string())?;
    let at = at.ok_or_else(|| "pick: missing --at x y z".to_string())?;
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("pick: could not read {}: {error}", file.display()))?;
    let (mut graph, playback) =
        crate::graph::Graph::from_scene_json(&text).map_err(|error| format!("pick: {error}"))?;
    graph.set_playback(playback);
    graph.set_frame(frame);
    let geometry = graph
        .evaluate()
        .ok_or_else(|| "pick: the display node produced no geometry".to_string())?;
    if let Some(prim) = crate::viewport::Viewport::pick_primitive_at(&geometry, at) {
        println!("prim {prim}");
    } else {
        println!("prim none");
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_export(args: &[String]) -> Result<(), String> {
    let mut file = None;
    let mut frame = 1.0f32;
    let mut obj = None;
    let mut usda = None;
    let mut gltf = None;
    let mut bgeo = None;
    let mut ply = None;
    let mut pcf = None;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--frame" => {
                if let Some(value) = args.get(index + 1).and_then(|value| value.parse().ok()) {
                    frame = value;
                }
                index += 2;
            }
            "--obj" => {
                obj = args.get(index + 1).cloned();
                index += 2;
            }
            "--usda" => {
                usda = args.get(index + 1).cloned();
                index += 2;
            }
            "--gltf" => {
                gltf = args.get(index + 1).cloned();
                index += 2;
            }
            "--bgeo" => {
                bgeo = args.get(index + 1).cloned();
                index += 2;
            }
            "--ply" => {
                ply = args.get(index + 1).cloned();
                index += 2;
            }
            "--pcf" => {
                pcf = args.get(index + 1).cloned();
                index += 2;
            }
            _ => {
                if file.is_none() {
                    file = Some(std::path::PathBuf::from(&args[index]));
                }
                index += 1;
            }
        }
    }
    let file = file.ok_or_else(|| "export: missing scene file".to_string())?;
    if obj.is_none()
        && usda.is_none()
        && gltf.is_none()
        && bgeo.is_none()
        && ply.is_none()
        && pcf.is_none()
    {
        return Err("export: need --obj, --usda, --gltf, --bgeo, --ply or --pcf".to_string());
    }
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("export: could not read {}: {error}", file.display()))?;
    let (mut graph, playback) =
        crate::graph::Graph::from_scene_json(&text).map_err(|error| format!("export: {error}"))?;
    graph.set_playback(playback);
    graph.set_frame(frame);
    if let Some(path) = &obj {
        let geometry = graph
            .evaluate()
            .ok_or_else(|| "export: the display node produced no geometry".to_string())?;
        let mut out = String::new();
        for point in &geometry.positions {
            out.push_str(&format!("v {} {} {}\n", point.x, point.y, point.z));
        }
        for triangle in geometry.indices.chunks(3) {
            out.push_str(&format!(
                "f {} {} {}\n",
                triangle[0] + 1,
                triangle[1] + 1,
                triangle[2] + 1
            ));
        }
        std::fs::write(path, out)
            .map_err(|error| format!("export: could not write {}: {error}", path))?;
        println!("wrote {path}");
    }
    if let Some(path) = &usda {
        crate::headless::export_usd(&file, std::path::Path::new(path), frame)
            .map_err(|error| format!("export: {error}"))?;
    }
    if let Some(path) = &gltf {
        let geometry = graph
            .evaluate()
            .ok_or_else(|| "export: the display node produced no geometry".to_string())?;
        let material = graph
            .active_material_values(frame)
            .map(|values| crate::shader_export::material_from_values(&values))
            .map(|material| crate::shader_export::gltf_material(&material))
            .transpose()
            .map_err(|error| format!("export: {error}"))?;
        write_gltf_file(std::path::Path::new(path), &geometry, material.as_ref())?;
        println!("wrote {path}");
    }
    if let Some(path) = &bgeo {
        let geometry = graph
            .evaluate()
            .ok_or_else(|| "export: the display node produced no geometry".to_string())?;
        let path = std::path::Path::new(path);
        crate::bgeo::write_path(path, &geometry).map_err(|error| format!("export: {error}"))?;
        println!("wrote {}", path.display());
    }
    if let Some(path) = &ply {
        let geometry = graph
            .evaluate()
            .ok_or_else(|| "export: the display node produced no geometry".to_string())?;
        let cloud = crate::pointcloud::PointCloud::from_geometry(&geometry);
        let bytes = crate::pointcloud::write_ply(&cloud, crate::pointcloud::PlyFormat::Binary)
            .map_err(|error| format!("export: {error}"))?;
        std::fs::write(path, bytes)
            .map_err(|error| format!("export: could not write {path}: {error}"))?;
        println!("wrote {path}");
    }
    if let Some(path) = &pcf {
        let geometry = graph
            .evaluate()
            .ok_or_else(|| "export: the display node produced no geometry".to_string())?;
        let cloud = crate::pointcloud::PointCloud::from_geometry(&geometry);
        let bytes =
            crate::pointcloud::write_pcf(&cloud).map_err(|error| format!("export: {error}"))?;
        std::fs::write(path, bytes)
            .map_err(|error| format!("export: could not write {path}: {error}"))?;
        println!("wrote {path}");
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn write_gltf_file(
    path: &std::path::Path,
    geometry: &crate::geometry::Geometry,
    material: Option<&crate::geometry_types::GltfMaterial>,
) -> Result<(), String> {
    let binary = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("glb"));
    // A UV Bake result writes one PNG per tile beside the model and the glTF
    // references one texture set per tile. A .gltf uses external PNG URIs;
    // a .glb embeds the same PNG bytes in its binary buffer.
    let pngs = crate::uv_bake::write_baked_pngs(geometry, path)?;
    let effective: Option<crate::geometry_types::GltfMaterial> = match (&geometry.baked, pngs) {
        (Some(baked), names) => {
            let names = names.as_deref().filter(|_| !binary);
            Some(crate::uv_bake::tiled_material(baked, names, material))
        }
        (None, _) => material.map(|existing| {
            // Only a real UDIM layout replicates the material per tile; UVs
            // outside 0..1 on an ordinary layout stay a single tiled material.
            if existing.tiles.is_empty()
                && let Some(layout) = crate::sop_uv::udim_layout(geometry)
                && layout.tiles.len() > 1
            {
                crate::uv_bake::tiled_material_from_base(existing, &layout.tiles)
            } else {
                existing.clone()
            }
        }),
    };
    let material = effective.as_ref();
    if binary {
        let bytes = crate::geometry_types::gltf_glb_with(geometry, material)
            .map_err(|error| format!("export: {error}"))?;
        std::fs::write(path, bytes)
            .map_err(|error| format!("export: could not write {}: {error}", path.display()))
    } else {
        let json = crate::geometry_types::gltf_json_with(geometry, material)
            .map_err(|error| format!("export: {error}"))?;
        std::fs::write(path, json)
            .map_err(|error| format!("export: could not write {}: {error}", path.display()))
    }
}

/// `stream shader export [scene.json] --mtlx out.mtlx [--gltf out.glb]`.
#[cfg(not(target_arch = "wasm32"))]
fn cli_shader(args: &[String]) -> Result<(), String> {
    let mut scene: Option<std::path::PathBuf> = None;
    let mut mtlx: Option<std::path::PathBuf> = None;
    let mut gltf: Option<std::path::PathBuf> = None;
    let mut net: Option<String> = None;
    let mut frame = 1.0f32;
    let mut index = 1;
    if args.get(1).map(String::as_str) == Some("export") {
        index = 2;
    }
    while index < args.len() {
        match args[index].as_str() {
            "--mtlx" => {
                mtlx = args.get(index + 1).map(std::path::PathBuf::from);
                index += 2;
            }
            "--gltf" | "--glb" => {
                gltf = args.get(index + 1).map(std::path::PathBuf::from);
                index += 2;
            }
            "--net" => {
                net = args.get(index + 1).cloned();
                index += 2;
            }
            "--frame" => {
                if let Some(value) = args.get(index + 1).and_then(|value| value.parse().ok()) {
                    frame = value;
                }
                index += 2;
            }
            _ => {
                if scene.is_none() {
                    scene = Some(std::path::PathBuf::from(&args[index]));
                }
                index += 1;
            }
        }
    }
    if mtlx.is_none() && gltf.is_none() {
        return Err(
            "shader export: need --mtlx out.mtlx or --gltf out.gltf|out.glb (and optionally a scene.json)"
                .to_string(),
        );
    }
    let mut graph = None;
    let values = if let Some(file) = &scene {
        let text = std::fs::read_to_string(file)
            .map_err(|error| format!("shader: could not read {}: {error}", file.display()))?;
        let (mut loaded, playback) = crate::graph::Graph::from_scene_json(&text)
            .map_err(|error| format!("shader: {error}"))?;
        loaded.set_playback(playback);
        loaded.set_frame(frame);
        let explicit = net.as_ref().and_then(|title| {
            loaded.nodes().into_iter().find(|id| {
                loaded.node(*id).is_some_and(|node| {
                    node.kind == crate::nodes::NodeKind::MatNetwork && node.title == *title
                })
            })
        });
        let chosen = explicit
            .and_then(|id| loaded.node(id).map(|node| node.resolved(frame)))
            .or_else(|| loaded.active_material_values(frame))
            .or_else(|| {
                loaded.nodes().into_iter().find_map(|id| {
                    loaded.node(id).and_then(|node| {
                        (node.kind == crate::nodes::NodeKind::MatNetwork)
                            .then(|| node.resolved(frame))
                    })
                })
            })
            .ok_or_else(|| "shader: the scene has no Material Network node".to_string())?;
        graph = Some(loaded);
        chosen
    } else {
        crate::nodes::defaults(crate::nodes::NodeKind::MatNetwork)
    };
    if values.iv(crate::shader::P_TYPE) == 2
        && let Ok(vop_graph) = crate::vop::Graph::parse(&values.string(crate::shader::P_GRAPH))
    {
        let problems = vop_graph.texture_problems();
        if !problems.is_empty() {
            return Err(format!("shader: {}", problems.join("; ")));
        }
    }
    if let Some(path) = &mtlx {
        let base = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
        let xml = crate::shader_export::export_mtlx(&values, base)
            .map_err(|error| format!("shader: {error}"))?;
        std::fs::write(path, xml)
            .map_err(|error| format!("shader: could not write {}: {error}", path.display()))?;
        println!("wrote {}", path.display());
    }
    if let Some(path) = &gltf {
        let loaded = graph
            .as_mut()
            .ok_or_else(|| "shader: --gltf needs a scene.json with a display node".to_string())?;
        let geometry = loaded
            .evaluate()
            .ok_or_else(|| "shader: the display node produced no geometry".to_string())?;
        let material = crate::shader_export::material_from_values(&values);
        let material = crate::shader_export::gltf_material(&material)
            .map_err(|error| format!("shader: {error}"))?;
        write_gltf_file(path, &geometry, Some(&material))?;
        println!("wrote {}", path.display());
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn find_node_by_path(graph: &crate::graph::Graph, path: &str) -> Option<crate::graph::NodeId> {
    let name = path.rsplit('/').next().unwrap_or(path);
    graph.nodes().into_iter().find(|&id| {
        graph
            .node(id)
            .map(|node| node.title == name)
            .unwrap_or(false)
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_bundle(args: &[String]) -> Result<(), String> {
    let mut file = None;
    let mut list = false;
    let mut members: Option<String> = None;
    let mut add: Option<String> = None;
    let mut pattern = String::new();
    let mut nodes: Vec<String> = Vec::new();
    let mut remove: Option<String> = None;
    let mut save = false;
    let mut positional: Option<String> = None;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--list" => {
                list = true;
                index += 1;
            }
            "--members" => {
                members = args.get(index + 1).cloned();
                index += 2;
            }
            "--add" | "--set" => {
                add = args.get(index + 1).cloned();
                index += 2;
            }
            "--pattern" => {
                pattern = args.get(index + 1).cloned().unwrap_or_default();
                index += 2;
            }
            "--nodes" => {
                nodes = args
                    .get(index + 1)
                    .map(|value| {
                        value
                            .split(',')
                            .map(str::trim)
                            .filter(|name| !name.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                index += 2;
            }
            "--remove" => {
                remove = args.get(index + 1).cloned();
                index += 2;
            }
            "--save" => {
                save = true;
                index += 1;
            }
            other => {
                if file.is_none() {
                    file = Some(std::path::PathBuf::from(other));
                } else if positional.is_none() && !other.starts_with("--") {
                    positional = Some(other.to_string());
                }
                index += 1;
            }
        }
    }
    let file = file.ok_or_else(|| "bundle: missing scene file".to_string())?;
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("bundle: could not read {}: {error}", file.display()))?;
    let (mut graph, playback) =
        crate::graph::Graph::from_scene_json(&text).map_err(|error| format!("bundle: {error}"))?;
    let mut changed = false;
    if let Some(name) = &add {
        if name.trim().is_empty() {
            return Err("bundle: --add needs a name".to_string());
        }
        if graph.set_bundle(name, &pattern, nodes.clone()) {
            changed = true;
        }
    }
    if let Some(name) = &remove {
        if graph.remove_bundle(name) {
            changed = true;
        } else {
            return Err(format!("bundle: no bundle named {name}"));
        }
    }
    if save && changed {
        let serialized = graph
            .to_scene_json(&playback)
            .map_err(|error| format!("bundle: {error}"))?;
        std::fs::write(&file, serialized)
            .map_err(|error| format!("bundle: could not write {}: {error}", file.display()))?;
    }
    let show = members.or(positional);
    if let Some(name) = show {
        if graph.bundle(&name).is_none() {
            return Err(format!("bundle: no bundle named {name}"));
        }
        for title in graph.bundle_member_titles(&name) {
            println!("{title}");
        }
        return Ok(());
    }
    if changed && !list {
        if let Some(name) = &add {
            let titles = graph.bundle_member_titles(name);
            let bundle = graph.bundle(name).cloned().unwrap_or_default();
            println!(
                "{}bundle {} pattern={:?} nodes={} [{}]",
                if save { "saved " } else { "" },
                name,
                bundle.pattern,
                titles.len(),
                titles.join(", ")
            );
        }
        if let Some(name) = &remove {
            println!("{}removed bundle {name}", if save { "saved " } else { "" });
        }
    }
    for bundle in &graph.bundles {
        let titles = graph.bundle_member_titles(&bundle.name);
        println!(
            "bundle {} pattern={:?} members={} [{}]",
            bundle.name,
            bundle.pattern,
            titles.len(),
            titles.join(", ")
        );
    }
    if graph.has_selection_state() {
        let selected: Vec<String> = graph
            .selection()
            .iter()
            .filter_map(|id| graph.node(*id).map(|node| node.title.clone()))
            .collect();
        println!("selection: [{}]", selected.join(", "));
    }
    Ok(())
}

/// Format a TOP cook as lines shared by the CLI and MCP.
#[cfg(not(target_arch = "wasm32"))]
fn top_report_text(title: &str, cook: &crate::top::Cook) -> String {
    let counts = cook.counts();
    let mut lines = vec![
        format!(
            "TOP {title}: {} items, {} output items, {} nodes in {:.1} ms (order {:.1} ms), {} ran, {} workers",
            cook.items.len(),
            cook.output_items().len(),
            cook.nodes,
            cook.cook_ms,
            cook.order_ms,
            cook.ran,
            cook.workers
        ),
        format!(
            "TOP states: waiting {} cooking {} done {} failed {} cached {} skipped {}",
            counts[0], counts[1], counts[2], counts[3], counts[4], counts[5]
        ),
    ];
    if let Some(path) = &cook.log_path {
        lines.push(format!("TOP log: {}", path.display()));
    }
    for item in &cook.items {
        let attrs: Vec<String> = item
            .attributes
            .iter()
            .filter(|(name, _)| name.as_str() != "os" && name.as_str() != "frame")
            .map(|(name, value)| format!("{name}={}", value.as_text()))
            .collect();
        let files: Vec<String> = item
            .files
            .iter()
            .map(|file| {
                std::path::Path::new(file)
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| file.clone())
            })
            .collect();
        lines.push(format!(
            "TOP item {:3} {:8} frame {:>4} partition {} index {} node {} attrs [{}] files [{}]",
            item.id,
            item.state.name(),
            item.frame,
            item.partition,
            item.index,
            item.node,
            attrs.join(" "),
            files.join(" ")
        ));
    }
    lines.join("\n")
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_top(args: &[String]) -> Result<(), String> {
    let mut file: Option<std::path::PathBuf> = None;
    let mut net: Option<String> = None;
    let mut workers: usize = 1;
    let mut cache: Option<String> = None;
    let mut log: Option<String> = None;
    let mut plan = false;
    let mut frame: Option<f32> = None;
    let mut index = 1;
    if args.get(1).map(String::as_str) == Some("cook") {
        index = 2;
    } else if args
        .get(1)
        .is_some_and(|arg| !arg.starts_with('-') && arg != "plan")
    {
        // `stream top cook scene.json` is the documented form; accept
        // `stream top scene.json` as a plan-style shorthand too.
        plan = true;
    }
    while index < args.len() {
        match args[index].as_str() {
            "--net" | "--network" => {
                net = args.get(index + 1).cloned();
                index += 2;
            }
            "--workers" | "-j" => {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| "top: --workers needs a number".to_string())?;
                workers = value
                    .parse::<usize>()
                    .map_err(|_| format!("top: bad worker count {value:?}"))?
                    .clamp(1, 64);
                index += 2;
            }
            "--cache" | "--cache-dir" | "--cook-cache" => {
                cache = args.get(index + 1).cloned();
                index += 2;
            }
            "--log" => {
                log = args.get(index + 1).cloned();
                index += 2;
            }
            "--frame" => {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| "top: --frame needs a frame".to_string())?;
                frame = Some(
                    value
                        .parse()
                        .map_err(|_| format!("top: bad frame {value:?}"))?,
                );
                index += 2;
            }
            "--plan" => {
                plan = true;
                index += 1;
            }
            "plan" if index == 1 => {
                plan = true;
                index += 1;
            }
            other => {
                if file.is_none() {
                    file = Some(std::path::PathBuf::from(other));
                }
                index += 1;
            }
        }
    }
    let file = file.ok_or_else(|| "top: missing scene file".to_string())?;
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("top: could not read {}: {error}", file.display()))?;
    let (mut graph, playback) =
        crate::graph::Graph::from_scene_json(&text).map_err(|error| format!("top: {error}"))?;
    graph.set_frame(frame.unwrap_or(playback.frame));
    let id = graph
        .top_network(net.as_deref())
        .ok_or_else(|| match &net {
            Some(name) => format!("top: no TOP Network named {name}"),
            None => "top: the scene has no TOP Network".to_string(),
        })?;
    let title = graph
        .node(id)
        .map(|node| node.title.clone())
        .unwrap_or_default();
    let cache_path = cache.map(std::path::PathBuf::from).unwrap_or_default();
    let mut options = if plan {
        crate::top::Options::plan(cache_path)
    } else {
        crate::top::Options::run(cache_path)
    }
    .workers(workers);
    if let Some(log) = log {
        options = options.log(log);
    }
    let cook = graph
        .top_cook_at(id, &options)
        .map_err(|error| format!("top: {error}"))?;
    println!("{}", top_report_text(&title, &cook));
    Ok(())
}

/// Check that an export target `node.parameter[.x|.y|.z]` names a real node
/// and parameter in the scene.
#[cfg(not(target_arch = "wasm32"))]
fn validate_chop_target(graph: &crate::graph::Graph, target: &str) -> Result<(), String> {
    graph
        .chop_export_target(target)
        .map(|_| ())
        .map_err(|error| format!("chop: {error}"))
}

/// Format a COP cook as lines shared by the CLI and MCP.
#[cfg(not(target_arch = "wasm32"))]
fn cop_report_text(title: &str, report: &crate::cop::Report) -> String {
    let mut lines = vec![format!(
        "COP {title}: {}x{} {} {} nodes, {} steps, {:.1} ms",
        report.width,
        report.height,
        report.depth.name(),
        report.nodes,
        report.steps,
        report.milliseconds
    )];
    for plane in &report.planes {
        lines.push(format!(
            "COP plane {} {:.3} - {:.3} mean {:.3}",
            plane.name, plane.min, plane.max, plane.mean
        ));
    }
    for write in &report.writes {
        lines.push(format!("COP wrote {write}"));
    }
    lines.join("\n")
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_cop(args: &[String]) -> Result<(), String> {
    let mut file: Option<String> = None;
    let mut net: Option<String> = None;
    let mut out: Option<String> = None;
    let mut frame: Option<f32> = None;
    let mut index = 1;
    if args.get(1).map(String::as_str) == Some("cook") {
        index = 2;
    }
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--net" => {
                index += 1;
                net = Some(
                    args.get(index)
                        .ok_or_else(|| "cop: --net needs a network name".to_string())?
                        .clone(),
                );
            }
            "--out" => {
                index += 1;
                out = Some(
                    args.get(index)
                        .ok_or_else(|| "cop: --out needs a PNG path".to_string())?
                        .clone(),
                );
            }
            "--frame" => {
                index += 1;
                let text = args
                    .get(index)
                    .ok_or_else(|| "cop: --frame needs a number".to_string())?;
                frame = Some(
                    text.parse::<f32>()
                        .map_err(|_| format!("cop: --frame needs a number, got {text}"))?,
                );
            }
            other if other.starts_with('-') => {
                return Err(format!("cop: unknown option {other}"));
            }
            other => {
                if file.is_some() {
                    return Err(format!("cop: unexpected argument {other}"));
                }
                file = Some(other.to_string());
            }
        }
        index += 1;
    }
    let file = file.ok_or_else(|| "cop: missing scene file".to_string())?;
    if !std::path::Path::new(&file).exists() {
        return Err(format!("cop: missing scene file {file}"));
    }
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("cop: could not read {file}: {error}"))?;
    let (mut graph, playback) =
        crate::graph::Graph::from_scene_json(&text).map_err(|error| format!("cop: {error}"))?;
    graph.set_frame(frame.unwrap_or(playback.frame));
    let id = graph
        .cop_network(net.as_deref())
        .ok_or_else(|| match &net {
            Some(name) => format!("cop: no COP Network named {name}"),
            None => "cop: the scene has no COP Network".to_string(),
        })?;
    let title = graph
        .node(id)
        .map(|node| node.title.clone())
        .unwrap_or_default();
    let (image, report) = graph
        .cop_cook_at(id)
        .map_err(|error| format!("cop: {error}"))?;
    println!("{}", cop_report_text(&title, &report));
    if let Some(out) = out {
        crate::cop::write_png(std::path::Path::new(&out), &image)
            .map_err(|error| format!("cop: {error}"))?;
        println!("COP wrote {out}");
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_chop(args: &[String]) -> Result<(), String> {
    let mut file = None;
    let mut net: Option<String> = None;
    let mut list = false;
    let mut eval: Option<f32> = None;
    let mut channel: Option<String> = None;
    let mut export: Option<String> = None;
    let mut unexport: Option<String> = None;
    let mut bake: Option<String> = None;
    let mut interp = crate::anim::Interpolation::Linear;
    let mut save = false;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--net" | "--network" => {
                net = args.get(index + 1).cloned();
                index += 2;
            }
            "--list" => {
                list = true;
                index += 1;
            }
            "--eval" => {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| "chop: --eval needs a frame".to_string())?;
                eval = Some(
                    value
                        .parse()
                        .map_err(|_| format!("chop: bad frame {value:?}"))?,
                );
                index += 2;
            }
            "--frame" => {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| "chop: --frame needs a frame".to_string())?;
                let frame: f32 = value
                    .parse()
                    .map_err(|_| format!("chop: bad frame {value:?}"))?;
                eval = Some(frame);
                index += 2;
            }
            "--channel" => {
                channel = args.get(index + 1).cloned();
                index += 2;
            }
            "--export" => {
                export = args.get(index + 1).cloned();
                index += 2;
            }
            "--unexport" | "--remove-export" => {
                unexport = args.get(index + 1).cloned();
                index += 2;
            }
            "--bake" => {
                bake = args.get(index + 1).cloned();
                index += 2;
            }
            "--interp" => {
                let value = args.get(index + 1).ok_or_else(|| {
                    "chop: --interp needs smooth, linear, hold or bezier".to_string()
                })?;
                interp = crate::anim::Interpolation::from_label(value).ok_or_else(|| {
                    format!(
                        "chop: unknown interpolation {value:?}; use smooth, linear, hold or bezier"
                    )
                })?;
                index += 2;
            }
            "--save" => {
                save = true;
                index += 1;
            }
            other => {
                if file.is_none() {
                    file = Some(std::path::PathBuf::from(other));
                }
                index += 1;
            }
        }
    }
    let file = file.ok_or_else(|| "chop: missing scene file".to_string())?;
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("chop: could not read {}: {error}", file.display()))?;
    let (mut graph, playback) =
        crate::graph::Graph::from_scene_json(&text).map_err(|error| format!("chop: {error}"))?;
    let id = graph
        .chop_network(net.as_deref())
        .ok_or_else(|| match &net {
            Some(name) => format!("chop: no CHOP Network named {name}"),
            None => "chop: the scene has no CHOP Network".to_string(),
        })?;
    let title = graph
        .node(id)
        .map(|node| node.title.clone())
        .unwrap_or_default();
    if let Some(target) = &export {
        validate_chop_target(&graph, target)?;
        graph.set_chop_export(id, target, channel.as_deref())?;
    }
    if let Some(target) = &unexport {
        let removed = graph.remove_chop_exports(id, target)?;
        println!("removed {removed} export(s) from {title}");
    }
    graph.set_frame(playback.frame);
    if let Some(target) = &bake {
        let (keys, components) = graph
            .bake_chop_channel(id, channel.as_deref(), target, interp)
            .map_err(|error| format!("chop: {error}"))?;
        println!(
            "baked {keys} {} into {target} ({components} channel{}, {})",
            if keys == 1 { "key" } else { "keys" },
            if components == 1 { "" } else { "s" },
            interp.label()
        );
    }
    let frame = eval.unwrap_or(playback.frame);
    let (settings, channels, report) = graph
        .chop_run_at(id, frame)
        .map_err(|error| format!("chop: {error}"))?;
    if let Some(target) = &export {
        let wanted = target.trim().to_ascii_lowercase();
        if let Some(binding) = report
            .export_targets
            .iter()
            .find(|binding| binding.target_text().to_ascii_lowercase() == wanted)
        {
            println!(
                "exported {} <- channel {} on {}",
                binding.target_text(),
                binding.channel,
                title
            );
        }
    }
    for binding in &report.export_targets {
        println!(
            "export {} channel {} value {:.6}",
            binding.target_text(),
            binding.channel,
            binding.at_frame(frame)
        );
    }
    if list || (eval.is_none() && export.is_none() && unexport.is_none()) {
        println!(
            "chop {} ({}) frame {:.0}: {} channels, {} samples at {:.0} Hz, {:.0} fps",
            title,
            settings.name,
            frame,
            channels.len(),
            channels.first().map_or(0, |channel| channel.samples.len()),
            settings.rate,
            settings.fps
        );
        for item in &channels {
            let low = item.samples.iter().copied().fold(f32::INFINITY, f32::min);
            let high = item
                .samples
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max);
            println!(
                "  {}  {} samples  {:.0} Hz  range {:.4} .. {:.4}  value {:.6}",
                item.name,
                item.samples.len(),
                item.rate,
                if low.is_finite() { low } else { 0.0 },
                if high.is_finite() { high } else { 0.0 },
                item.at_frame(frame, settings.start, settings.fps)
            );
        }
    }
    if let Some(frame) = eval {
        println!("chop {} frame {:.0}", title, frame);
        for item in &channels {
            if let Some(wanted) = &channel
                && !item.name.eq_ignore_ascii_case(wanted.trim())
            {
                continue;
            }
            println!(
                "{} = {:.6}",
                item.name,
                item.at_frame(frame, settings.start, settings.fps)
            );
        }
    }
    if save {
        let serialized = graph
            .to_scene_json(&playback)
            .map_err(|error| format!("chop: {error}"))?;
        std::fs::write(&file, serialized)
            .map_err(|error| format!("chop: could not write {}: {error}", file.display()))?;
        println!("saved {}", file.display());
    }
    Ok(())
}

/// `stream vellum`: solve the Vellum cloth with stitches, tearing, plasticity
/// and self-collision, and print a one-line readback.
#[cfg(not(target_arch = "wasm32"))]
fn cli_vellum(args: &[String]) -> Result<(), String> {
    use crate::nodes::{Value, Values};
    use glam::Vec3;
    let mut time = 0.5f32;
    let mut gravity = -9.8f32;
    let mut stiffness = 0.8f32;
    let mut iterations = 4i32;
    let mut pin = "border".to_string();
    let mut floor = 0.0f32;
    let mut damping = 0.02f32;
    let mut stitch_a = String::new();
    let mut stitch_b = String::new();
    let mut stitch_strength = 0.8f32;
    let mut stitch_distance = 0.15f32;
    let mut tear = 0.0f32;
    let mut plasticity = 0.0f32;
    let mut plastic_falloff = 0.5f32;
    let mut self_collision = false;
    let mut self_thickness = 0.03f32;
    let mut self_skip = 0.02f32;
    let mut pull = Vec3::ZERO;
    let mut substeps = 4i32;
    let mut steps: Option<usize> = None;
    let parse = |value: &str, flag: &str| -> Result<f32, String> {
        value
            .parse()
            .map_err(|_| format!("vellum: {flag} needs a number, got {value:?}"))
    };
    let mut index = 1;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("vellum: {flag} needs a value"))?;
        match flag {
            "--time" => time = parse(value, flag)?,
            "--gravity" => gravity = parse(value, flag)?,
            "--stiffness" => stiffness = parse(value, flag)?,
            "--iterations" => iterations = parse(value, flag)?.round() as i32,
            "--pin" | "--pin-group" => pin = value.clone(),
            "--floor" => floor = parse(value, flag)?,
            "--damping" => damping = parse(value, flag)?,
            "--stitch-a" => stitch_a = value.clone(),
            "--stitch-b" => stitch_b = value.clone(),
            "--stitch-strength" => stitch_strength = parse(value, flag)?,
            "--stitch-distance" => stitch_distance = parse(value, flag)?,
            "--tear" => tear = parse(value, flag)?,
            "--plasticity" => plasticity = parse(value, flag)?,
            "--plastic-falloff" => plastic_falloff = parse(value, flag)?,
            "--self-collision" => {
                self_collision = match value.as_str() {
                    "1" | "true" | "on" | "yes" => true,
                    "0" | "false" | "off" | "no" => false,
                    other => {
                        return Err(format!(
                            "vellum: --self-collision needs on or off, got {other:?}"
                        ));
                    }
                }
            }
            "--self-thickness" => self_thickness = parse(value, flag)?,
            "--self-skip" => self_skip = parse(value, flag)?,
            "--substeps" => substeps = parse(value, flag)?.round() as i32,
            "--pull" => {
                let parts: Vec<f32> = value
                    .split(',')
                    .map(|part| part.trim().parse::<f32>())
                    .collect::<Result<Vec<f32>, _>>()
                    .map_err(|_| format!("vellum: --pull needs X,Y,Z, got {value:?}"))?;
                if parts.len() != 3 {
                    return Err(format!("vellum: --pull needs X,Y,Z, got {value:?}"));
                }
                pull = Vec3::new(parts[0], parts[1], parts[2]);
            }
            "--steps" => {
                steps = Some(parse(value, flag)?.round().max(0.0) as usize);
            }
            other => return Err(format!("vellum: unknown flag {other}")),
        }
        index += 2;
    }
    let values = Values(vec![
        Value::Float(time),
        Value::Float(gravity),
        Value::Float(stiffness),
        Value::Int(iterations),
        Value::Text(pin),
        Value::Float(floor),
        Value::Float(damping),
        Value::Bool(false),
        Value::Text(stitch_a),
        Value::Text(stitch_b),
        Value::Float(stitch_strength),
        Value::Float(stitch_distance),
        Value::Float(tear),
        Value::Float(plasticity),
        Value::Float(plastic_falloff),
        Value::Bool(self_collision),
        Value::Float(self_thickness),
        Value::Float(self_skip),
        Value::Int(substeps),
    ]);
    let mut config = crate::sim::VellumConfig::from_values(&values);
    config.external = pull;
    let count = steps.unwrap_or_else(|| (time * 60.0).ceil().clamp(0.0, 240.0) as usize);
    let out = crate::sim::vellum_solve(None, &config, count);
    let detail = |name: &str| -> f32 {
        out.detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first().copied())
            .unwrap_or(0.0)
    };
    let torn = out
        .groups
        .points
        .get("tear")
        .map(|points| points.len())
        .unwrap_or(0);
    println!(
        "vellum: steps {count} points {} links {:.0} stitches {:.0} broken {:.0} broken_stitches {:.0} tear_points {torn} collisions {:.0} rest_scale {:.3} stiffness {:.3}",
        out.point_count(),
        detail("vellum_links"),
        detail("vellum_stitches"),
        detail("vellum_broken"),
        detail("vellum_broken_stitches"),
        detail("vellum_self_collisions"),
        detail("vellum_plastic_rest_scale"),
        detail("vellum_stiffness"),
    );
    Ok(())
}

/// One-line FLIP readback shared by `stream flip` and the MCP tool.
#[cfg(not(target_arch = "wasm32"))]
fn flip_summary(
    out: &crate::geometry::Geometry,
    values: &crate::nodes::Values,
    cache: &str,
) -> String {
    let detail = |name: &str| -> f32 {
        out.detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first().copied())
            .unwrap_or(0.0)
    };
    format!(
        "flip: frame {:.0} particles {} separation {:.3} grid {} viscosity {:.3} surface_tension {:.3} substeps {} reseed {} vorticity {:.3} flip_ratio {:.3} foam {} spray {} bubble {} divergence {:.4} from_cache {} stepped {} cache {cache}",
        detail("flip_frame"),
        detail("flip_particles") as i64,
        values.f(crate::flip::F_SEPARATION),
        values.iv(crate::flip::F_GRID),
        values.f(crate::flip::F_VISCOSITY),
        values.f(crate::flip::F_SURFACE_TENSION),
        values.iv(crate::flip::F_SUBSTEPS),
        if values.bv(crate::flip::F_RESEED) {
            1
        } else {
            0
        },
        values.f(crate::flip::F_VORTICITY),
        values.f(crate::flip::F_FLIP),
        detail("flip_foam_count") as i64,
        detail("flip_spray_count") as i64,
        detail("flip_bubble_count") as i64,
        detail("flip_divergence"),
        detail("flip_from_cache") as i64,
        detail("flip_stepped") as i64,
    )
}

/// One-line Pyro readback shared by `stream pyro` and the MCP tool.
#[cfg(not(target_arch = "wasm32"))]
fn pyro_summary(out: &crate::geometry::Geometry) -> String {
    let detail = |name: &str| -> f32 {
        out.detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first().copied())
            .unwrap_or(0.0)
    };
    let source = out
        .detail_attributes
        .strings
        .get("pyro_source")
        .and_then(|values| values.first())
        .cloned()
        .unwrap_or_else(|| "none".to_string());
    format!(
        "pyro: frame {:.0} density {:.4} temperature {:.4} fuel {:.4} burning {} active_blocks {} active_cells {} dense_cells {} peak_y {:.3} source {source}",
        detail("pyro_frame"),
        detail("pyro_density"),
        detail("pyro_temperature"),
        detail("pyro_fuel"),
        detail("pyro_burning_cells") as i64,
        detail("pyro_active_blocks") as i64,
        detail("pyro_active_cells") as i64,
        detail("pyro_dense_cells") as i64,
        detail("pyro_peak_y"),
    )
}

/// Parse "X,Y,Z" into a vector for the FLIP and Pyro CLIs.
#[cfg(not(target_arch = "wasm32"))]
fn cli_vec3(value: &str, command: &str, flag: &str) -> Result<glam::Vec3, String> {
    let parts: Vec<f32> = value
        .split(',')
        .map(|part| part.trim().parse::<f32>())
        .collect::<Result<Vec<f32>, _>>()
        .map_err(|_| format!("{command}: {flag} needs X,Y,Z, got {value:?}"))?;
    if parts.len() != 3 {
        return Err(format!("{command}: {flag} needs X,Y,Z, got {value:?}"));
    }
    Ok(glam::Vec3::new(parts[0], parts[1], parts[2]))
}

/// Parse an on/off value for the FLIP and Pyro CLIs.
#[cfg(not(target_arch = "wasm32"))]
fn cli_toggle(value: &str, command: &str, flag: &str) -> Result<bool, String> {
    match value {
        "1" | "true" | "on" | "yes" => Ok(true),
        "0" | "false" | "off" | "no" => Ok(false),
        other => Err(format!("{command}: {flag} needs on or off, got {other:?}")),
    }
}

/// `stream flip`: solve the FLIP/PIC hybrid fluid, optionally writing or
/// playing back the per-frame cache, and print a one-line readback.
#[cfg(not(target_arch = "wasm32"))]
fn cli_flip(args: &[String]) -> Result<(), String> {
    use crate::nodes::{Value, Values};
    use glam::Vec3;
    let mut frame = 24.0f32;
    let mut separation = 0.11f32;
    let mut grid = 24i32;
    let mut gravity = -9.8f32;
    let mut viscosity = 0.08f32;
    let mut surface_tension = 0.12f32;
    let mut substeps = 2i32;
    let mut reseed = true;
    let mut vorticity = 0.3f32;
    let mut flip_ratio = 0.95f32;
    let mut container = Vec3::new(2.4, 2.4, 2.4);
    let mut start = 1i32;
    let mut end = 48i32;
    let mut fps = 24.0f32;
    let mut seed = 1i32;
    let mut cache = "stream_flip_cache".to_string();
    let mut write = false;
    let mut read = true;
    let mut open_top = true;
    let mut input_path: Option<String> = None;
    let parse = |value: &str, flag: &str| -> Result<f32, String> {
        value
            .parse()
            .map_err(|_| format!("flip: {flag} needs a number, got {value:?}"))
    };
    let mut index = 1;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("flip: {flag} needs a value"))?;
        match flag {
            "--frame" => frame = parse(value, flag)?,
            "--separation" => separation = parse(value, flag)?,
            "--grid" => grid = parse(value, flag)?.round() as i32,
            "--gravity" => gravity = parse(value, flag)?,
            "--viscosity" => viscosity = parse(value, flag)?,
            "--surface-tension" => surface_tension = parse(value, flag)?,
            "--substeps" => substeps = parse(value, flag)?.round() as i32,
            "--reseed" => reseed = cli_toggle(value, "flip", flag)?,
            "--vorticity" => vorticity = parse(value, flag)?,
            "--flip" | "--flip-ratio" => flip_ratio = parse(value, flag)?,
            "--container" => container = cli_vec3(value, "flip", flag)?,
            "--start" => start = parse(value, flag)?.round() as i32,
            "--end" => end = parse(value, flag)?.round() as i32,
            "--fps" => fps = parse(value, flag)?,
            "--seed" => seed = parse(value, flag)?.round() as i32,
            "--cache" => cache = value.clone(),
            "--write" => write = cli_toggle(value, "flip", flag)?,
            "--read" => read = cli_toggle(value, "flip", flag)?,
            "--open-top" => open_top = cli_toggle(value, "flip", flag)?,
            "--input" => input_path = Some(value.clone()),
            other => return Err(format!("flip: unknown flag {other}")),
        }
        index += 2;
    }
    let input = match &input_path {
        Some(path) => Some(
            crate::import::load_path(path)
                .map_err(|error| format!("flip: cannot read {path}: {error}"))?,
        ),
        None => None,
    };
    let values = Values(vec![
        Value::Float(frame),
        Value::Float(separation),
        Value::Int(grid),
        Value::Float(gravity),
        Value::Float(viscosity),
        Value::Float(surface_tension),
        Value::Int(substeps),
        Value::Bool(reseed),
        Value::Float(vorticity),
        Value::Float(flip_ratio),
        Value::Vec3(container),
        Value::Int(start),
        Value::Int(end),
        Value::Float(fps),
        Value::Int(seed),
        Value::Text(cache.clone()),
        Value::Bool(write),
        Value::Bool(read),
        Value::Bool(open_top),
    ]);
    let out = crate::flip::solve_geometry(input.as_ref(), &values);
    if let Some(error) = crate::flip::last_error() {
        return Err(format!("flip: {error}"));
    }
    println!("{}", flip_summary(&out, &values, &cache));
    Ok(())
}

/// One-line Ocean readback shared by `stream ocean` and the MCP tool.
#[cfg(not(target_arch = "wasm32"))]
fn ocean_summary(
    spectrum: &crate::geometry::Geometry,
    surface: &crate::geometry::Geometry,
) -> String {
    let value = |geometry: &crate::geometry::Geometry, name: &str| -> f32 {
        geometry
            .detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first().copied())
            .unwrap_or(0.0)
    };
    let preset = spectrum
        .detail_attributes
        .strings
        .get("ocean_preset_name")
        .and_then(|values| values.first())
        .cloned()
        .unwrap_or_else(|| "Custom".to_string());
    format!(
        "ocean: preset {preset} components {} wind {:.1} m/s direction {:.0} deg wave_scale {:.2} choppiness {:.2} significant_height {:.3} m peak_period {:.2} s peak_wavelength {:.2} m foam_threshold {:.2} frame {:.0} particles {} triangles {} foam_vertices {} foam_coverage {:.3} foam_mean {:.3} stepped {}",
        value(spectrum, "ocean_components") as i64,
        value(spectrum, "ocean_wind_speed"),
        value(spectrum, "ocean_wind_direction"),
        value(spectrum, "ocean_wave_scale"),
        value(spectrum, "ocean_choppiness"),
        value(spectrum, "ocean_significant_height"),
        value(spectrum, "ocean_peak_period"),
        value(spectrum, "ocean_peak_wavelength"),
        value(spectrum, "ocean_foam_threshold"),
        value(surface, "ocean_frame"),
        value(surface, "ocean_particles") as i64,
        value(surface, "ocean_triangles") as i64,
        value(surface, "ocean_foam_vertices") as i64,
        value(surface, "ocean_foam_coverage"),
        value(surface, "ocean_foam_mean"),
        value(surface, "ocean_stepped") as i64,
    )
}

/// Map a preset name or index to the Ocean Spectrum Preset choice.
#[cfg(not(target_arch = "wasm32"))]
fn ocean_preset_index(name: &str) -> Option<usize> {
    match name.trim().to_ascii_lowercase().as_str() {
        "calm" | "0" => Some(0),
        "swell" | "1" => Some(1),
        "storm" | "2" => Some(2),
        "custom" | "3" => Some(3),
        _ => None,
    }
}

/// Build the Ocean Spectrum values from the named preset and controls.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
fn ocean_spectrum_values(
    preset: Option<usize>,
    shaping_given: bool,
    wind_speed: f32,
    wind_direction: f32,
    wave_scale: f32,
    choppiness: f32,
    seed: i32,
    resolution: i32,
    foam_threshold: f32,
    gravity: f32,
    spread: f32,
) -> crate::nodes::Values {
    use crate::nodes::{Value, Values};
    // A shaping control without a preset means Custom, so the control counts.
    let preset = preset.unwrap_or(if shaping_given { 3 } else { 1 });
    Values(vec![
        Value::Enum(preset),
        Value::Float(wind_speed),
        Value::Float(wind_direction),
        Value::Float(wave_scale),
        Value::Float(choppiness),
        Value::Int(seed),
        Value::Int(resolution),
        Value::Float(foam_threshold),
        Value::Float(gravity),
        Value::Float(spread),
    ])
}

/// `stream ocean`: evaluate an Ocean Spectrum, solve the FLIP-driven ocean
/// surface and print a one-line readback.
#[cfg(not(target_arch = "wasm32"))]
fn cli_ocean(args: &[String]) -> Result<(), String> {
    use crate::nodes::{Value, Values};
    use glam::Vec3;
    let mut preset: Option<usize> = None;
    let mut shaping_given = false;
    let mut wind_speed = 8.0f32;
    let mut wind_direction = 30.0f32;
    let mut wave_scale = 1.0f32;
    let mut choppiness = 0.6f32;
    let mut seed = 1i32;
    let mut resolution = 128i32;
    let mut foam_threshold = 0.35f32;
    let mut gravity = 9.81f32;
    let mut spread = 45.0f32;
    let mut frame = 24.0f32;
    let mut start = 1i32;
    let mut end = 40i32;
    let mut fps = 24.0f32;
    let mut container = Vec3::new(4.6, 2.0, 3.0);
    let mut fill = 1.0f32;
    let mut separation = 0.17f32;
    let mut grid = 24i32;
    let mut substeps = 2i32;
    let mut tank_gravity = -9.8f32;
    let mut wave_height = 1.0f32;
    let mut forcing = 1.0f32;
    let mut foam_amount = 1.0f32;
    let mut voxel = 0.10f32;
    let mut threshold = 0.25f32;
    let mut smooth = 2i32;
    let mut viscosity = 0.03f32;
    let mut solver_seed = 1i32;
    let mut save_scene: Option<String> = None;
    let parse = |value: &str, flag: &str| -> Result<f32, String> {
        value
            .parse()
            .map_err(|_| format!("ocean: {flag} needs a number, got {value:?}"))
    };
    let mut index = 1;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("ocean: {flag} needs a value"))?;
        match flag {
            "--preset" => {
                preset = Some(ocean_preset_index(value).ok_or_else(|| {
                    format!("ocean: --preset needs calm, swell, storm or custom, got {value:?}")
                })?);
            }
            "--wind-speed" => {
                wind_speed = parse(value, flag)?;
                shaping_given = true;
            }
            "--wind-direction" => wind_direction = parse(value, flag)?,
            "--wave-scale" => {
                wave_scale = parse(value, flag)?;
                shaping_given = true;
            }
            "--choppiness" => {
                choppiness = parse(value, flag)?;
                shaping_given = true;
            }
            "--seed" => seed = parse(value, flag)?.round() as i32,
            "--resolution" => resolution = parse(value, flag)?.round() as i32,
            "--foam-threshold" => {
                foam_threshold = parse(value, flag)?;
                shaping_given = true;
            }
            "--gravity" => gravity = parse(value, flag)?,
            "--spread" | "--directional-spread" => {
                spread = parse(value, flag)?;
                shaping_given = true;
            }
            "--frame" => frame = parse(value, flag)?,
            "--start" => start = parse(value, flag)?.round() as i32,
            "--end" => end = parse(value, flag)?.round() as i32,
            "--fps" => fps = parse(value, flag)?,
            "--container" => container = cli_vec3(value, "ocean", flag)?,
            "--fill" | "--fill-depth" => fill = parse(value, flag)?,
            "--separation" => separation = parse(value, flag)?,
            "--grid" => grid = parse(value, flag)?.round() as i32,
            "--substeps" => substeps = parse(value, flag)?.round() as i32,
            "--tank-gravity" => tank_gravity = parse(value, flag)?,
            "--wave-height" => wave_height = parse(value, flag)?,
            "--forcing" | "--wind-forcing" => forcing = parse(value, flag)?,
            "--foam" | "--foam-amount" => foam_amount = parse(value, flag)?,
            "--voxel" => voxel = parse(value, flag)?,
            "--threshold" => threshold = parse(value, flag)?,
            "--smooth" => smooth = parse(value, flag)?.round() as i32,
            "--viscosity" => viscosity = parse(value, flag)?,
            "--solver-seed" => solver_seed = parse(value, flag)?.round() as i32,
            "--save-scene" => save_scene = Some(value.clone()),
            other => return Err(format!("ocean: unknown flag {other}")),
        }
        index += 2;
    }
    let spectrum_values = ocean_spectrum_values(
        preset,
        shaping_given,
        wind_speed,
        wind_direction,
        wave_scale,
        choppiness,
        seed,
        resolution,
        foam_threshold,
        gravity,
        spread,
    );
    let surface_values = Values(vec![
        Value::Float(frame),
        Value::Int(start),
        Value::Int(end),
        Value::Float(fps),
        Value::Vec3(container),
        Value::Float(fill),
        Value::Float(separation),
        Value::Int(grid),
        Value::Int(substeps),
        Value::Float(tank_gravity),
        Value::Float(wave_height),
        Value::Float(forcing),
        Value::Float(foam_amount),
        Value::Float(voxel),
        Value::Float(threshold),
        Value::Int(smooth),
        Value::Float(viscosity),
        Value::Int(solver_seed),
        Value::Bool(false),
    ]);
    if let Some(path) = &save_scene {
        // Write the same two-node graph as a scene the app can open or
        // `stream --render` can render at a frame.
        let mut graph = crate::graph::Graph::new();
        let spectrum_node = graph.add_node(crate::nodes::NodeKind::OceanSpectrum, [0.0, 0.0]);
        let surface_node = graph.add_node(crate::nodes::NodeKind::OceanSurface, [230.0, 0.0]);
        if let Some(node) = graph.node_mut(spectrum_node) {
            node.title = "ocean_spectrum".to_string();
            node.params = spectrum_values.clone();
        }
        if let Some(node) = graph.node_mut(surface_node) {
            node.title = "ocean_surface".to_string();
            node.params = surface_values.clone();
        }
        graph.connect(spectrum_node, surface_node, 0);
        graph.set_display(Some(surface_node));
        let playback = crate::anim::Playback {
            start: 1.0,
            end: end.max(start) as f32,
            fps,
            frame: frame.clamp(start as f32, end.max(start) as f32),
        };
        let text = graph
            .to_scene_json(&playback)
            .map_err(|error| format!("ocean: cannot write {path}: {error}"))?;
        std::fs::write(path, text)
            .map_err(|error| format!("ocean: cannot write {path}: {error}"))?;
    }
    let spectrum = crate::ocean::spectrum_geometry(&spectrum_values);
    let surface = crate::ocean::surface_geometry(Some(&spectrum), &surface_values);
    if let Some(error) = crate::ocean::last_error() {
        return Err(format!("ocean: {error}"));
    }
    println!("{}", ocean_summary(&spectrum, &surface));
    Ok(())
}

/// The MCP `stream_ocean_sim` tool: evaluate a spectrum, solve the FLIP
/// ocean surface and return the one-line readback or an error.
#[cfg(not(target_arch = "wasm32"))]
fn mcp_ocean(arguments: &serde_json::Value) -> (String, bool) {
    use crate::nodes::{Value, Values};
    let number = |name: &str, fallback: f32| {
        arguments
            .get(name)
            .and_then(|value| value.as_f64())
            .map(|value| value as f32)
            .unwrap_or(fallback)
    };
    let integer = |name: &str, fallback: i32| {
        arguments
            .get(name)
            .and_then(|value| value.as_f64())
            .map(|value| value.round() as i32)
            .unwrap_or(fallback)
    };
    let flag = |name: &str, fallback: bool| {
        arguments
            .get(name)
            .and_then(|value| value.as_bool())
            .unwrap_or(fallback)
    };
    let vector = |name: &str, fallback: glam::Vec3| {
        arguments
            .get(name)
            .and_then(|value| value.as_str())
            .unwrap_or("")
            .split(',')
            .filter_map(|part| part.trim().parse::<f32>().ok())
            .collect::<Vec<f32>>()
            .try_into()
            .ok()
            .map(|parts: [f32; 3]| glam::Vec3::new(parts[0], parts[1], parts[2]))
            .unwrap_or(fallback)
    };
    let preset = match arguments.get("preset").and_then(|value| value.as_str()) {
        Some(name) => match ocean_preset_index(name) {
            Some(index) => Some(index),
            None => {
                return (
                    format!("ocean: preset needs calm, swell, storm or custom, got {name:?}"),
                    true,
                );
            }
        },
        None => None,
    };
    let shaping_given = [
        "wind_speed",
        "wave_scale",
        "choppiness",
        "foam_threshold",
        "spread",
    ]
    .iter()
    .any(|name| arguments.get(*name).is_some());
    let spectrum_values = ocean_spectrum_values(
        preset,
        shaping_given,
        number("wind_speed", 8.0),
        number("wind_direction", 30.0),
        number("wave_scale", 1.0),
        number("choppiness", 0.6),
        integer("seed", 1),
        integer("resolution", 128),
        number("foam_threshold", 0.35),
        number("gravity", 9.81),
        number("spread", 45.0),
    );
    let spectrum = crate::ocean::spectrum_geometry(&spectrum_values);
    let values = Values(vec![
        Value::Float(number("frame", 24.0)),
        Value::Int(integer("start", 1)),
        Value::Int(integer("end", 40)),
        Value::Float(number("fps", 24.0)),
        Value::Vec3(vector("container", glam::Vec3::new(4.6, 2.0, 3.0))),
        Value::Float(number("fill", 1.0)),
        Value::Float(number("separation", 0.17)),
        Value::Int(integer("grid", 24)),
        Value::Int(integer("substeps", 2)),
        Value::Float(number("tank_gravity", -9.8)),
        Value::Float(number("wave_height", 1.0)),
        Value::Float(number("forcing", 1.0)),
        Value::Float(number("foam", 1.0)),
        Value::Float(number("voxel", 0.10)),
        Value::Float(number("threshold", 0.25)),
        Value::Int(integer("smooth", 2)),
        Value::Float(number("viscosity", 0.03)),
        Value::Int(integer("solver_seed", 1)),
        Value::Bool(flag("manual_time", false)),
    ]);
    let surface = crate::ocean::surface_geometry(Some(&spectrum), &values);
    match crate::ocean::last_error() {
        Some(error) => (format!("ocean: {error}"), true),
        None => (ocean_summary(&spectrum, &surface), false),
    }
}

/// `stream pyro`: solve the sparse smoke and fire simulation and print a
/// one-line readback of the density, temperature, fuel and active blocks.
#[cfg(not(target_arch = "wasm32"))]
fn cli_pyro(args: &[String]) -> Result<(), String> {
    use crate::nodes::{Value, Values};
    use glam::Vec3;
    let mut frame = 24.0f32;
    let mut voxel = 0.14f32;
    let mut container = Vec3::new(2.0, 3.0, 2.0);
    let mut buoyancy = 4.0f32;
    let mut dissipation = 0.4f32;
    let mut cooling = 1.2f32;
    let mut turbulence = 1.0f32;
    let mut turbulence_freq = 1.6f32;
    let mut fuel = 1.0f32;
    let mut burn_temp = 1.2f32;
    let mut burn_rate = 2.0f32;
    let mut divergence = 12i32;
    let mut wind = Vec3::ZERO;
    let mut source_radius = 0.35f32;
    let mut start = 1i32;
    let mut end = 48i32;
    let mut fps = 24.0f32;
    let mut substeps = 2i32;
    let mut seed = 1i32;
    let mut source_path: Option<String> = None;
    let parse = |value: &str, flag: &str| -> Result<f32, String> {
        value
            .parse()
            .map_err(|_| format!("pyro: {flag} needs a number, got {value:?}"))
    };
    let mut index = 1;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("pyro: {flag} needs a value"))?;
        match flag {
            "--frame" => frame = parse(value, flag)?,
            "--voxel" => voxel = parse(value, flag)?,
            "--container" => container = cli_vec3(value, "pyro", flag)?,
            "--buoyancy" => buoyancy = parse(value, flag)?,
            "--dissipation" => dissipation = parse(value, flag)?,
            "--cooling" => cooling = parse(value, flag)?,
            "--turbulence" => turbulence = parse(value, flag)?,
            "--turbulence-freq" => turbulence_freq = parse(value, flag)?,
            "--fuel" => fuel = parse(value, flag)?,
            "--burn-temp" => burn_temp = parse(value, flag)?,
            "--burn-rate" => burn_rate = parse(value, flag)?,
            "--divergence" => divergence = parse(value, flag)?.round() as i32,
            "--wind" => wind = cli_vec3(value, "pyro", flag)?,
            "--source-radius" => source_radius = parse(value, flag)?,
            "--start" => start = parse(value, flag)?.round() as i32,
            "--end" => end = parse(value, flag)?.round() as i32,
            "--fps" => fps = parse(value, flag)?,
            "--substeps" => substeps = parse(value, flag)?.round() as i32,
            "--seed" => seed = parse(value, flag)?.round() as i32,
            "--source" => source_path = Some(value.clone()),
            other => return Err(format!("pyro: unknown flag {other}")),
        }
        index += 2;
    }
    let source = match &source_path {
        Some(path) => Some(
            crate::import::load_path(path)
                .map_err(|error| format!("pyro: cannot read {path}: {error}"))?,
        ),
        None => None,
    };
    let values = Values(vec![
        Value::Float(frame),
        Value::Float(voxel),
        Value::Vec3(container),
        Value::Float(buoyancy),
        Value::Float(dissipation),
        Value::Float(cooling),
        Value::Float(turbulence),
        Value::Float(turbulence_freq),
        Value::Float(fuel),
        Value::Float(burn_temp),
        Value::Float(burn_rate),
        Value::Int(divergence),
        Value::Vec3(wind),
        Value::Float(source_radius),
        Value::Int(start),
        Value::Int(end),
        Value::Float(fps),
        Value::Int(substeps),
        Value::Int(seed),
    ]);
    let out = crate::pyro::solve_geometry(source.as_ref(), &values);
    println!("{}", pyro_summary(&out));
    Ok(())
}

/// Format a Vec3 as three comma separated numbers for readbacks.
fn rig_vec_text(value: glam::Vec3) -> String {
    format!("{:.3},{:.3},{:.3}", value.x, value.y, value.z)
}

/// One-line readback of a Rig Pose outcome, shared by `stream rig` and the
/// `stream_rig_pose` MCP tool.
fn rig_pose_readback(
    skeleton: &crate::rigging::Skeleton,
    outcome: &crate::rigging::PoseOutcome,
    frame: f32,
) -> String {
    let worlds = skeleton.world_matrices(&outcome.pose);
    let tip = worlds
        .last()
        .map(|world| world.w_axis.truncate())
        .unwrap_or(glam::Vec3::ZERO);
    format!(
        "rig joints {} frame {:.0} clip {} fk_joint {} ik_iterations {} ik_rotations {} ik_error {:.5} ik_reached {} tip {}",
        skeleton.joints.len(),
        frame,
        if outcome.clip.is_empty() {
            "-"
        } else {
            outcome.clip.as_str()
        },
        outcome.fk_joint,
        outcome.ik_iterations,
        outcome.ik_rotations,
        outcome.ik_error,
        if outcome.ik_reached { "on" } else { "off" },
        rig_vec_text(tip)
    )
}

/// The Rig Pose parameter values for a request, shared by CLI and MCP.
#[allow(clippy::too_many_arguments)]
fn rig_pose_values(
    frame: f32,
    clip: &str,
    fk_joint: i32,
    rotate: glam::Vec3,
    translate: glam::Vec3,
    ik: bool,
    ik_joint: i32,
    target: glam::Vec3,
    chain: i32,
    iterations: i32,
    tolerance: f32,
    weight: f32,
) -> crate::nodes::Values {
    use crate::nodes::{Value, Values};
    Values(vec![
        Value::Float(frame),
        Value::Text(clip.to_string()),
        Value::Int(fk_joint),
        Value::Vec3(rotate),
        Value::Vec3(translate),
        Value::Bool(ik),
        Value::Int(ik_joint),
        Value::Vec3(target),
        Value::Int(chain),
        Value::Int(iterations),
        Value::Float(tolerance),
        Value::Float(weight),
        Value::Bool(true),
        Value::Bool(true),
    ])
}

/// Parse `X,Y,Z` for the rig and APEX commands.
fn cli_rig_vec(value: &str, command: &str, flag: &str) -> Result<glam::Vec3, String> {
    let parts: Vec<f32> = value
        .split(',')
        .map(|part| part.trim().parse::<f32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("{command}: {flag} needs X,Y,Z, got {value:?}"))?;
    if parts.len() != 3 || parts.iter().any(|part| !part.is_finite()) {
        return Err(format!("{command}: {flag} needs X,Y,Z, got {value:?}"));
    }
    Ok(glam::Vec3::new(parts[0], parts[1], parts[2]))
}

/// `stream rig`: pose a joint chain with FK and IK, optionally playing a clip
/// built from key text, and print the IK result and the posed tip position.
#[cfg(not(target_arch = "wasm32"))]
fn cli_rig(args: &[String]) -> Result<(), String> {
    let mut joints = 4i32;
    let mut spacing = 0.8f32;
    let mut root = glam::Vec3::ZERO;
    let mut frame = 1.0f32;
    let mut fk_joint = 1i32;
    let mut rotate = glam::Vec3::ZERO;
    let mut translate = glam::Vec3::ZERO;
    let mut ik = false;
    let mut ik_joint = 3i32;
    let mut target = glam::Vec3::new(1.0, 1.5, 0.0);
    let mut chain = 3i32;
    let mut iterations = 24i32;
    let mut tolerance = 0.001f32;
    let mut weight = 1.0f32;
    let mut clip_name = String::new();
    let mut clip_keys = String::new();
    let mut clip_start = 0.0f32;
    let mut clip_end = 0.0f32;
    let mut clip_fps = 24.0f32;
    let mut clip_loop = false;
    let parse = |value: &str, flag: &str| -> Result<f32, String> {
        value
            .parse()
            .map_err(|_| format!("rig: {flag} needs a number, got {value:?}"))
    };
    let parse_int = |value: &str, flag: &str| -> Result<i32, String> {
        value
            .parse()
            .map_err(|_| format!("rig: {flag} needs an integer, got {value:?}"))
    };
    let mut index = 1;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("rig: {flag} needs a value"))?;
        match flag {
            "--joints" => joints = parse_int(value, flag)?,
            "--spacing" => spacing = parse(value, flag)?,
            "--root" => root = cli_rig_vec(value, "rig", flag)?,
            "--frame" => frame = parse(value, flag)?,
            "--fk-joint" => fk_joint = parse_int(value, flag)?,
            "--rotate" => rotate = cli_rig_vec(value, "rig", flag)?,
            "--translate" => translate = cli_rig_vec(value, "rig", flag)?,
            "--ik" => ik = cli_toggle(value, "rig", flag)?,
            "--ik-joint" => ik_joint = parse_int(value, flag)?,
            "--target" => target = cli_rig_vec(value, "rig", flag)?,
            "--chain" => chain = parse_int(value, flag)?,
            "--iterations" => iterations = parse_int(value, flag)?,
            "--tolerance" => tolerance = parse(value, flag)?,
            "--weight" => weight = parse(value, flag)?,
            "--clip-name" => clip_name = value.clone(),
            "--clip-keys" => clip_keys = value.clone(),
            "--clip-start" => clip_start = parse(value, flag)?,
            "--clip-end" => clip_end = parse(value, flag)?,
            "--clip-fps" => clip_fps = parse(value, flag)?,
            "--clip-loop" => clip_loop = cli_toggle(value, "rig", flag)?,
            other => return Err(format!("rig: unknown flag {other}")),
        }
        index += 2;
    }
    if !clip_name.trim().is_empty() {
        let clip = crate::rigging::make_clip(
            &clip_name, &clip_keys, clip_start, clip_end, clip_fps, clip_loop,
        )
        .map_err(|error| format!("rig: {error}"))?;
        crate::rigging::publish_clips(&[clip]);
    } else if !clip_keys.trim().is_empty() {
        return Err("rig: --clip-keys needs --clip-name".to_string());
    }
    let skeleton = crate::rigging::Skeleton::chain(
        joints.clamp(1, crate::rigging::MAX_JOINTS as i32) as usize,
        spacing,
        root,
        "joint",
    );
    let values = rig_pose_values(
        frame,
        clip_name.trim(),
        fk_joint,
        rotate,
        translate,
        ik,
        ik_joint,
        target,
        chain,
        iterations,
        tolerance,
        weight,
    );
    let outcome = crate::rigging::pose_skeleton(&skeleton, &values, frame)
        .map_err(|error| format!("rig: {error}"))?;
    println!("{}", rig_pose_readback(&skeleton, &outcome, frame));
    Ok(())
}

/// `stream apex`: evaluate an APEX graph file on a joint chain and print the
/// written joint rotations.
#[cfg(not(target_arch = "wasm32"))]
fn cli_apex(args: &[String]) -> Result<(), String> {
    let mut joints = 4i32;
    let mut spacing = 0.8f32;
    let mut frame = 1.0f32;
    let mut graph_path: Option<String> = None;
    let mut graph_text: Option<String> = None;
    let parse = |value: &str, flag: &str| -> Result<f32, String> {
        value
            .parse()
            .map_err(|_| format!("apex: {flag} needs a number, got {value:?}"))
    };
    let mut index = 1;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("apex: {flag} needs a value"))?;
        match flag {
            "--joints" => {
                joints = value
                    .parse()
                    .map_err(|_| format!("apex: --joints needs an integer, got {value:?}"))?
            }
            "--spacing" => spacing = parse(value, flag)?,
            "--frame" => frame = parse(value, flag)?,
            "--graph" => graph_path = Some(value.clone()),
            "--graph-text" => graph_text = Some(value.clone()),
            other => return Err(format!("apex: unknown flag {other}")),
        }
        index += 2;
    }
    let text = match (graph_text, graph_path) {
        (Some(text), _) => text,
        (None, Some(path)) => std::fs::read_to_string(&path)
            .map_err(|error| format!("apex: cannot read {path}: {error}"))?,
        (None, None) => return Err("apex: give --graph FILE or --graph-text JSON".to_string()),
    };
    let graph = crate::apex::Graph::parse(&text).map_err(|error| format!("apex: {error}"))?;
    let skeleton = crate::rigging::Skeleton::chain(
        joints.clamp(1, crate::rigging::MAX_JOINTS as i32) as usize,
        spacing,
        glam::Vec3::ZERO,
        "joint",
    );
    let result = crate::apex::evaluate(&graph, &skeleton, frame, 24.0)
        .map_err(|error| format!("apex: {error}"))?;
    let rotations = result
        .rotations
        .iter()
        .enumerate()
        .filter(|(_, rotation)| rotation.length_squared() > 1e-10)
        .map(|(joint, rotation)| format!("{joint}:{}", rig_vec_text(*rotation)))
        .collect::<Vec<_>>()
        .join(" ");
    println!(
        "apex nodes {} steps {} outputs {} frame {:.0} rotations [{}]",
        graph.nodes.len(),
        result.steps,
        result.outputs,
        frame,
        rotations
    );
    Ok(())
}

/// Parse one numeric CLI value for the soft-body solvers.
#[cfg(not(target_arch = "wasm32"))]
fn soft_parse(value: &str, command: &str, flag: &str) -> Result<f32, String> {
    value
        .parse::<f32>()
        .map_err(|_| format!("{command}: {flag} needs a number, got {value:?}"))
}

/// One-line MPM readback shared by `stream mpm` and the MCP tool.
#[cfg(not(target_arch = "wasm32"))]
fn mpm_summary(out: &crate::geometry::Geometry) -> String {
    if let Some(error) = out
        .detail_attributes
        .strings
        .get("mpm_error")
        .and_then(|values| values.first())
    {
        return format!("mpm: error: {error}");
    }
    let detail = |name: &str| -> f32 {
        out.detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first().copied())
            .unwrap_or(0.0)
    };
    let material = out
        .detail_attributes
        .strings
        .get("mpm_material_name")
        .and_then(|values| values.first())
        .cloned()
        .unwrap_or_else(|| "?".to_string());
    let mut low = f32::INFINITY;
    let mut high = f32::NEG_INFINITY;
    if let Some(centres) = out.attributes.vectors.get("mpm_center") {
        for chunk in centres.chunks_exact(6) {
            low = low.min(chunk[0].y);
            high = high.max(chunk[0].y);
        }
    }
    format!(
        "mpm: frame {:.0} material {material} particles {} active {} substeps {} cfl {:.2} stiffness_scale {:.3} max_speed {:.3} max_plastic {:.3} low_y {:.3} top_y {:.3} blobs {} tris {}",
        detail("mpm_frame"),
        detail("mpm_particles") as i64,
        detail("mpm_active") as i64,
        detail("mpm_substeps") as i64,
        detail("mpm_cfl"),
        detail("mpm_stiffness_scale"),
        detail("mpm_max_speed"),
        detail("mpm_max_plastic"),
        if low.is_finite() { low } else { 0.0 },
        if high.is_finite() { high } else { 0.0 },
        detail("mpm_particles") as i64,
        out.tri_count(),
    )
}

/// One-line FEM readback shared by `stream fem` and the MCP tool.
#[cfg(not(target_arch = "wasm32"))]
fn fem_summary(out: &crate::geometry::Geometry) -> String {
    if let Some(error) = out
        .detail_attributes
        .strings
        .get("fem_error")
        .and_then(|values| values.first())
    {
        return format!("fem: error: {error}");
    }
    let detail = |name: &str| -> f32 {
        out.detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first().copied())
            .unwrap_or(0.0)
    };
    let material = out
        .detail_attributes
        .strings
        .get("fem_material_name")
        .and_then(|values| values.first())
        .cloned()
        .unwrap_or_else(|| "?".to_string());
    let bounds = out.bounds();
    format!(
        "fem: frame {:.0} material {material} nodes {} tets {} surface {} pinned {} substeps {} cfl {:.2} stiffness_scale {:.3} max_displacement {:.3} max_speed {:.3} max_plastic {:.3} low_y {:.3} top_y {:.3}",
        detail("fem_frame"),
        detail("fem_nodes") as i64,
        detail("fem_tets") as i64,
        detail("fem_surface_points") as i64,
        detail("fem_pinned") as i64,
        detail("fem_substeps") as i64,
        detail("fem_cfl"),
        detail("fem_stiffness_scale"),
        detail("fem_max_displacement"),
        detail("fem_max_speed"),
        detail("fem_max_plastic"),
        if out.point_count() > 0 {
            bounds.min.y
        } else {
            0.0
        },
        if out.point_count() > 0 {
            bounds.max.y
        } else {
            0.0
        },
    )
}

/// `stream mpm`: solve the material point method soft body and print a
/// one-line readback. `--preset snow|sand|mud` loads a material preset;
/// every other flag overrides one parameter.
#[cfg(not(target_arch = "wasm32"))]
fn cli_mpm(args: &[String]) -> Result<(), String> {
    use crate::nodes::{Value, Values};
    use crate::softbody::*;
    let mut values = Values(mpm_preset_values("Snow").expect("snow preset"));
    let mut input_path: Option<String> = None;
    let mut collider_path: Option<String> = None;
    let mut index = 1;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("mpm: {flag} needs a value"))?;
        match flag {
            "--preset" | "--material" => {
                values = Values(mpm_preset_values(value).ok_or_else(|| {
                    format!("mpm: unknown preset {value:?}; use snow, sand or mud")
                })?);
            }
            "--frame" => values.0[M_FRAME] = Value::Float(soft_parse(value, "mpm", flag)?),
            "--particles" => {
                values.0[M_PARTICLES] = Value::Int(soft_parse(value, "mpm", flag)?.round() as i32)
            }
            "--grid" | "--resolution" => {
                values.0[M_RESOLUTION] = Value::Int(soft_parse(value, "mpm", flag)?.round() as i32)
            }
            "--size" => values.0[M_SIZE] = Value::Float(soft_parse(value, "mpm", flag)?),
            "--gravity" => values.0[M_GRAVITY] = Value::Float(soft_parse(value, "mpm", flag)?),
            "--friction" => values.0[M_FRICTION] = Value::Float(soft_parse(value, "mpm", flag)?),
            "--cohesion" => values.0[M_COHESION] = Value::Float(soft_parse(value, "mpm", flag)?),
            "--hardening" => values.0[M_HARDENING] = Value::Float(soft_parse(value, "mpm", flag)?),
            "--youngs" | "--youngs-modulus" => {
                values.0[M_YOUNGS] = Value::Float(soft_parse(value, "mpm", flag)?)
            }
            "--poisson" => values.0[M_POISSON] = Value::Float(soft_parse(value, "mpm", flag)?),
            "--plasticity" => {
                values.0[M_PLASTICITY] = Value::Float(soft_parse(value, "mpm", flag)?)
            }
            "--viscosity" => values.0[M_VISCOSITY] = Value::Float(soft_parse(value, "mpm", flag)?),
            "--density" => values.0[M_DENSITY] = Value::Float(soft_parse(value, "mpm", flag)?),
            "--group" => values.0[M_GROUP] = Value::Text(value.clone()),
            "--substeps" => {
                values.0[M_SUBSTEPS] = Value::Int(soft_parse(value, "mpm", flag)?.round() as i32)
            }
            "--cfl" => values.0[M_CFL] = Value::Float(soft_parse(value, "mpm", flag)?),
            "--floor" => values.0[M_FLOOR] = Value::Float(soft_parse(value, "mpm", flag)?),
            "--start" => {
                values.0[M_START] = Value::Int(soft_parse(value, "mpm", flag)?.round() as i32)
            }
            "--end" => values.0[M_END] = Value::Int(soft_parse(value, "mpm", flag)?.round() as i32),
            "--fps" => values.0[M_FPS] = Value::Float(soft_parse(value, "mpm", flag)?),
            "--seed" => {
                values.0[M_SEED] = Value::Int(soft_parse(value, "mpm", flag)?.round() as i32)
            }
            "--input" | "--source" => input_path = Some(value.clone()),
            "--collider" => collider_path = Some(value.clone()),
            other => return Err(format!("mpm: unknown flag {other}")),
        }
        index += 2;
    }
    let load =
        |path: &Option<String>, role: &str| -> Result<Option<crate::geometry::Geometry>, String> {
            match path {
                Some(path) => crate::import::load_path(path)
                    .map(Some)
                    .map_err(|error| format!("mpm: cannot read {role} {path}: {error}")),
                None => Ok(None),
            }
        };
    let source = load(&input_path, "source")?;
    let collider = load(&collider_path, "collider")?;
    let inputs = [source.as_ref(), collider.as_ref()];
    let out = mpm_geometry(&inputs, &values);
    if let Some(error) = last_error() {
        return Err(format!("mpm: {error}"));
    }
    println!("{}", mpm_summary(&out));
    Ok(())
}

/// `stream fem`: solve the tetrahedral FEM soft body and print a one-line
/// readback. `--preset jelly|rubber|soft` loads a material preset; every
/// other flag overrides one parameter.
#[cfg(not(target_arch = "wasm32"))]
fn cli_fem(args: &[String]) -> Result<(), String> {
    use crate::nodes::{Value, Values};
    use crate::softbody::*;
    let mut values = Values(fem_preset_values("Jelly").expect("jelly preset"));
    let mut input_path: Option<String> = None;
    let mut collider_path: Option<String> = None;
    let mut index = 1;
    while index < args.len() {
        let flag = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("fem: {flag} needs a value"))?;
        match flag {
            "--preset" => {
                values = Values(fem_preset_values(value).ok_or_else(|| {
                    format!("fem: unknown preset {value:?}; use jelly, rubber or soft")
                })?);
            }
            "--material" => {
                let slot = FEM_MATERIALS
                    .iter()
                    .position(|name| name.eq_ignore_ascii_case(value.trim()))
                    .or_else(|| value.trim().parse::<usize>().ok())
                    .ok_or_else(|| {
                        format!("fem: unknown material {value:?}; use jelly, rubber or soft")
                    })?;
                values.0[F_MATERIAL] = Value::Enum(slot.min(FEM_MATERIALS.len() - 1));
            }
            "--frame" => values.0[F_FRAME] = Value::Float(soft_parse(value, "fem", flag)?),
            "--resolution" => {
                values.0[F_RESOLUTION] = Value::Int(soft_parse(value, "fem", flag)?.round() as i32)
            }
            "--gravity" => values.0[F_GRAVITY] = Value::Float(soft_parse(value, "fem", flag)?),
            "--youngs" | "--youngs-modulus" => {
                values.0[F_YOUNGS] = Value::Float(soft_parse(value, "fem", flag)?)
            }
            "--poisson" => values.0[F_POISSON] = Value::Float(soft_parse(value, "fem", flag)?),
            "--density" => values.0[F_DENSITY] = Value::Float(soft_parse(value, "fem", flag)?),
            "--damping" => values.0[F_DAMPING] = Value::Float(soft_parse(value, "fem", flag)?),
            "--plasticity" => {
                values.0[F_PLASTICITY] = Value::Float(soft_parse(value, "fem", flag)?)
            }
            "--friction" => values.0[F_FRICTION] = Value::Float(soft_parse(value, "fem", flag)?),
            "--floor" => values.0[F_FLOOR] = Value::Float(soft_parse(value, "fem", flag)?),
            "--pin" | "--pin-group" => values.0[F_PIN] = Value::Text(value.clone()),
            "--substeps" => {
                values.0[F_SUBSTEPS] = Value::Int(soft_parse(value, "fem", flag)?.round() as i32)
            }
            "--cfl" => values.0[F_CFL] = Value::Float(soft_parse(value, "fem", flag)?),
            "--start" => {
                values.0[F_START] = Value::Int(soft_parse(value, "fem", flag)?.round() as i32)
            }
            "--end" => values.0[F_END] = Value::Int(soft_parse(value, "fem", flag)?.round() as i32),
            "--fps" => values.0[F_FPS] = Value::Float(soft_parse(value, "fem", flag)?),
            "--input" | "--source" => input_path = Some(value.clone()),
            "--collider" => collider_path = Some(value.clone()),
            other => return Err(format!("fem: unknown flag {other}")),
        }
        index += 2;
    }
    let load =
        |path: &Option<String>, role: &str| -> Result<Option<crate::geometry::Geometry>, String> {
            match path {
                Some(path) => crate::import::load_path(path)
                    .map(Some)
                    .map_err(|error| format!("fem: cannot read {role} {path}: {error}")),
                None => Ok(None),
            }
        };
    let source = load(&input_path, "source")?;
    let collider = load(&collider_path, "collider")?;
    let inputs = [source.as_ref(), collider.as_ref()];
    let out = fem_geometry(&inputs, &values);
    if let Some(error) = last_error() {
        return Err(format!("fem: {error}"));
    }
    println!("{}", fem_summary(&out));
    Ok(())
}

/// Numeric MCP property, if it is present.
#[cfg(not(target_arch = "wasm32"))]
fn mcp_number(arguments: &serde_json::Value, name: &str) -> Option<f32> {
    arguments
        .get(name)
        .and_then(|value| value.as_f64())
        .map(|value| value as f32)
}

/// Text MCP property, if it is present.
#[cfg(not(target_arch = "wasm32"))]
fn mcp_text(arguments: &serde_json::Value, name: &str) -> Option<String> {
    arguments
        .get(name)
        .and_then(|value| value.as_str())
        .map(|text| text.to_string())
}

/// Load the optional `source` and `collider` geometry files of a soft-body
/// MCP call.
#[cfg(not(target_arch = "wasm32"))]
fn mcp_soft_inputs(
    arguments: &serde_json::Value,
) -> Result<
    (
        Option<crate::geometry::Geometry>,
        Option<crate::geometry::Geometry>,
    ),
    String,
> {
    let load = |name: &str| -> Result<Option<crate::geometry::Geometry>, String> {
        match mcp_text(arguments, name)
            .map(|text| text.trim().to_string())
            .filter(|path| !path.is_empty())
        {
            Some(path) => crate::import::load_path(&path)
                .map(Some)
                .map_err(|error| format!("cannot read {path}: {error}")),
            None => Ok(None),
        }
    };
    Ok((load("source")?, load("collider")?))
}

/// MCP `stream_mpm_sim`: solve the MPM soft body and return the readback.
#[cfg(not(target_arch = "wasm32"))]
fn mcp_mpm(arguments: &serde_json::Value) -> Result<String, String> {
    use crate::nodes::{Value, Values};
    use crate::softbody::*;
    let preset = mcp_text(arguments, "preset").unwrap_or_default();
    let mut values = if preset.trim().is_empty() {
        mpm_preset_values("Snow").expect("snow preset")
    } else {
        mpm_preset_values(&preset)
            .ok_or_else(|| format!("unknown preset {preset:?}; use snow, sand or mud"))?
    };
    if let Some(material) = mcp_text(arguments, "material") {
        let slot = MATERIALS
            .iter()
            .position(|name| name.eq_ignore_ascii_case(material.trim()))
            .or_else(|| material.trim().parse::<usize>().ok())
            .ok_or_else(|| format!("unknown material {material:?}; use snow, sand or mud"))?;
        values[M_MATERIAL] = Value::Enum(slot.min(MATERIALS.len() - 1));
    }
    if let Some(value) = mcp_number(arguments, "frame") {
        values[M_FRAME] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "particles") {
        values[M_PARTICLES] = Value::Int(value.round() as i32);
    }
    if let Some(value) = mcp_number(arguments, "grid").or(mcp_number(arguments, "resolution")) {
        values[M_RESOLUTION] = Value::Int(value.round() as i32);
    }
    if let Some(value) = mcp_number(arguments, "size") {
        values[M_SIZE] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "gravity") {
        values[M_GRAVITY] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "friction") {
        values[M_FRICTION] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "cohesion") {
        values[M_COHESION] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "hardening") {
        values[M_HARDENING] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "youngs").or(mcp_number(arguments, "youngs_modulus"))
    {
        values[M_YOUNGS] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "poisson") {
        values[M_POISSON] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "plasticity") {
        values[M_PLASTICITY] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "viscosity") {
        values[M_VISCOSITY] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "density") {
        values[M_DENSITY] = Value::Float(value);
    }
    if let Some(value) = mcp_text(arguments, "group") {
        values[M_GROUP] = Value::Text(value);
    }
    if let Some(value) = mcp_number(arguments, "substeps") {
        values[M_SUBSTEPS] = Value::Int(value.round() as i32);
    }
    if let Some(value) = mcp_number(arguments, "cfl") {
        values[M_CFL] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "floor") {
        values[M_FLOOR] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "start") {
        values[M_START] = Value::Int(value.round() as i32);
    }
    if let Some(value) = mcp_number(arguments, "end") {
        values[M_END] = Value::Int(value.round() as i32);
    }
    if let Some(value) = mcp_number(arguments, "fps") {
        values[M_FPS] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "seed") {
        values[M_SEED] = Value::Int(value.round() as i32);
    }
    let (source, collider) = mcp_soft_inputs(arguments)?;
    let inputs = [source.as_ref(), collider.as_ref()];
    let out = mpm_geometry(&inputs, &Values(values));
    if let Some(error) = last_error() {
        return Err(error);
    }
    Ok(mpm_summary(&out))
}

/// MCP `stream_fem_sim`: solve the FEM soft body and return the readback.
#[cfg(not(target_arch = "wasm32"))]
fn mcp_fem(arguments: &serde_json::Value) -> Result<String, String> {
    use crate::nodes::{Value, Values};
    use crate::softbody::*;
    let preset = mcp_text(arguments, "preset").unwrap_or_default();
    let mut values = if preset.trim().is_empty() {
        fem_preset_values("Jelly").expect("jelly preset")
    } else {
        fem_preset_values(&preset)
            .ok_or_else(|| format!("unknown preset {preset:?}; use jelly, rubber or soft"))?
    };
    if let Some(material) = mcp_text(arguments, "material") {
        let slot = FEM_MATERIALS
            .iter()
            .position(|name| name.eq_ignore_ascii_case(material.trim()))
            .or_else(|| material.trim().parse::<usize>().ok())
            .ok_or_else(|| format!("unknown material {material:?}; use jelly, rubber or soft"))?;
        values[F_MATERIAL] = Value::Enum(slot.min(FEM_MATERIALS.len() - 1));
    }
    if let Some(value) = mcp_number(arguments, "frame") {
        values[F_FRAME] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "resolution") {
        values[F_RESOLUTION] = Value::Int(value.round() as i32);
    }
    if let Some(value) = mcp_number(arguments, "gravity") {
        values[F_GRAVITY] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "youngs").or(mcp_number(arguments, "youngs_modulus"))
    {
        values[F_YOUNGS] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "poisson") {
        values[F_POISSON] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "density") {
        values[F_DENSITY] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "damping") {
        values[F_DAMPING] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "plasticity") {
        values[F_PLASTICITY] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "friction") {
        values[F_FRICTION] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "floor") {
        values[F_FLOOR] = Value::Float(value);
    }
    if let Some(value) = mcp_text(arguments, "pin").or(mcp_text(arguments, "pin_group")) {
        values[F_PIN] = Value::Text(value);
    }
    if let Some(value) = mcp_number(arguments, "substeps") {
        values[F_SUBSTEPS] = Value::Int(value.round() as i32);
    }
    if let Some(value) = mcp_number(arguments, "cfl") {
        values[F_CFL] = Value::Float(value);
    }
    if let Some(value) = mcp_number(arguments, "start") {
        values[F_START] = Value::Int(value.round() as i32);
    }
    if let Some(value) = mcp_number(arguments, "end") {
        values[F_END] = Value::Int(value.round() as i32);
    }
    if let Some(value) = mcp_number(arguments, "fps") {
        values[F_FPS] = Value::Float(value);
    }
    let (source, collider) = mcp_soft_inputs(arguments)?;
    let inputs = [source.as_ref(), collider.as_ref()];
    let out = fem_geometry(&inputs, &Values(values));
    if let Some(error) = last_error() {
        return Err(error);
    }
    Ok(fem_summary(&out))
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_parm(args: &[String]) -> Result<(), String> {
    let mut file = None;
    let mut node_path = None;
    let mut bundle_name: Option<String> = None;
    let mut set = None;
    let mut save = false;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--node" => {
                node_path = args.get(index + 1).cloned();
                index += 2;
            }
            "--bundle" => {
                bundle_name = args.get(index + 1).cloned();
                index += 2;
            }
            "--set" => {
                set = args.get(index + 1).cloned();
                index += 2;
            }
            "--save" => {
                save = true;
                index += 1;
            }
            _ => {
                if file.is_none() {
                    file = Some(std::path::PathBuf::from(&args[index]));
                }
                index += 1;
            }
        }
    }
    let file = file.ok_or_else(|| "parm: missing scene file".to_string())?;
    let set = set.ok_or_else(|| "parm: missing --set".to_string())?;
    let (name, value) = set
        .split_once('=')
        .ok_or_else(|| "parm: --set needs name=value".to_string())?;
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("parm: could not read {}: {error}", file.display()))?;
    let (mut graph, playback) =
        crate::graph::Graph::from_scene_json(&text).map_err(|error| format!("parm: {error}"))?;
    // A bundle name is accepted wherever a node can be named, and `--bundle`
    // names one explicitly, so one command can set a parameter on a set of
    // nodes.
    let targets: Vec<crate::graph::NodeId> = if let Some(bundle) = bundle_name.as_deref() {
        if graph.bundle(bundle).is_none() {
            return Err(format!("parm: no bundle named {bundle}"));
        }
        graph.bundle_members(bundle)
    } else if let Some(node_path) = node_path.as_deref() {
        match find_node_by_path(&graph, node_path) {
            Some(id) => vec![id],
            None if graph.bundle(node_path).is_some() => graph.bundle_members(node_path),
            None => return Err(format!("parm: no node or bundle named {node_path}")),
        }
    } else {
        return Err("parm: missing --node".to_string());
    };
    if targets.is_empty() {
        return Err("parm: the target bundle has no nodes".to_string());
    }
    let mut changed = Vec::new();
    for id in targets {
        let kind = graph.node(id).unwrap().kind;
        let def = crate::nodes::def(kind);
        let param_index = def
            .params
            .iter()
            .position(|param| param.label == name)
            .ok_or_else(|| format!("parm: {kind:?} has no parameter named {name}"))?;
        let new_value = crate::nodes::parse_param(&def, param_index, value);
        {
            let node = graph.node_mut(id).ok_or("parm: node vanished")?;
            node.params.0[param_index] = new_value;
        }
        changed.push(graph.node(id).unwrap().title.clone());
    }
    if save {
        let serialized = graph
            .to_scene_json(&playback)
            .map_err(|error| format!("parm: {error}"))?;
        std::fs::write(&file, serialized)
            .map_err(|error| format!("parm: could not write {}: {error}", file.display()))?;
        for title in &changed {
            println!("saved {title} ({name} = {value})");
        }
    } else {
        for title in &changed {
            println!("set {title} ({name} = {value}) (not saved)");
        }
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_lights(args: &[String]) -> Result<(), String> {
    let mut file = None;
    let mut node_path: Option<String> = None;
    let mut changes: Vec<(&'static str, String)> = Vec::new();
    let mut save = false;
    let mut index = 1;
    while index < args.len() {
        let key = args[index].as_str();
        let value = args.get(index + 1).cloned();
        let field = match key {
            "--intensity" => Some("Intensity"),
            "--units" => Some("Intensity units"),
            "--shape" => Some("Area shape"),
            "--width" => Some("Area width"),
            "--height" => Some("Area height"),
            "--cone" => Some("Cone angle"),
            "--penumbra" => Some("Penumbra"),
            "--falloff" => Some("Falloff"),
            "--include" => Some("Include"),
            "--exclude" => Some("Exclude"),
            "--env-map" => Some("Env map"),
            "--env-intensity" => Some("Env intensity"),
            "--env-rotation" => Some("Env rotation"),
            "--env-tint" => Some("Env tint"),
            _ => None,
        };
        if let Some(field) = field {
            let value = value.ok_or_else(|| format!("lights: {key} needs a value"))?;
            changes.push((field, value));
            index += 2;
            continue;
        }
        match key {
            "--node" => {
                node_path = value;
                index += 2;
            }
            "--save" => {
                save = true;
                index += 1;
            }
            _ => {
                if file.is_none() {
                    file = Some(std::path::PathBuf::from(&args[index]));
                }
                index += 1;
            }
        }
    }
    let file = file.ok_or_else(|| "lights: missing scene file".to_string())?;
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("lights: could not read {}: {error}", file.display()))?;
    let (mut graph, playback) =
        crate::graph::Graph::from_scene_json(&text).map_err(|error| format!("lights: {error}"))?;
    if let Some(node_path) = node_path.as_deref() {
        let id = find_node_by_path(&graph, node_path)
            .ok_or_else(|| format!("lights: no node named {node_path}"))?;
        let kind = graph.node(id).unwrap().kind;
        if !matches!(
            kind,
            crate::nodes::NodeKind::Light | crate::nodes::NodeKind::ObjLight
        ) {
            return Err(format!("lights: {node_path} is not a Light or ObjLight"));
        }
        let def = crate::nodes::def(kind);
        for (field, value) in &changes {
            let param_index = def
                .params
                .iter()
                .position(|param| param.label == *field)
                .ok_or_else(|| format!("lights: {kind:?} has no parameter named {field}"))?;
            let parsed = crate::nodes::parse_param(def, param_index, value);
            let node = graph.node_mut(id).ok_or("lights: node vanished")?;
            node.params.0[param_index] = parsed;
        }
        graph.touch(id);
        let describe = |graph: &crate::graph::Graph| -> String {
            let node = graph.node(id).unwrap();
            let values = node.resolved(1.0);
            let get = |label: &str| -> String {
                let Some(param) = def.params.iter().position(|param| param.label == label) else {
                    return String::new();
                };
                match &values.0[param] {
                    crate::nodes::Value::Text(text) => text.clone(),
                    crate::nodes::Value::Enum(choice) => def.params[param]
                        .options
                        .get(*choice)
                        .copied()
                        .unwrap_or("")
                        .to_string(),
                    crate::nodes::Value::Float(number) => format!("{number:.3}"),
                    crate::nodes::Value::Int(number) => format!("{number}"),
                    crate::nodes::Value::Color(color) => {
                        format!("{:.3},{:.3},{:.3}", color.x, color.y, color.z)
                    }
                    _ => String::new(),
                }
            };
            format!(
                "{} [{}] type={} intensity={} units={} shape={} size={}x{} cone={} penumbra={} falloff={} include='{}' exclude='{}' env_map='{}' env_intensity={} env_rotation={} env_tint={}",
                node.title,
                kind.label(),
                get("Type"),
                get("Intensity"),
                get("Intensity units"),
                get("Area shape"),
                get("Area width"),
                get("Area height"),
                get("Cone angle"),
                get("Penumbra"),
                get("Falloff"),
                get("Include"),
                get("Exclude"),
                get("Env map"),
                get("Env intensity"),
                get("Env rotation"),
                get("Env tint"),
            )
        };
        if save {
            let serialized = graph
                .to_scene_json(&playback)
                .map_err(|error| format!("lights: {error}"))?;
            std::fs::write(&file, serialized)
                .map_err(|error| format!("lights: could not write {}: {error}", file.display()))?;
            println!("saved {}", describe(&graph));
        } else {
            println!("{} (not saved)", describe(&graph));
        }
        return Ok(());
    }
    if !changes.is_empty() || save {
        return Err("lights: --include/--exclude and other changes need --node".to_string());
    }
    for id in graph.nodes() {
        let kind = graph.node(id).unwrap().kind;
        if !matches!(
            kind,
            crate::nodes::NodeKind::Light | crate::nodes::NodeKind::ObjLight
        ) {
            continue;
        }
        let def = crate::nodes::def(kind);
        let node = graph.node(id).unwrap();
        let values = node.resolved(1.0);
        let get = |label: &str| -> String {
            let Some(param) = def.params.iter().position(|param| param.label == label) else {
                return String::new();
            };
            match &values.0[param] {
                crate::nodes::Value::Text(text) => text.clone(),
                crate::nodes::Value::Enum(choice) => def.params[param]
                    .options
                    .get(*choice)
                    .copied()
                    .unwrap_or("")
                    .to_string(),
                crate::nodes::Value::Float(number) => format!("{number:.3}"),
                crate::nodes::Value::Int(number) => format!("{number}"),
                crate::nodes::Value::Color(color) => {
                    format!("{:.3},{:.3},{:.3}", color.x, color.y, color.z)
                }
                _ => String::new(),
            }
        };
        println!(
            "{} [{}] type={} intensity={} units={} shape={} size={}x{} cone={} penumbra={} falloff={} include='{}' exclude='{}' env_map='{}' env_intensity={} env_rotation={} env_tint={}",
            node.title,
            kind.label(),
            get("Type"),
            get("Intensity"),
            get("Intensity units"),
            get("Area shape"),
            get("Area width"),
            get("Area height"),
            get("Cone angle"),
            get("Penumbra"),
            get("Falloff"),
            get("Include"),
            get("Exclude"),
            get("Env map"),
            get("Env intensity"),
            get("Env rotation"),
            get("Env tint"),
        );
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_info(args: &[String]) -> Result<(), String> {
    let file = args
        .get(1)
        .ok_or_else(|| "info: missing scene file".to_string())?;
    let file = std::path::PathBuf::from(file);
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("info: could not read {}: {error}", file.display()))?;
    let (graph, _) =
        crate::graph::Graph::from_scene_json(&text).map_err(|error| format!("info: {error}"))?;
    println!("nodes: {}", graph.nodes().len());
    match graph.display {
        Some(id) => println!(
            "display: {}",
            graph
                .node(id)
                .map(|node| node.title.clone())
                .unwrap_or_default()
        ),
        None => println!("display: none"),
    }
    for bundle in &graph.bundles {
        let titles = graph.bundle_member_titles(&bundle.name);
        println!(
            "bundle: {} pattern={:?} members={} [{}]",
            bundle.name,
            bundle.pattern,
            titles.len(),
            titles.join(", ")
        );
    }
    if graph.has_selection_state() {
        let selected: Vec<String> = graph
            .selection()
            .iter()
            .filter_map(|id| graph.node(*id).map(|node| node.title.clone()))
            .collect();
        println!("selection: [{}]", selected.join(", "));
    }
    for id in graph.nodes() {
        if let Some(node) = graph.node(id) {
            if matches!(
                node.kind,
                crate::nodes::NodeKind::ObjGeo
                    | crate::nodes::NodeKind::ObjXform
                    | crate::nodes::NodeKind::ObjMerge
                    | crate::nodes::NodeKind::ObjInstance
                    | crate::nodes::NodeKind::ObjNull
                    | crate::nodes::NodeKind::ObjCam
                    | crate::nodes::NodeKind::ObjLight
            ) {
                let values = node.resolved(1.0);
                let parent = values.string(0).to_string();
                let parent = if parent.trim().is_empty() {
                    "none".to_string()
                } else {
                    parent
                };
                let display = graph.display == Some(id);
                println!("obj: {} parent={} display={}", node.title, parent, display);
            }
        }
    }
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for id in graph.nodes() {
        if let Some(node) = graph.node(id) {
            if node.kind.label().contains("Network") {
                *counts.entry(node.kind.label().to_string()).or_insert(0) += 1;
            }
        }
    }
    for (kind, count) in &counts {
        println!("{kind}: {count}");
    }
    println!(
        "apex: joints {} clips {} skin_points {}",
        graph.apex.joints.len(),
        graph.apex.clips.len(),
        graph
            .apex
            .skin
            .as_ref()
            .map(|skin| skin.points.len())
            .unwrap_or(0)
    );
    let bypassed = graph
        .nodes()
        .iter()
        .filter(|id| graph.node(**id).map(|node| node.bypass).unwrap_or(false))
        .count();
    println!("bypassed: {bypassed}");
    Ok(())
}

fn parse_frame_range(text: &str) -> Result<(i32, i32, i32), String> {
    let text = text.trim();
    let (range, step) = if let Some((left, right)) = text.split_once(':') {
        let step = right
            .trim()
            .parse::<i32>()
            .map_err(|_| format!("render: bad frame step in '{text}'"))?;
        (left, step.max(1))
    } else {
        (text, 1)
    };
    if let Some((start, end)) = range.split_once('-') {
        let start = start
            .trim()
            .parse::<i32>()
            .map_err(|_| format!("render: bad frame range '{text}'"))?;
        let end = end
            .trim()
            .parse::<i32>()
            .map_err(|_| format!("render: bad frame range '{text}'"))?;
        Ok((start, end, step))
    } else {
        let frame = range
            .trim()
            .parse::<i32>()
            .map_err(|_| format!("render: bad frame '{text}'"))?;
        Ok((frame, frame, step))
    }
}

/// `stream render [scene.json] [--frames 1-10[:step]] [--format exr] [--aov normal,depth]`.
#[cfg(not(target_arch = "wasm32"))]
fn cli_render(args: &[String]) -> Result<(), String> {
    let mut scene: Option<std::path::PathBuf> = None;
    let mut out: Option<std::path::PathBuf> = None;
    let mut frames: Option<(i32, i32, i32)> = None;
    let mut frame: Option<f32> = None;
    let mut format: Option<String> = None;
    let mut aovs: Option<Vec<String>> = None;
    let mut aov_layers: Option<bool> = None;
    let mut exr_half: Option<bool> = None;
    let mut overwrite: Option<bool> = None;
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut samples: Option<u32> = None;
    let mut bounces: Option<u32> = None;
    let mut path_trace: Option<bool> = None;
    let mut depth: Option<bool> = None;
    let mut focus_distance: Option<f32> = None;
    let mut f_stop: Option<f32> = None;
    let mut shutter: Option<f32> = None;
    let mut motion_samples: Option<u32> = None;
    let mut step_override: Option<i32> = None;
    let value = |index: usize, name: &str| -> Result<String, String> {
        args.get(index + 1)
            .cloned()
            .ok_or_else(|| format!("render: {name} needs a value"))
    };
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--scene" | "-s" => {
                scene = Some(std::path::PathBuf::from(value(index, "--scene")?));
                index += 2;
            }
            "--frames" => {
                frames = Some(parse_frame_range(&value(index, "--frames")?)?);
                index += 2;
            }
            "--frame" => {
                frame = Some(
                    value(index, "--frame")?
                        .parse::<f32>()
                        .map_err(|_| "render: bad --frame value".to_string())?,
                );
                index += 2;
            }
            "--step" => {
                step_override = Some(
                    value(index, "--step")?
                        .parse::<i32>()
                        .map_err(|_| "render: bad --step value".to_string())?
                        .max(1),
                );
                index += 2;
            }
            "--format" => {
                format = Some(value(index, "--format")?.to_ascii_lowercase());
                index += 2;
            }
            "--aov" => {
                let list = value(index, "--aov")?;
                aovs = Some(crate::headless::parse_aov_list(&list)?);
                index += 2;
            }
            "--aov-output" | "--aov-mode" => {
                let mode = value(index, "--aov-output")?.to_ascii_lowercase();
                aov_layers = Some(match mode.as_str() {
                    "layers" | "layer" | "same" => true,
                    "files" | "own" | "separate" => false,
                    other => {
                        return Err(format!(
                            "render: unknown --aov-output '{other}' (use layers or files)"
                        ));
                    }
                });
                index += 2;
            }
            "--precision" => {
                let precision = value(index, "--precision")?.to_ascii_lowercase();
                exr_half = Some(match precision.as_str() {
                    "half" | "16" | "16-bit" | "16bit" => true,
                    "float" | "32" | "32-bit" | "32bit" => false,
                    other => {
                        return Err(format!(
                            "render: unknown --precision '{other}' (use half or float)"
                        ));
                    }
                });
                index += 2;
            }
            "--half" => {
                exr_half = Some(true);
                index += 1;
            }
            "--float" => {
                exr_half = Some(false);
                index += 1;
            }
            "--aov-layers" => {
                aov_layers = Some(true);
                index += 1;
            }
            "--aov-files" => {
                aov_layers = Some(false);
                index += 1;
            }
            "--overwrite" => {
                overwrite = Some(true);
                index += 1;
            }
            "--out" | "--output" | "--path" => {
                out = Some(std::path::PathBuf::from(value(index, "--out")?));
                index += 2;
            }
            "--width" => {
                width = Some(
                    value(index, "--width")?
                        .parse::<u32>()
                        .map_err(|_| "render: bad --width value".to_string())?,
                );
                index += 2;
            }
            "--height" => {
                height = Some(
                    value(index, "--height")?
                        .parse::<u32>()
                        .map_err(|_| "render: bad --height value".to_string())?,
                );
                index += 2;
            }
            "--samples" => {
                samples = Some(
                    value(index, "--samples")?
                        .parse::<u32>()
                        .map_err(|_| "render: bad --samples value".to_string())?,
                );
                index += 2;
            }
            "--bounces" => {
                bounces = Some(
                    value(index, "--bounces")?
                        .parse::<u32>()
                        .map_err(|_| "render: bad --bounces value".to_string())?,
                );
                index += 2;
            }
            "--path-trace" => {
                path_trace = Some(true);
                index += 1;
            }
            "--focus-distance" => {
                focus_distance = Some(
                    value(index, "--focus-distance")?
                        .parse::<f32>()
                        .map_err(|_| "render: bad --focus-distance value".to_string())?
                        .max(0.0),
                );
                index += 2;
            }
            "--f-stop" => {
                f_stop = Some(
                    value(index, "--f-stop")?
                        .parse::<f32>()
                        .map_err(|_| "render: bad --f-stop value".to_string())?
                        .max(0.0),
                );
                index += 2;
            }
            "--shutter" => {
                shutter = Some(
                    value(index, "--shutter")?
                        .parse::<f32>()
                        .map_err(|_| "render: bad --shutter value".to_string())?
                        .max(0.0),
                );
                index += 2;
            }
            "--motion-samples" => {
                motion_samples = Some(
                    value(index, "--motion-samples")?
                        .parse::<u32>()
                        .map_err(|_| "render: bad --motion-samples value".to_string())?
                        .clamp(1, 32),
                );
                index += 2;
            }
            "--depth" => {
                depth = Some(true);
                index += 1;
            }
            "-h" | "--help" => {
                println!(
                    "stream render [scene.json] --frames 1-10 --format exr --aov normal,depth"
                );
                println!("  --frames A-B[:step]   frame range (resume skips existing frames)");
                println!("  --format png|exr|jpg  output format");
                println!("  --out PATTERN         output pattern, e.g. beauty.$F4.exr");
                println!("  --aov LIST            normal,depth,position,object_id,albedo");
                println!("  --aov-output layers|files  AOVs in the beauty EXR or own files");
                println!("  --precision half|float     EXR precision (default half)");
                println!("  --overwrite           re-render existing frames");
                println!("  --focus-distance D    focus distance in world units (0 = target)");
                println!("  --f-stop N            lens f-stop (0 = pinhole)");
                println!("  --shutter FRAMES      motion blur shutter interval (0 = off)");
                println!("  --motion-samples N    geometry time samples in the shutter");
                return Ok(());
            }
            other if other.starts_with('-') => {
                return Err(format!("render: unknown option '{other}'"));
            }
            other => {
                if scene.is_none() {
                    scene = Some(std::path::PathBuf::from(other));
                } else {
                    return Err(format!("render: unexpected argument '{other}'"));
                }
                index += 1;
            }
        }
    }
    let scene = scene.ok_or_else(|| "render: need a scene file".to_string())?;
    let mut request = crate::headless::render_rop_request(&scene)?.unwrap_or_else(|| {
        let mut request = crate::headless::StillRequest::default();
        request.path = std::path::PathBuf::new();
        request.format = String::new();
        request
    });
    if let Some(frames) = frames {
        request.frames = Some(frames);
    }
    if let Some(frame) = frame {
        request.frame = frame;
        request.frames = None;
    }
    if let Some(step) = step_override
        && let Some((start, end, _)) = request.frames
    {
        request.frames = Some((start, end, step));
    }
    if let Some(out) = out {
        request.path = out;
    }
    if let Some(format) = format {
        request.format = format;
    }
    if let Some(aovs) = aovs {
        request.aovs = aovs;
    }
    if let Some(layers) = aov_layers {
        request.aov_layers = layers;
    }
    if let Some(half) = exr_half {
        request.exr_half = half;
    }
    if let Some(overwrite) = overwrite {
        request.overwrite = overwrite;
    }
    if let Some(width) = width {
        request.width = width;
    }
    if let Some(height) = height {
        request.height = height;
    }
    if let Some(samples) = samples {
        request.samples = samples;
    }
    if let Some(bounces) = bounces {
        request.bounces = bounces;
    }
    if let Some(path_trace) = path_trace {
        request.path_trace = path_trace;
    }
    if let Some(depth) = depth {
        request.depth = depth;
    }
    if let Some(distance) = focus_distance {
        request.focus_distance = Some(distance);
    }
    if let Some(stop) = f_stop {
        request.f_stop = Some(stop);
    }
    if let Some(window) = shutter {
        request.shutter = Some(window);
    }
    if let Some(samples) = motion_samples {
        request.motion_samples = Some(samples);
    }
    if request.format.is_empty() {
        request.format = request
            .path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or(if request.frames.is_some() {
                "exr"
            } else {
                "png"
            })
            .to_ascii_lowercase();
        if request.format == "jpeg" {
            request.format = "jpg".to_string();
        }
    }
    if request.path.as_os_str().is_empty() {
        request.path = std::path::PathBuf::from(if request.frames.is_some() {
            format!("beauty.$F4.{}", request.format)
        } else {
            format!("render.{}", request.format)
        });
    }
    crate::headless::render_scene(&scene, &request)
}

#[cfg(not(target_arch = "wasm32"))]
/// `stream farm ...`: talk to the local render farm HTTP JSON server.
#[cfg(not(target_arch = "wasm32"))]
fn cli_farm(args: &[String]) -> Result<i32, String> {
    const USAGE: &str = "stream farm serve [--port N] [--bind ADDR]\nstream farm submit <scene.json> [--frames A-B[:step]] [--chunk-size N] [--priority N] [--depends ID,ID] [--output PATTERN] [--format png|exr|jpg] [--width N] [--height N] [--samples N] [--bounces N] [--path-trace] [--overwrite] [--server HOST:PORT]\nstream farm list [--server HOST:PORT]\nstream farm status <id> [--json] [--server HOST:PORT]\nstream farm pause|resume|cancel|retry <id> [--server HOST:PORT]";
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        println!("{USAGE}");
        return Ok(0);
    }
    if args[0] == "serve" {
        let mut port = crate::farm::DEFAULT_PORT;
        let mut bind = "127.0.0.1".to_string();
        let mut index = 1;
        while index < args.len() {
            match args[index].as_str() {
                "--port" | "-p" => {
                    let value = args
                        .get(index + 1)
                        .ok_or_else(|| "farm serve: --port needs a value".to_string())?;
                    port = value
                        .parse::<u16>()
                        .map_err(|_| format!("farm serve: bad port {value:?}"))?;
                    index += 2;
                }
                "--bind" => {
                    bind = args
                        .get(index + 1)
                        .cloned()
                        .ok_or_else(|| "farm serve: --bind needs an address".to_string())?;
                    index += 2;
                }
                "-h" | "--help" => {
                    println!("stream farm serve [--port N] [--bind ADDR]");
                    return Ok(0);
                }
                other => return Err(format!("farm serve: unknown option '{other}'")),
            }
        }
        crate::farm::serve(&bind, port, |address| {
            println!("farm server listening on {address}");
            let _ = std::io::Write::flush(&mut std::io::stdout());
        })?;
        return Ok(0);
    }
    // Pull --server out so it works before or after the subcommand.
    let mut server = crate::farm::DEFAULT_SERVER.to_string();
    let mut rest: Vec<String> = Vec::new();
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--server" {
            server = args
                .get(index + 1)
                .cloned()
                .ok_or_else(|| "farm: --server needs host:port".to_string())?;
            index += 2;
        } else {
            rest.push(args[index].clone());
            index += 1;
        }
    }
    let Some(command) = rest.first().cloned() else {
        return Err(USAGE.to_string());
    };
    let next_value = |index: usize, flag: &str| -> Result<String, String> {
        rest.get(index + 1)
            .cloned()
            .ok_or_else(|| format!("farm {command}: {flag} needs a value"))
    };
    match command.as_str() {
        "submit" => {
            let mut scene: Option<std::path::PathBuf> = None;
            let mut name: Option<String> = None;
            let mut start = 1i32;
            let mut end = 1i32;
            let mut step = 1i32;
            let mut chunk_size = 1i32;
            let mut priority = 0i32;
            let mut depends_on: Vec<u64> = Vec::new();
            let mut output: Option<String> = None;
            let mut format: Option<String> = None;
            let mut width: Option<u32> = None;
            let mut height: Option<u32> = None;
            let mut samples: Option<u32> = None;
            let mut bounces: Option<u32> = None;
            let mut path_trace = false;
            let mut overwrite = false;
            let mut exr_half = true;
            let mut aovs: Vec<String> = Vec::new();
            let mut aov_layers = true;
            let mut i = 1;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--name" => {
                        name = Some(next_value(i, "--name")?);
                        i += 2;
                    }
                    "--frames" => {
                        let (s, e, st) = crate::farm::parse_frames(&next_value(i, "--frames")?)?;
                        start = s;
                        end = e;
                        step = st;
                        i += 2;
                    }
                    "--start" => {
                        start = next_value(i, "--start")?
                            .parse()
                            .map_err(|_| "farm submit: bad --start".to_string())?;
                        i += 2;
                    }
                    "--end" => {
                        end = next_value(i, "--end")?
                            .parse()
                            .map_err(|_| "farm submit: bad --end".to_string())?;
                        i += 2;
                    }
                    "--step" => {
                        step = next_value(i, "--step")?
                            .parse::<i32>()
                            .map_err(|_| "farm submit: bad --step".to_string())?
                            .max(1);
                        i += 2;
                    }
                    "--chunk-size" | "--chunk" => {
                        chunk_size = next_value(i, "--chunk-size")?
                            .parse::<i32>()
                            .map_err(|_| "farm submit: bad --chunk-size".to_string())?
                            .max(1);
                        i += 2;
                    }
                    "--priority" | "-p" => {
                        priority = next_value(i, "--priority")?
                            .parse::<i32>()
                            .map_err(|_| "farm submit: bad --priority".to_string())?;
                        i += 2;
                    }
                    "--depends" | "--depends-on" => {
                        for part in next_value(i, "--depends")?.split([',', ' ']) {
                            let part = part.trim();
                            if part.is_empty() {
                                continue;
                            }
                            let id = part
                                .parse::<u64>()
                                .map_err(|_| format!("farm submit: bad dependency id '{part}'"))?;
                            if !depends_on.contains(&id) {
                                depends_on.push(id);
                            }
                        }
                        i += 2;
                    }
                    "--output" | "-o" => {
                        output = Some(next_value(i, "--output")?);
                        i += 2;
                    }
                    "--format" => {
                        format = Some(next_value(i, "--format")?);
                        i += 2;
                    }
                    "--width" => {
                        width = Some(
                            next_value(i, "--width")?
                                .parse::<u32>()
                                .map_err(|_| "farm submit: bad --width".to_string())?,
                        );
                        i += 2;
                    }
                    "--height" => {
                        height = Some(
                            next_value(i, "--height")?
                                .parse::<u32>()
                                .map_err(|_| "farm submit: bad --height".to_string())?,
                        );
                        i += 2;
                    }
                    "--samples" => {
                        samples = Some(
                            next_value(i, "--samples")?
                                .parse::<u32>()
                                .map_err(|_| "farm submit: bad --samples".to_string())?,
                        );
                        i += 2;
                    }
                    "--bounces" => {
                        bounces = Some(
                            next_value(i, "--bounces")?
                                .parse::<u32>()
                                .map_err(|_| "farm submit: bad --bounces".to_string())?,
                        );
                        i += 2;
                    }
                    "--path-trace" | "--trace" => {
                        path_trace = true;
                        i += 1;
                    }
                    "--overwrite" => {
                        overwrite = true;
                        i += 1;
                    }
                    "--exr-half" | "--half" => {
                        exr_half = true;
                        i += 1;
                    }
                    "--float" => {
                        exr_half = false;
                        i += 1;
                    }
                    "--aov" => {
                        for part in next_value(i, "--aov")?.split(',') {
                            let part = part.trim();
                            if !part.is_empty() {
                                aovs.push(part.to_ascii_lowercase());
                            }
                        }
                        i += 2;
                    }
                    "--aov-files" => {
                        aov_layers = false;
                        i += 1;
                    }
                    "--aov-layers" => {
                        aov_layers = true;
                        i += 1;
                    }
                    "-h" | "--help" => {
                        println!("{USAGE}");
                        return Ok(0);
                    }
                    other if other.starts_with('-') => {
                        return Err(format!("farm submit: unknown option '{other}'"));
                    }
                    other => {
                        if scene.is_none() {
                            scene = Some(std::path::PathBuf::from(other));
                        } else {
                            return Err(format!("farm submit: unexpected argument '{other}'"));
                        }
                        i += 1;
                    }
                }
            }
            let scene = scene.ok_or_else(|| "farm submit: need a scene.json path".to_string())?;
            let scene_text = std::fs::read_to_string(&scene).map_err(|error| {
                format!("farm submit: could not read {}: {error}", scene.display())
            })?;
            let mut request = crate::farm::JobRequest::new(scene_text);
            request.name = name.unwrap_or_else(|| {
                scene
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("job")
                    .to_string()
            });
            request.start = start;
            request.end = end;
            request.step = step;
            request.chunk_size = chunk_size;
            request.priority = priority;
            request.depends_on = depends_on;
            if let Some(output) = output {
                request.output = output;
            }
            if let Some(format) = format {
                request.format = format;
            } else {
                request.format.clear();
            }
            if let Some(width) = width {
                request.width = width;
            }
            if let Some(height) = height {
                request.height = height;
            }
            if let Some(samples) = samples {
                request.samples = samples;
            }
            if let Some(bounces) = bounces {
                request.bounces = bounces;
            }
            request.path_trace = path_trace;
            request.overwrite = overwrite;
            request.exr_half = exr_half;
            request.aovs = aovs;
            request.aov_layers = aov_layers;
            let detail = crate::farm::client_submit(&server, &request)?;
            println!(
                "job {} submitted: {} · {} chunk(s) · priority {} · frames {}-{} step {} · {}x{} · {} samples",
                detail.job.id,
                detail.job.state.label(),
                detail.job.chunks_total,
                detail.job.priority,
                detail.job.start,
                detail.job.end,
                detail.job.step,
                detail.job.width,
                detail.job.height,
                detail.job.samples
            );
            Ok(0)
        }
        "list" => {
            let json = rest.iter().any(|arg| arg == "--json");
            let snapshot = crate::farm::client_snapshot(&server)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&snapshot).map_err(|error| error.to_string())?
                );
            } else if snapshot.jobs.is_empty() {
                println!("queue is empty");
            } else {
                for job in &snapshot.jobs {
                    println!("{}", crate::farm::job_line(job));
                }
            }
            Ok(0)
        }
        "status" => {
            let json = rest.iter().any(|arg| arg == "--json");
            let id = rest
                .iter()
                .skip(1)
                .find(|arg| !arg.starts_with('-'))
                .ok_or_else(|| "farm status: need a job id".to_string())?
                .parse::<u64>()
                .map_err(|_| "farm status: job id must be a number".to_string())?;
            let detail = crate::farm::client_job(&server, id)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&detail).map_err(|error| error.to_string())?
                );
            } else {
                print!("{}", crate::farm::job_status_text(&detail));
            }
            Ok(0)
        }
        "pause" | "resume" | "cancel" | "retry" => {
            let id = rest
                .get(1)
                .ok_or_else(|| format!("farm {command}: need a job id"))?
                .parse::<u64>()
                .map_err(|_| format!("farm {command}: job id must be a number"))?;
            let detail = crate::farm::client_action(&server, id, &command)?;
            println!(
                "job {} {}: {} · {}/{} chunks done",
                id,
                command,
                detail.job.state.label(),
                detail.job.chunks_done,
                detail.job.chunks_total
            );
            Ok(0)
        }
        other => Err(format!("farm: unknown command '{other}'\n{USAGE}")),
    }
}

/// `stream worker --server host:port`: claim and render farm chunks.
#[cfg(not(target_arch = "wasm32"))]
fn cli_worker(args: &[String]) -> Result<i32, String> {
    let mut options = crate::farm::WorkerOptions::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--server" | "-s" => {
                options.server = args
                    .get(index + 1)
                    .cloned()
                    .ok_or_else(|| "worker: --server needs host:port".to_string())?;
                index += 2;
            }
            "--name" | "-n" => {
                options.name = args
                    .get(index + 1)
                    .cloned()
                    .ok_or_else(|| "worker: --name needs a value".to_string())?;
                index += 2;
            }
            "--max-chunks" => {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| "worker: --max-chunks needs a number".to_string())?;
                options.max_chunks = value
                    .parse::<usize>()
                    .map_err(|_| format!("worker: bad --max-chunks {value:?}"))?;
                index += 2;
            }
            "--once" => {
                options.max_chunks = 1;
                index += 1;
            }
            "--idle-exit-ms" => {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| "worker: --idle-exit-ms needs milliseconds".to_string())?;
                options.idle_exit_ms = value
                    .parse::<u64>()
                    .map_err(|_| format!("worker: bad --idle-exit-ms {value:?}"))?;
                index += 2;
            }
            "--poll-ms" => {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| "worker: --poll-ms needs milliseconds".to_string())?;
                options.poll_ms = value
                    .parse::<u64>()
                    .map_err(|_| format!("worker: bad --poll-ms {value:?}"))?;
                index += 2;
            }
            "-h" | "--help" => {
                println!(
                    "stream worker --server HOST:PORT [--name NAME] [--once] [--max-chunks N] [--idle-exit-ms MS] [--poll-ms MS]"
                );
                return Ok(0);
            }
            other => return Err(format!("worker: unknown option '{other}'")),
        }
    }
    let summary = crate::farm::run_worker(&options)?;
    println!(
        "worker {}: {} chunk(s) done, {} failed{}",
        summary.name,
        summary.chunks_done,
        summary.chunks_failed,
        if summary.idle_exit {
            " · idle exit"
        } else {
            ""
        }
    );
    Ok(0)
}

#[cfg(not(target_arch = "wasm32"))]
fn cli_shot(args: &[String]) -> Result<(), String> {
    let mut file = None;
    let mut frame = 1.0f32;
    let mut out = None;
    let mut width = 1440u32;
    let mut height = 900u32;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--frame" => {
                if let Some(value) = args.get(index + 1).and_then(|value| value.parse().ok()) {
                    frame = value;
                }
                index += 2;
            }
            "--out" => {
                out = args.get(index + 1).cloned();
                index += 2;
            }
            "--size" => {
                if let Some(value) = args.get(index + 1) {
                    let parts: Vec<&str> = value.split('x').collect();
                    if parts.len() == 2 {
                        width = parts[0].parse().unwrap_or(width);
                        height = parts[1].parse().unwrap_or(height);
                    }
                }
                index += 2;
            }
            _ => {
                if file.is_none() {
                    file = Some(std::path::PathBuf::from(&args[index]));
                }
                index += 1;
            }
        }
    }
    let file = file.ok_or_else(|| "shot: missing scene file".to_string())?;
    let out = out.ok_or_else(|| "shot: missing --out".to_string())?;
    let mut request = crate::headless::StillRequest::default();
    request.path = std::path::PathBuf::from(&out);
    request.width = width;
    request.height = height;
    request.frame = frame;
    crate::headless::render_scene(&file, &request).map_err(|error| format!("shot: {error}"))?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
/// `stream addons ...`: read add-on file sections (install/list/remove live in
/// `addons::cli`).
fn cli_addons(args: &[String]) -> Result<i32, String> {
    crate::addons::cli(args)
}

#[cfg(not(target_arch = "wasm32"))]
fn run_mcp() -> Result<(), String> {
    use std::io::{BufRead, Write};
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut state_file: Option<std::path::PathBuf> = None;
    let mut state_graph: Option<crate::graph::Graph> = None;

    let tools = serde_json::json!([
        {"name":"stream_open","description":"Open a scene JSON file.","inputSchema":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}},
        {"name":"stream_info","description":"Describe the open scene.","inputSchema":{"type":"object","properties":{}}},
        {"name":"stream_add_node","description":"Add a node to the open scene.","inputSchema":{"type":"object","properties":{"kind":{"type":"string"},"title":{"type":"string"}},"required":["kind"]}},
        {"name":"stream_connect","description":"Connect one node to another.","inputSchema":{"type":"object","properties":{"from":{"type":"string"},"to":{"type":"string"},"slot":{"type":"integer"}},"required":["from","to"]}},
        {"name":"stream_set_parm","description":"Set a parameter on a node. Choice parameters accept a label or index.","inputSchema":{"type":"object","properties":{"node":{"type":"string"},"name":{"type":"string"},"value":{"type":"string"}},"required":["node","name","value"]}},
        {"name":"stream_light_link","description":"Set the node-pattern light linker on a Light or ObjLight: Include and Exclude are comma-separated name patterns (* and ? wildcards), exclude wins, empty include means every object.","inputSchema":{"type":"object","properties":{"node":{"type":"string"},"include":{"type":"string"},"exclude":{"type":"string"}},"required":["node"]}},
        {"name":"stream_cook","description":"Cook the display node.","inputSchema":{"type":"object","properties":{}}},
        {"name":"stream_export","description":"Export the display geometry (obj, usda, gltf, glb, bgeo, bgeo.sc, ply, pcf).","inputSchema":{"type":"object","properties":{"format":{"type":"string"},"path":{"type":"string"}},"required":["format","path"]}},
        {"name":"stream_shot","description":"Render the display geometry to image files. Accepts sequence, format, AOV and precision fields.","inputSchema":{"type":"object","properties":{"path":{"type":"string"},"width":{"type":"integer"},"height":{"type":"integer"},"frame":{"type":"number"},"frames":{"type":"string"},"format":{"type":"string"},"aov":{"type":"string"},"aov_output":{"type":"string"},"precision":{"type":"string"},"overwrite":{"type":"boolean"},"samples":{"type":"integer"},"path_trace":{"type":"boolean"},"bounces":{"type":"integer"},"focus_distance":{"type":"number"},"f_stop":{"type":"number"},"shutter":{"type":"number"},"motion_samples":{"type":"integer"}},"required":["path"]}},
        {"name":"stream_render","description":"Render frames of the open scene with PNG/EXR/JPG output, sequences and AOVs.","inputSchema":{"type":"object","properties":{"path":{"type":"string"},"width":{"type":"integer"},"height":{"type":"integer"},"frame":{"type":"number"},"frames":{"type":"string"},"format":{"type":"string"},"aov":{"type":"string"},"aov_output":{"type":"string"},"precision":{"type":"string"},"overwrite":{"type":"boolean"},"samples":{"type":"integer"},"path_trace":{"type":"boolean"},"bounces":{"type":"integer"},"focus_distance":{"type":"number"},"f_stop":{"type":"number"},"shutter":{"type":"number"},"motion_samples":{"type":"integer"}},"required":["path"]}},
        {"name":"stream_farm_submit","description":"Submit a render job to the local render farm HTTP JSON server. scene is a path to a scene JSON file; frames uses A-B[:step].","inputSchema":{"type":"object","properties":{"server":{"type":"string"},"scene":{"type":"string"},"name":{"type":"string"},"frames":{"type":"string"},"start":{"type":"integer"},"end":{"type":"integer"},"step":{"type":"integer"},"chunk_size":{"type":"integer"},"priority":{"type":"integer"},"depends_on":{"type":["array","string"],"items":{"type":"integer"}},"output":{"type":"string"},"format":{"type":"string"},"width":{"type":"integer"},"height":{"type":"integer"},"samples":{"type":"integer"},"bounces":{"type":"integer"},"path_trace":{"type":"boolean"},"overwrite":{"type":"boolean"}},"required":["scene"]}},
        {"name":"stream_farm_list","description":"List the farm queue jobs with state, priority, chunk progress and name.","inputSchema":{"type":"object","properties":{"server":{"type":"string"}}}},
        {"name":"stream_farm_status","description":"Show one farm job with its chunks, workers, attempts, files and errors.","inputSchema":{"type":"object","properties":{"server":{"type":"string"},"id":{"type":"integer"}},"required":["id"]}},
        {"name":"stream_farm_pause","description":"Pause a farm job so no new chunks start.","inputSchema":{"type":"object","properties":{"server":{"type":"string"},"id":{"type":"integer"}},"required":["id"]}},
        {"name":"stream_farm_resume","description":"Resume a paused farm job.","inputSchema":{"type":"object","properties":{"server":{"type":"string"},"id":{"type":"integer"}},"required":["id"]}},
        {"name":"stream_farm_cancel","description":"Cancel a farm job and its pending chunks.","inputSchema":{"type":"object","properties":{"server":{"type":"string"},"id":{"type":"integer"}},"required":["id"]}},
        {"name":"stream_farm_retry","description":"Retry a failed or cancelled farm job, reopening its failed and cancelled chunks.","inputSchema":{"type":"object","properties":{"server":{"type":"string"},"id":{"type":"integer"}},"required":["id"]}},
        {"name":"stream_list_node_types","description":"List node types Stream knows.","inputSchema":{"type":"object","properties":{}}},
        {"name":"stream_chop_list","description":"List the channels of a CHOP Network with sample count, range and current value.","inputSchema":{"type":"object","properties":{"net":{"type":"string"},"frame":{"type":["number","string"]}}}},
        {"name":"stream_chop_eval","description":"Evaluate CHOP Network channels at a frame.","inputSchema":{"type":"object","properties":{"net":{"type":"string"},"frame":{"type":["number","string"]},"channel":{"type":"string"}}}},
        {"name":"stream_chop_export","description":"Add an Export node that drives a node parameter from a channel.","inputSchema":{"type":"object","properties":{"net":{"type":"string"},"target":{"type":"string"},"node":{"type":"string"},"param":{"type":"string"},"channel":{"type":"string"},"frame":{"type":["number","string"]}}}},
        {"name":"stream_chop_unexport","description":"Remove Export nodes aimed at a target, or every Export node when no target is given.","inputSchema":{"type":"object","properties":{"net":{"type":"string"},"target":{"type":"string"},"node":{"type":"string"},"param":{"type":"string"}}}},
        {"name":"stream_chop_bake","description":"Bake a CHOP Network output channel into keyframes on a target node parameter (node.parameter[.x|.y|.z] or /obj/object.parameter) over the network frame range. interp is smooth, linear, hold or bezier; use stream_save to keep the keys in the scene.","inputSchema":{"type":"object","properties":{"net":{"type":"string"},"channel":{"type":"string"},"target":{"type":"string"},"node":{"type":"string"},"param":{"type":"string"},"interp":{"type":"string"},"frame":{"type":["number","string"]}}}},
        {"name":"stream_chop_cook","description":"Alias of stream_chop_list: cook a CHOP Network and report its channels.","inputSchema":{"type":"object","properties":{"net":{"type":"string"},"frame":{"type":["number","string"]}}}},
        {"name":"stream_top_cook","description":"Cook a TOP Network headless with local workers and a cook-key cache folder, reporting every item state.","inputSchema":{"type":"object","properties":{"net":{"type":"string"},"workers":{"type":"integer"},"cache":{"type":"string"},"log":{"type":"string"},"frame":{"type":["number","string"]}}}},
        {"name":"stream_top_plan","description":"Plan a TOP Network without running work, reporting item states.","inputSchema":{"type":"object","properties":{"net":{"type":"string"},"cache":{"type":"string"},"frame":{"type":["number","string"]}}}},
        {"name":"stream_cop_cook","description":"Cook a COP Network headless, optionally writing its output image to a PNG file, and report resolution, planes and nodes.","inputSchema":{"type":"object","properties":{"net":{"type":"string"},"out":{"type":"string"},"frame":{"type":["number","string"]}}}},
        {"name":"stream_cop_info","description":"Cook and describe a COP Network: graph nodes, resolution and plane values.","inputSchema":{"type":"object","properties":{"net":{"type":"string"},"frame":{"type":["number","string"]}}}},
        {"name":"stream_set_bundle","description":"Create or replace a named bundle of nodes from a name/type pattern and optional node names.","inputSchema":{"type":"object","properties":{"name":{"type":"string"},"pattern":{"type":"string"},"nodes":{"type":["array","string"],"items":{"type":"string"}}},"required":["name"]}},
        {"name":"stream_destroy_bundle","description":"Delete a named bundle.","inputSchema":{"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}},
        {"name":"stream_bundle_members","description":"List the member node names of a bundle.","inputSchema":{"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}},
        {"name":"stream_bundle","description":"List the member node names of a bundle.","inputSchema":{"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}},
        {"name":"stream_list_bundles","description":"List every bundle with its pattern and members.","inputSchema":{"type":"object","properties":{}}},
        {"name":"stream_select_bundle","description":"Select every member of a bundle.","inputSchema":{"type":"object","properties":{"name":{"type":"string"}},"required":["name"]}},
        {"name":"stream_selection","description":"List the selected node names.","inputSchema":{"type":"object","properties":{}}},
        {"name":"stream_save","description":"Save the open scene JSON, optionally to a new path.","inputSchema":{"type":"object","properties":{"path":{"type":"string"}}}},
        {"name":"stream_add_obj","description":"Add an object node to the open scene.","inputSchema":{"type":"object","properties":{"kind":{"type":"string"},"title":{"type":"string"},"parent":{"type":"string"}},"required":["kind"]}},
        {"name":"stream_set_parent","description":"Set an object's parent.","inputSchema":{"type":"object","properties":{"node":{"type":"string"},"parent":{"type":"string"}},"required":["node","parent"]}},
        {"name":"stream_cook_obj","description":"Cook the display (or named) object.","inputSchema":{"type":"object","properties":{"node":{"type":"string"}}}},
        {"name":"stream_apex_rig","description":"Create an APEX rig.","inputSchema":{"type":"object","properties":{"joints":{"type":"integer"},"title":{"type":"string"}}}},
        {"name":"stream_apex_pose","description":"Pose a joint.","inputSchema":{"type":"object","properties":{"joint":{"type":"integer"},"rx":{"type":"number"},"ry":{"type":"number"},"rz":{"type":"number"}}}},
        {"name":"stream_apex_cook","description":"Cook the APEX skin.","inputSchema":{"type":"object","properties":{"frame":{"type":"number"},"clip":{"type":"string"}}}},
        {"name":"stream_rig_pose","description":"Pose a joint chain with FK and IK: joints, spacing, frame, fk_joint, rotate (x,y,z degrees), translate, ik, ik_joint, target (x,y,z), chain, iterations, tolerance, weight, and an optional clip built from clip_name, clip_keys (joint:frame:rx,ry,rz;...), clip_start, clip_end, clip_fps, clip_looped. Returns the IK iterations, error, reached flag and posed tip position.","inputSchema":{"type":"object","properties":{"joints":{"type":"integer"},"spacing":{"type":"number"},"frame":{"type":"number"},"fk_joint":{"type":"integer"},"rotate":{"type":"string"},"translate":{"type":"string"},"ik":{"type":"boolean"},"ik_joint":{"type":"integer"},"target":{"type":"string"},"chain":{"type":"integer"},"iterations":{"type":"integer"},"tolerance":{"type":"number"},"weight":{"type":"number"},"clip_name":{"type":"string"},"clip_keys":{"type":"string"},"clip_start":{"type":"number"},"clip_end":{"type":"number"},"clip_fps":{"type":"number"},"clip_looped":{"type":"boolean"}}}},
        {"name":"stream_rig_clip","description":"Build an animation clip from key text and sample it at frames: name, keys (joint:frame:rx,ry,rz[:tx,ty,tz];...), start, end, fps, looped, frames (comma separated frames, default 1,13,25) and joint (which track to report, default the first keyed joint). Returns the clip summary and each frame's rotation and translation.","inputSchema":{"type":"object","properties":{"name":{"type":"string"},"keys":{"type":"string"},"start":{"type":"number"},"end":{"type":"number"},"fps":{"type":"number"},"looped":{"type":"boolean"},"frames":{"type":"string"},"joint":{"type":"integer"}},"required":["name","keys"]}},
        {"name":"stream_apex_eval","description":"Evaluate an APEX rig graph on a joint chain and return the written joint rotations: graph (JSON text or a path to a .apex.json file), joints, spacing, frame.","inputSchema":{"type":"object","properties":{"graph":{"type":"string"},"joints":{"type":"integer"},"spacing":{"type":"number"},"frame":{"type":"number"}},"required":["graph"]}},
        {"name":"stream_addons_install","description":"Install a Houdini add-on (.hda or .otl) into the add-on store and return the operators and parameters read from it.","inputSchema":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}},
        {"name":"stream_addons_list","description":"List installed Houdini add-on assets with their operators, parameters and promoted parameters.","inputSchema":{"type":"object","properties":{}}},
        {"name":"stream_addons_remove","description":"Remove an installed Houdini add-on by id, file name or operator type.","inputSchema":{"type":"object","properties":{"id":{"type":"string"}},"required":["id"]}},
        {"name":"stream_vellum_sim","description":"Solve Vellum cloth with stitches (stitch_a, stitch_b, stitch_strength, stitch_distance), tearing (tear, writes the broken attribute and tear group), plasticity (plasticity, plastic_falloff) and self-collision (self_collision, self_thickness, self_skip). Generates a cloth grid, or simulates the cooked geometry of the open scene with input=true. pull is an external X,Y,Z acceleration.","inputSchema":{"type":"object","properties":{"time":{"type":"number"},"gravity":{"type":"number"},"stiffness":{"type":"number"},"iterations":{"type":"integer"},"pin":{"type":"string"},"floor":{"type":"number"},"damping":{"type":"number"},"stitch_a":{"type":"string"},"stitch_b":{"type":"string"},"stitch_strength":{"type":"number"},"stitch_distance":{"type":"number"},"tear":{"type":"number"},"plasticity":{"type":"number"},"plastic_falloff":{"type":"number"},"self_collision":{"type":"boolean"},"self_thickness":{"type":"number"},"self_skip":{"type":"number"},"substeps":{"type":"integer"},"pull":{"type":"string","description":"External acceleration X,Y,Z"},"steps":{"type":"integer"},"input":{"type":"boolean"}}}},
        {"name":"stream_flip_sim","description":"Solve a FLIP and PIC hybrid particle fluid (separation, grid, viscosity, surface_tension, substeps, reseed, vorticity, flip, gravity, container, start, end, fps, seed, open_top). Write and Read cache save and play back per-frame bgeo.sc state files in the cache directory so later frames can resume or be re-read. Optional input is a path to an emitter geometry (points carry a velocity attribute); without it the solver builds its own emitter lattice.","inputSchema":{"type":"object","properties":{"frame":{"type":"number"},"separation":{"type":"number"},"grid":{"type":"integer"},"gravity":{"type":"number"},"viscosity":{"type":"number"},"surface_tension":{"type":"number"},"substeps":{"type":"integer"},"reseed":{"type":"boolean"},"vorticity":{"type":"number"},"flip":{"type":"number"},"container":{"type":"string"},"start":{"type":"integer"},"end":{"type":"integer"},"fps":{"type":"number"},"seed":{"type":"integer"},"cache":{"type":"string"},"write":{"type":"boolean"},"read":{"type":"boolean"},"open_top":{"type":"boolean"},"input":{"type":"string"}}}},
        {"name":"stream_pyro_sim","description":"Solve a sparse Eulerian smoke and fire simulation with density, temperature and fuel fields (voxel, container, buoyancy, dissipation, cooling, turbulence, turbulence_freq, fuel, burn_temp, burn_rate, divergence, wind, source_radius, start, end, fps, substeps, seed). Optional source is a path to a geometry used as an SDF emitter; without it a default flame source near the bottom of the container is used.","inputSchema":{"type":"object","properties":{"frame":{"type":"number"},"voxel":{"type":"number"},"container":{"type":"string"},"buoyancy":{"type":"number"},"dissipation":{"type":"number"},"cooling":{"type":"number"},"turbulence":{"type":"number"},"turbulence_freq":{"type":"number"},"fuel":{"type":"number"},"burn_temp":{"type":"number"},"burn_rate":{"type":"number"},"divergence":{"type":"integer"},"wind":{"type":"string"},"source_radius":{"type":"number"},"start":{"type":"integer"},"end":{"type":"integer"},"fps":{"type":"number"},"substeps":{"type":"integer"},"seed":{"type":"integer"},"source":{"type":"string"}}}},
        {"name":"stream_mpm_sim","description":"Solve a material point method soft body for snow, sand or mud with plasticity, friction, cohesion, hardening and Young's modulus material presets. Reads optional source geometry (points or a closed mesh) and static sphere, box or ground colliders (points with radius/pscale/extent, or a Collision Ground geometry). preset is snow, sand or mud.","inputSchema":{"type":"object","properties":{"preset":{"type":"string"},"frame":{"type":"number"},"material":{"type":"string"},"particles":{"type":"integer"},"grid":{"type":"integer"},"size":{"type":"number"},"gravity":{"type":"number"},"friction":{"type":"number"},"cohesion":{"type":"number"},"hardening":{"type":"number"},"youngs":{"type":"number"},"poisson":{"type":"number"},"plasticity":{"type":"number"},"viscosity":{"type":"number"},"density":{"type":"number"},"group":{"type":"string"},"substeps":{"type":"integer"},"cfl":{"type":"number"},"floor":{"type":"number"},"start":{"type":"integer"},"end":{"type":"integer"},"fps":{"type":"number"},"seed":{"type":"integer"},"source":{"type":"string"},"collider":{"type":"string"}}}},
        {"name":"stream_fem_sim","description":"Solve a tetrahedral finite element soft body with corotated elasticity and plastic yield. presets are jelly, rubber and soft; parameters set Young's modulus, Poisson ratio, density, damping, plasticity and friction. Reads an optional closed surface source and static sphere, box or ground colliders.","inputSchema":{"type":"object","properties":{"preset":{"type":"string"},"frame":{"type":"number"},"material":{"type":"string"},"resolution":{"type":"integer"},"gravity":{"type":"number"},"youngs":{"type":"number"},"poisson":{"type":"number"},"density":{"type":"number"},"damping":{"type":"number"},"plasticity":{"type":"number"},"friction":{"type":"number"},"floor":{"type":"number"},"pin":{"type":"string"},"substeps":{"type":"integer"},"cfl":{"type":"number"},"start":{"type":"integer"},"end":{"type":"integer"},"fps":{"type":"number"},"source":{"type":"string"},"collider":{"type":"string"}}}},
        {"name":"stream_ocean_sim","description":"Evaluate an Ocean Spectrum (preset calm, swell, storm or custom; wind_speed, wind_direction, wave_scale, choppiness, seed, resolution, foam_threshold, gravity, spread) and solve the FLIP-driven Ocean Surface (frame, start, end, fps, container, fill, separation, grid, substeps, tank_gravity, wave_height, forcing, foam, voxel, threshold, smooth, viscosity, solver_seed). The water surface comes from the FLIP simulation and foam where the surface folds. Returns a one-line readback of spectrum and surface numbers.","inputSchema":{"type":"object","properties":{"preset":{"type":"string"},"wind_speed":{"type":"number"},"wind_direction":{"type":"number"},"wave_scale":{"type":"number"},"choppiness":{"type":"number"},"seed":{"type":"integer"},"resolution":{"type":"integer"},"foam_threshold":{"type":"number"},"gravity":{"type":"number"},"spread":{"type":"number"},"frame":{"type":"number"},"start":{"type":"integer"},"end":{"type":"integer"},"fps":{"type":"number"},"container":{"type":"string"},"fill":{"type":"number"},"separation":{"type":"number"},"grid":{"type":"integer"},"substeps":{"type":"integer"},"tank_gravity":{"type":"number"},"wave_height":{"type":"number"},"forcing":{"type":"number"},"foam":{"type":"number"},"voxel":{"type":"number"},"threshold":{"type":"number"},"smooth":{"type":"integer"},"viscosity":{"type":"number"},"solver_seed":{"type":"integer"}}}},
    ]);

    for line in stdin.lock().lines() {
        let line = line.map_err(|error| format!("mcp: {error}"))?;
        if line.trim().is_empty() {
            continue;
        }
        let request: serde_json::Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(error) => {
                let response = serde_json::json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":format!("{error}")}});
                writeln!(stdout, "{}", response).ok();
                stdout.flush().ok();
                continue;
            }
        };
        let id = request.get("id").cloned();
        let method = request
            .get("method")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let params = request
            .get("params")
            .cloned()
            .unwrap_or(serde_json::json!({}));

        let (result, error) = match method {
            "initialize" => (
                Some(
                    serde_json::json!({"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"stream","version": env!("CARGO_PKG_VERSION")}}),
                ),
                None,
            ),
            "ping" => (Some(serde_json::json!({})), None),
            "tools/list" => (Some(serde_json::json!({"tools":tools})), None),
            "tools/call" => {
                let tool_name = params
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or("");
                let arguments = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or(serde_json::json!({}));
                let (text, is_error) = match tool_name {
                    "stream_open" => {
                        let path = arguments
                            .get("path")
                            .and_then(|value| value.as_str())
                            .unwrap_or("");
                        match std::fs::read_to_string(path) {
                            Ok(text) => match crate::graph::Graph::from_scene_json(&text) {
                                Ok((graph, _playback)) => {
                                    state_file = Some(std::path::PathBuf::from(path));
                                    state_graph = Some(graph);
                                    ("opened".to_string(), false)
                                }
                                Err(error) => (format!("open failed: {error}"), true),
                            },
                            Err(error) => (format!("open failed: {error}"), true),
                        }
                    }
                    "stream_info" => {
                        if let Some(graph) = &state_graph {
                            (
                                format!(
                                    "nodes {} display {}",
                                    graph.nodes().len(),
                                    graph
                                        .display
                                        .and_then(|id| graph
                                            .node(id)
                                            .map(|node| node.title.clone()))
                                        .unwrap_or_else(|| "none".to_string())
                                ),
                                false,
                            )
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_add_node" => {
                        if let Some(graph) = &mut state_graph {
                            let kind_name = arguments
                                .get("kind")
                                .and_then(|value| value.as_str())
                                .unwrap_or("");
                            let kind = crate::nodes::NodeKind::PRIMARY
                                .iter()
                                .copied()
                                .find(|kind| kind.label() == kind_name);
                            match kind {
                                Some(kind) => {
                                    let title =
                                        arguments.get("title").and_then(|value| value.as_str());
                                    let id = if let Some(title) = title {
                                        graph.add_node_with(
                                            title.to_string(),
                                            kind,
                                            crate::nodes::defaults(kind),
                                            crate::anim::Anim::new(),
                                            [32.0, 32.0],
                                        )
                                    } else {
                                        graph.add_node(kind, [32.0, 32.0])
                                    };
                                    (
                                        format!("added node {} ({})", id.index(), kind.label()),
                                        false,
                                    )
                                }
                                None => ("unknown node type".to_string(), true),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_connect" => {
                        if let Some(graph) = &mut state_graph {
                            let from = arguments
                                .get("from")
                                .and_then(|value| value.as_str())
                                .unwrap_or("");
                            let to = arguments
                                .get("to")
                                .and_then(|value| value.as_str())
                                .unwrap_or("");
                            let slot = arguments
                                .get("slot")
                                .and_then(|value| value.as_u64())
                                .unwrap_or(0) as u32;
                            let from_id = find_node_by_path(graph, from);
                            let to_id = find_node_by_path(graph, to);
                            match (from_id, to_id) {
                                (Some(from_id), Some(to_id)) => {
                                    graph.connect(from_id, to_id, slot);
                                    ("connected".to_string(), false)
                                }
                                _ => ("node not found".to_string(), true),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_set_parm" => {
                        if let Some(graph) = &mut state_graph {
                            let node_name = arguments
                                .get("node")
                                .and_then(|value| value.as_str())
                                .unwrap_or("");
                            let name = arguments
                                .get("name")
                                .and_then(|value| value.as_str())
                                .unwrap_or("");
                            let value = arguments
                                .get("value")
                                .and_then(|value| value.as_str())
                                .unwrap_or("");
                            let targets: Vec<crate::graph::NodeId> =
                                match find_node_by_path(graph, node_name) {
                                    Some(id) => vec![id],
                                    None if graph.bundle(node_name).is_some() => {
                                        graph.bundle_members(node_name)
                                    }
                                    None => Vec::new(),
                                };
                            if targets.is_empty() {
                                let message = if graph.bundle(node_name).is_some() {
                                    format!("bundle {node_name} has no nodes")
                                } else {
                                    "node not found".to_string()
                                };
                                (message, true)
                            } else {
                                let mut result: Result<Vec<String>, String> = Ok(Vec::new());
                                for id in targets {
                                    let Some(node) = graph.node_mut(id) else {
                                        continue;
                                    };
                                    let kind = node.kind;
                                    let def = crate::nodes::def(kind);
                                    let Some(param_index) =
                                        def.params.iter().position(|param| param.label == name)
                                    else {
                                        result = Err(format!("no parameter named {name}"));
                                        break;
                                    };
                                    let new_value =
                                        crate::nodes::parse_param(&def, param_index, value);
                                    node.params.0[param_index] = new_value;
                                    let title = node.title.clone();
                                    graph.touch(id);
                                    if let Ok(titles) = &mut result {
                                        titles.push(title);
                                    }
                                }
                                match result {
                                    Ok(titles) if titles.len() == 1 => ("set".to_string(), false),
                                    Ok(titles) => (
                                        format!(
                                            "set {} nodes: {}",
                                            titles.len(),
                                            titles.join(", ")
                                        ),
                                        false,
                                    ),
                                    Err(error) => (error, true),
                                }
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_light_link" => {
                        if let Some(graph) = &mut state_graph {
                            let node_name = arguments
                                .get("node")
                                .and_then(|value| value.as_str())
                                .unwrap_or("");
                            let targets: Vec<crate::graph::NodeId> =
                                match find_node_by_path(graph, node_name) {
                                    Some(id) => vec![id],
                                    None if graph.bundle(node_name).is_some() => {
                                        graph.bundle_members(node_name)
                                    }
                                    None => Vec::new(),
                                };
                            if targets.is_empty() {
                                ("node not found".to_string(), true)
                            } else {
                                let mut result: Result<Vec<String>, String> = Ok(Vec::new());
                                for id in targets {
                                    let Some(node) = graph.node_mut(id) else {
                                        continue;
                                    };
                                    let kind = node.kind;
                                    if !matches!(
                                        kind,
                                        crate::nodes::NodeKind::Light
                                            | crate::nodes::NodeKind::ObjLight
                                    ) {
                                        result = Err(format!("{} is not a light", node.title));
                                        break;
                                    }
                                    let def = crate::nodes::def(kind);
                                    for (argument, label) in
                                        [("include", "Include"), ("exclude", "Exclude")]
                                    {
                                        let Some(value) = arguments
                                            .get(argument)
                                            .and_then(|value| value.as_str())
                                        else {
                                            continue;
                                        };
                                        let Some(param_index) = def
                                            .params
                                            .iter()
                                            .position(|param| param.label == label)
                                        else {
                                            result = Err(format!("no parameter named {label}"));
                                            break;
                                        };
                                        node.params.0[param_index] =
                                            crate::nodes::Value::Text(value.to_string());
                                    }
                                    let title = node.title.clone();
                                    graph.touch(id);
                                    if let Ok(titles) = &mut result {
                                        titles.push(title);
                                    }
                                }
                                match result {
                                    Ok(titles) if titles.len() == 1 => {
                                        (format!("linked {}", titles[0]), false)
                                    }
                                    Ok(titles) => (
                                        format!(
                                            "linked {} lights: {}",
                                            titles.len(),
                                            titles.join(", ")
                                        ),
                                        false,
                                    ),
                                    Err(error) => (error, true),
                                }
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_set_bundle" | "stream_add_bundle" | "stream_create_bundle" => {
                        let name = arguments
                            .get("name")
                            .and_then(|value| value.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        let pattern = arguments
                            .get("pattern")
                            .and_then(|value| value.as_str())
                            .unwrap_or("")
                            .to_string();
                        let nodes: Vec<String> = match arguments.get("nodes") {
                            Some(serde_json::Value::Array(items)) => items
                                .iter()
                                .filter_map(|item| item.as_str().map(str::to_string))
                                .collect(),
                            Some(serde_json::Value::String(text)) => text
                                .split(',')
                                .map(str::trim)
                                .filter(|node| !node.is_empty())
                                .map(str::to_string)
                                .collect(),
                            _ => Vec::new(),
                        };
                        if let Some(graph) = &mut state_graph {
                            if name.is_empty() {
                                ("bundle name is required".to_string(), true)
                            } else if graph.set_bundle(&name, &pattern, nodes) {
                                let members = graph.bundle_member_titles(&name);
                                (
                                    format!(
                                        "bundle {name}: {} nodes [{}]",
                                        members.len(),
                                        members.join(", ")
                                    ),
                                    false,
                                )
                            } else {
                                ("could not set bundle".to_string(), true)
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_destroy_bundle" => {
                        let name = arguments
                            .get("name")
                            .and_then(|value| value.as_str())
                            .unwrap_or("");
                        if let Some(graph) = &mut state_graph {
                            if graph.remove_bundle(name) {
                                (format!("removed bundle {name}"), false)
                            } else {
                                (format!("no bundle named {name}"), true)
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_bundle_members" | "stream_bundle" => {
                        let name = arguments
                            .get("name")
                            .and_then(|value| value.as_str())
                            .unwrap_or("");
                        if let Some(graph) = &state_graph {
                            if graph.bundle(name).is_some() {
                                (graph.bundle_member_titles(name).join("\n"), false)
                            } else {
                                (format!("no bundle named {name}"), true)
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_list_bundles" => {
                        if let Some(graph) = &state_graph {
                            let lines: Vec<String> = graph
                                .bundles
                                .iter()
                                .map(|bundle| {
                                    format!(
                                        "{} pattern={:?} members=[{}]",
                                        bundle.name,
                                        bundle.pattern,
                                        graph.bundle_member_titles(&bundle.name).join(", ")
                                    )
                                })
                                .collect();
                            (lines.join("\n"), false)
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_select_bundle" => {
                        let name = arguments
                            .get("name")
                            .and_then(|value| value.as_str())
                            .unwrap_or("");
                        if let Some(graph) = &mut state_graph {
                            if graph.bundle(name).is_some() {
                                let members = graph.bundle_members(name);
                                let titles = graph.bundle_member_titles(name);
                                graph.set_selection(&members);
                                (
                                    format!(
                                        "selected {} nodes: {}",
                                        titles.len(),
                                        titles.join(", ")
                                    ),
                                    false,
                                )
                            } else {
                                (format!("no bundle named {name}"), true)
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_selection" => {
                        if let Some(graph) = &state_graph {
                            let titles: Vec<String> = graph
                                .selection()
                                .iter()
                                .filter_map(|id| graph.node(*id).map(|node| node.title.clone()))
                                .collect();
                            (titles.join("\n"), false)
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_save" => {
                        if let Some(graph) = &state_graph {
                            let target = arguments
                                .get("path")
                                .and_then(|value| value.as_str())
                                .map(std::path::PathBuf::from)
                                .or_else(|| state_file.clone());
                            match target {
                                Some(path) => match graph.to_scene_json(&graph.playback) {
                                    Ok(text) => match std::fs::write(&path, text) {
                                        Ok(()) => {
                                            if arguments.get("path").is_some() {
                                                state_file = Some(path.clone());
                                            }
                                            (format!("wrote {}", path.display()), false)
                                        }
                                        Err(error) => (format!("write failed: {error}"), true),
                                    },
                                    Err(error) => (format!("save failed: {error}"), true),
                                },
                                None => ("no file path".to_string(), true),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_cook" => {
                        if let Some(graph) = &mut state_graph {
                            graph.set_frame(1.0);
                            match graph.evaluate() {
                                Some(geometry) => (
                                    format!(
                                        "points {} prims {}",
                                        geometry.point_count(),
                                        geometry.prim_count()
                                    ),
                                    false,
                                ),
                                None => ("cook failed".to_string(), true),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_export" => {
                        let format = arguments
                            .get("format")
                            .and_then(|value| value.as_str())
                            .unwrap_or("");
                        let path = arguments
                            .get("path")
                            .and_then(|value| value.as_str())
                            .unwrap_or("");
                        if let Some(graph) = &mut state_graph {
                            graph.set_frame(1.0);
                            if format == "obj" {
                                match graph.evaluate() {
                                    Some(geometry) => {
                                        let mut out = String::new();
                                        for point in &geometry.positions {
                                            out.push_str(&format!(
                                                "v {} {} {}\n",
                                                point.x, point.y, point.z
                                            ));
                                        }
                                        for triangle in geometry.indices.chunks(3) {
                                            out.push_str(&format!(
                                                "f {} {} {}\n",
                                                triangle[0] + 1,
                                                triangle[1] + 1,
                                                triangle[2] + 1
                                            ));
                                        }
                                        match std::fs::write(path, out) {
                                            Ok(()) => (format!("wrote {path}"), false),
                                            Err(error) => (format!("write failed: {error}"), true),
                                        }
                                    }
                                    None => ("cook failed".to_string(), true),
                                }
                            } else if format == "usda" {
                                if let Some(file) = &state_file {
                                    match crate::headless::export_usd(
                                        file,
                                        std::path::Path::new(path),
                                        1.0,
                                    ) {
                                        Ok(()) => (format!("wrote {path}"), false),
                                        Err(error) => (format!("export failed: {error}"), true),
                                    }
                                } else {
                                    ("no file path".to_string(), true)
                                }
                            } else if format == "bgeo" || format == "bgeo.sc" {
                                match graph.evaluate() {
                                    Some(geometry) => {
                                        let path_compressed = crate::bgeo::path_is_compressed(
                                            std::path::Path::new(path),
                                        );
                                        let compress = format == "bgeo.sc" || path_compressed;
                                        match crate::bgeo::encode(&geometry, compress) {
                                            Ok(bytes) => match std::fs::write(path, bytes) {
                                                Ok(()) => (format!("wrote {path}"), false),
                                                Err(error) => {
                                                    (format!("write failed: {error}"), true)
                                                }
                                            },
                                            Err(error) => (format!("export failed: {error}"), true),
                                        }
                                    }
                                    None => ("cook failed".to_string(), true),
                                }
                            } else if format == "gltf" || format == "glb" {
                                match graph.evaluate() {
                                    Some(geometry) => {
                                        let material = graph
                                            .active_material_values(1.0)
                                            .map(|values| {
                                                crate::shader_export::material_from_values(&values)
                                            })
                                            .map(|material| {
                                                crate::shader_export::gltf_material(&material)
                                            })
                                            .transpose()
                                            .map_err(|error| format!("export failed: {error}"));
                                        let result = material.and_then(|material| {
                                            write_gltf_file(
                                                std::path::Path::new(path),
                                                &geometry,
                                                material.as_ref(),
                                            )
                                            .map(|()| path.to_string())
                                            .map_err(|error| format!("export failed: {error}"))
                                        });
                                        match result {
                                            Ok(target) => (format!("wrote {target}"), false),
                                            Err(error) => (error, true),
                                        }
                                    }
                                    None => ("cook failed".to_string(), true),
                                }
                            } else if format == "ply" || format == "pcf" {
                                match graph.evaluate() {
                                    Some(geometry) => {
                                        let cloud =
                                            crate::pointcloud::PointCloud::from_geometry(&geometry);
                                        let bytes = if format == "ply" {
                                            crate::pointcloud::write_ply(
                                                &cloud,
                                                crate::pointcloud::PlyFormat::Binary,
                                            )
                                        } else {
                                            crate::pointcloud::write_pcf(&cloud)
                                        };
                                        match bytes {
                                            Ok(bytes) => match std::fs::write(path, bytes) {
                                                Ok(()) => (format!("wrote {path}"), false),
                                                Err(error) => {
                                                    (format!("write failed: {error}"), true)
                                                }
                                            },
                                            Err(error) => (format!("export failed: {error}"), true),
                                        }
                                    }
                                    None => ("cook failed".to_string(), true),
                                }
                            } else {
                                ("unknown format".to_string(), true)
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_shot" | "stream_render" => {
                        let path = arguments
                            .get("path")
                            .and_then(|value| value.as_str())
                            .unwrap_or("");
                        let width = arguments
                            .get("width")
                            .and_then(|value| value.as_u64())
                            .unwrap_or(1440) as u32;
                        let height = arguments
                            .get("height")
                            .and_then(|value| value.as_u64())
                            .unwrap_or(900) as u32;
                        let frame = arguments
                            .get("frame")
                            .and_then(|value| value.as_f64())
                            .unwrap_or(1.0) as f32;
                        if let Some(file) = &state_file {
                            let prepared = (|| -> Result<crate::headless::StillRequest, String> {
                                let mut request = crate::headless::StillRequest::default();
                                request.path = std::path::PathBuf::from(path);
                                request.width = width;
                                request.height = height;
                                request.frame = frame;
                                if let Some(frames) =
                                    arguments.get("frames").and_then(|value| value.as_str())
                                {
                                    match parse_frame_range(frames) {
                                        Ok(range) => request.frames = Some(range),
                                        Err(error) => return Err(error),
                                    }
                                }
                                if let Some(format) =
                                    arguments.get("format").and_then(|value| value.as_str())
                                {
                                    request.format = format.to_ascii_lowercase();
                                }
                                if let Some(aov) =
                                    arguments.get("aov").and_then(|value| value.as_str())
                                {
                                    match crate::headless::parse_aov_list(aov) {
                                        Ok(list) => request.aovs = list,
                                        Err(error) => return Err(error),
                                    }
                                }
                                if let Some(mode) =
                                    arguments.get("aov_output").and_then(|value| value.as_str())
                                {
                                    request.aov_layers = !matches!(
                                        mode.to_ascii_lowercase().as_str(),
                                        "files" | "own" | "separate"
                                    );
                                }
                                if let Some(precision) =
                                    arguments.get("precision").and_then(|value| value.as_str())
                                {
                                    request.exr_half = !matches!(
                                        precision.to_ascii_lowercase().as_str(),
                                        "float" | "32" | "32-bit" | "32bit"
                                    );
                                }
                                if let Some(overwrite) =
                                    arguments.get("overwrite").and_then(|value| value.as_bool())
                                {
                                    request.overwrite = overwrite;
                                }
                                if let Some(samples) =
                                    arguments.get("samples").and_then(|value| value.as_u64())
                                {
                                    request.samples = samples as u32;
                                }
                                if let Some(path_trace) = arguments
                                    .get("path_trace")
                                    .and_then(|value| value.as_bool())
                                {
                                    request.path_trace = path_trace;
                                }
                                if let Some(bounces) =
                                    arguments.get("bounces").and_then(|value| value.as_u64())
                                {
                                    request.bounces = bounces as u32;
                                }
                                if let Some(distance) = arguments
                                    .get("focus_distance")
                                    .and_then(|value| value.as_f64())
                                {
                                    request.focus_distance = Some(distance as f32);
                                }
                                if let Some(stop) =
                                    arguments.get("f_stop").and_then(|value| value.as_f64())
                                {
                                    request.f_stop = Some(stop as f32);
                                }
                                if let Some(window) =
                                    arguments.get("shutter").and_then(|value| value.as_f64())
                                {
                                    request.shutter = Some(window as f32);
                                }
                                if let Some(samples) = arguments
                                    .get("motion_samples")
                                    .and_then(|value| value.as_u64())
                                {
                                    request.motion_samples = Some(samples as u32);
                                }
                                Ok(request)
                            })();
                            match prepared {
                                Ok(request) => {
                                    match crate::headless::render_scene(file, &request) {
                                        Ok(()) => (format!("wrote {path}"), false),
                                        Err(error) => (format!("shot failed: {error}"), true),
                                    }
                                }
                                Err(error) => (format!("shot failed: {error}"), true),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_chop_list" | "stream_chop_cook" => {
                        let net = arguments.get("net").and_then(|value| value.as_str());
                        let frame = arguments
                            .get("frame")
                            .and_then(|value| {
                                value
                                    .as_f64()
                                    .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                            })
                            .unwrap_or(1.0) as f32;
                        if let Some(graph) = &state_graph {
                            match graph.chop_network(net) {
                                Some(id) => match graph.chop_run_at(id, frame) {
                                    Ok((settings, channels, report)) => {
                                        let title = graph
                                            .node(id)
                                            .map(|node| node.title.clone())
                                            .unwrap_or_default();
                                        let mut lines = vec![format!(
                                            "chop {title} frame {frame:.0}: {} channels, {:.0} Hz, {:.0} fps",
                                            channels.len(),
                                            settings.rate,
                                            settings.fps
                                        )];
                                        for channel in &channels {
                                            let low = channel
                                                .samples
                                                .iter()
                                                .copied()
                                                .fold(f32::INFINITY, f32::min);
                                            let high = channel
                                                .samples
                                                .iter()
                                                .copied()
                                                .fold(f32::NEG_INFINITY, f32::max);
                                            lines.push(format!(
                                                "{} samples {} rate {:.0} range {:.4} {:.4} value {:.6}",
                                                channel.name,
                                                channel.samples.len(),
                                                channel.rate,
                                                if low.is_finite() { low } else { 0.0 },
                                                if high.is_finite() { high } else { 0.0 },
                                                channel.at_frame(frame, settings.start, settings.fps)
                                            ));
                                        }
                                        for target in &report.export_targets {
                                            lines.push(format!(
                                                "export {} channel {} value {:.6}",
                                                target.target_text(),
                                                target.channel,
                                                target.at_frame(frame)
                                            ));
                                        }
                                        (lines.join("\n"), false)
                                    }
                                    Err(error) => (error, true),
                                },
                                None => (
                                    match net {
                                        Some(name) => format!("no CHOP Network named {name}"),
                                        None => "no CHOP Network in scene".to_string(),
                                    },
                                    true,
                                ),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_chop_eval" => {
                        let net = arguments.get("net").and_then(|value| value.as_str());
                        let channel = arguments.get("channel").and_then(|value| value.as_str());
                        let frame = arguments
                            .get("frame")
                            .and_then(|value| {
                                value
                                    .as_f64()
                                    .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                            })
                            .unwrap_or(1.0) as f32;
                        if let Some(graph) = &state_graph {
                            match graph.chop_network(net) {
                                Some(id) => match graph.chop_run_at(id, frame) {
                                    Ok((settings, channels, _)) => {
                                        let lines: Vec<String> = channels
                                            .iter()
                                            .filter(|item| {
                                                channel.is_none_or(|wanted| {
                                                    item.name.eq_ignore_ascii_case(wanted.trim())
                                                })
                                            })
                                            .map(|item| {
                                                format!(
                                                    "{} = {:.6}",
                                                    item.name,
                                                    item.at_frame(
                                                        frame,
                                                        settings.start,
                                                        settings.fps
                                                    )
                                                )
                                            })
                                            .collect();
                                        (lines.join("\n"), false)
                                    }
                                    Err(error) => (error, true),
                                },
                                None => (
                                    match net {
                                        Some(name) => format!("no CHOP Network named {name}"),
                                        None => "no CHOP Network in scene".to_string(),
                                    },
                                    true,
                                ),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_chop_export" => {
                        let net = arguments.get("net").and_then(|value| value.as_str());
                        let channel = arguments.get("channel").and_then(|value| value.as_str());
                        let target = arguments
                            .get("target")
                            .and_then(|value| value.as_str())
                            .map(str::to_string)
                            .or_else(|| {
                                let node = arguments.get("node")?.as_str()?;
                                let param = arguments.get("param")?.as_str()?;
                                Some(format!("{node}.{param}"))
                            })
                            .unwrap_or_default();
                        let frame = arguments
                            .get("frame")
                            .and_then(|value| {
                                value
                                    .as_f64()
                                    .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                            })
                            .unwrap_or(1.0) as f32;
                        if let Some(graph) = &mut state_graph {
                            match graph.chop_network(net) {
                                Some(id) => {
                                    if let Err(error) = validate_chop_target(graph, &target) {
                                        (error, true)
                                    } else {
                                        match graph.set_chop_export(id, &target, channel) {
                                            Ok(_) => match graph.chop_run_at(id, frame) {
                                                Ok((_, _, report)) => {
                                                    let lines: Vec<String> = report
                                                        .export_targets
                                                        .iter()
                                                        .map(|binding| {
                                                            format!(
                                                                "export {} <- channel {} value {:.6}",
                                                                binding.target_text(),
                                                                binding.channel,
                                                                binding.at_frame(frame)
                                                            )
                                                        })
                                                        .collect();
                                                    (lines.join("\n"), false)
                                                }
                                                Err(error) => (error, true),
                                            },
                                            Err(error) => (error, true),
                                        }
                                    }
                                }
                                None => (
                                    match net {
                                        Some(name) => format!("no CHOP Network named {name}"),
                                        None => "no CHOP Network in scene".to_string(),
                                    },
                                    true,
                                ),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_chop_unexport" => {
                        let net = arguments.get("net").and_then(|value| value.as_str());
                        let target = arguments
                            .get("target")
                            .and_then(|value| value.as_str())
                            .map(str::to_string)
                            .or_else(|| {
                                let node = arguments.get("node")?.as_str()?;
                                let param = arguments.get("param")?.as_str();
                                Some(match param {
                                    Some(param) => format!("{node}.{param}"),
                                    None => node.to_string(),
                                })
                            })
                            .unwrap_or_default();
                        if let Some(graph) = &mut state_graph {
                            match graph.chop_network(net) {
                                Some(id) => match graph.remove_chop_exports(id, &target) {
                                    Ok(count) => (format!("removed {count} export(s)"), false),
                                    Err(error) => (error, true),
                                },
                                None => (
                                    match net {
                                        Some(name) => format!("no CHOP Network named {name}"),
                                        None => "no CHOP Network in scene".to_string(),
                                    },
                                    true,
                                ),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_chop_bake" => {
                        let net = arguments.get("net").and_then(|value| value.as_str());
                        let channel = arguments.get("channel").and_then(|value| value.as_str());
                        let target = arguments
                            .get("target")
                            .and_then(|value| value.as_str())
                            .map(str::to_string)
                            .or_else(|| {
                                let node = arguments.get("node")?.as_str()?;
                                let param = arguments.get("param")?.as_str()?;
                                Some(format!("{node}.{param}"))
                            })
                            .unwrap_or_default();
                        let interp_name = arguments
                            .get("interp")
                            .and_then(|value| value.as_str())
                            .unwrap_or("linear");
                        match crate::anim::Interpolation::from_label(interp_name) {
                            None => (
                                format!(
                                    "unknown interpolation {interp_name}; use smooth, linear, hold or bezier"
                                ),
                                true,
                            ),
                            Some(interp) => {
                                if let Some(graph) = &mut state_graph {
                                    match graph.chop_network(net) {
                                        Some(id) => {
                                            let frame = arguments
                                                .get("frame")
                                                .and_then(|value| {
                                                    value.as_f64().or_else(|| {
                                                        value
                                                            .as_str()
                                                            .and_then(|text| text.parse().ok())
                                                    })
                                                })
                                                .unwrap_or(graph.playback.frame as f64)
                                                as f32;
                                            graph.set_frame(frame);
                                            match graph
                                                .bake_chop_channel(id, channel, &target, interp)
                                            {
                                                Ok((keys, components)) => (
                                                    format!(
                                                        "baked {keys} {} into {target} ({components} channel{}, {})",
                                                        if keys == 1 { "key" } else { "keys" },
                                                        if components == 1 { "" } else { "s" },
                                                        interp.label()
                                                    ),
                                                    false,
                                                ),
                                                Err(error) => (error, true),
                                            }
                                        }
                                        None => (
                                            match net {
                                                Some(name) => {
                                                    format!("no CHOP Network named {name}")
                                                }
                                                None => "no CHOP Network in scene".to_string(),
                                            },
                                            true,
                                        ),
                                    }
                                } else {
                                    ("no scene open".to_string(), true)
                                }
                            }
                        }
                    }
                    "stream_top_cook" | "stream_top_plan" => {
                        let run = tool_name == "stream_top_cook";
                        let net = arguments.get("net").and_then(|value| value.as_str());
                        let workers = arguments
                            .get("workers")
                            .and_then(|value| value.as_u64())
                            .unwrap_or(4) as usize;
                        let cache = arguments
                            .get("cache")
                            .and_then(|value| value.as_str())
                            .unwrap_or("")
                            .to_string();
                        let log = arguments
                            .get("log")
                            .and_then(|value| value.as_str())
                            .map(str::to_string);
                        let frame = arguments.get("frame").and_then(|value| {
                            value
                                .as_f64()
                                .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                        });
                        if let Some(graph) = &mut state_graph {
                            if let Some(frame) = frame {
                                graph.set_frame(frame as f32);
                            }
                            match graph.top_network(net) {
                                Some(id) => {
                                    let title = graph
                                        .node(id)
                                        .map(|node| node.title.clone())
                                        .unwrap_or_default();
                                    let mut options = if run {
                                        crate::top::Options::run(cache)
                                    } else {
                                        crate::top::Options::plan(cache)
                                    }
                                    .workers(workers);
                                    if let Some(log) = log {
                                        options = options.log(log);
                                    }
                                    match graph.top_cook_at(id, &options) {
                                        Ok(cook) => (top_report_text(&title, &cook), false),
                                        Err(error) => (error, true),
                                    }
                                }
                                None => (
                                    match net {
                                        Some(name) => format!("no TOP Network named {name}"),
                                        None => "no TOP Network in scene".to_string(),
                                    },
                                    true,
                                ),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_cop_cook" | "stream_cop_info" => {
                        let net = arguments.get("net").and_then(|value| value.as_str());
                        let out = arguments
                            .get("out")
                            .and_then(|value| value.as_str())
                            .map(str::to_string);
                        let frame = arguments.get("frame").and_then(|value| {
                            value
                                .as_f64()
                                .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                        });
                        if let Some(graph) = &mut state_graph {
                            if let Some(frame) = frame {
                                graph.set_frame(frame as f32);
                            }
                            match graph.cop_network(net) {
                                Some(id) => {
                                    let title = graph
                                        .node(id)
                                        .map(|node| node.title.clone())
                                        .unwrap_or_default();
                                    match graph.cop_cook_at(id) {
                                        Ok((image, report)) => {
                                            let mut text = cop_report_text(&title, &report);
                                            if tool_name == "stream_cop_info" {
                                                if let Ok((cop_graph, _)) = graph.cop_graph_at(id) {
                                                    for node in &cop_graph.nodes {
                                                        text.push_str(&format!(
                                                            "\nCOP node {} {} name={} inputs={:?}",
                                                            node.id,
                                                            node.kind,
                                                            node.label(),
                                                            node.inputs
                                                        ));
                                                    }
                                                }
                                            }
                                            if let Some(out) = out {
                                                match crate::cop::write_png(
                                                    std::path::Path::new(&out),
                                                    &image,
                                                ) {
                                                    Ok(()) => {
                                                        text.push_str(&format!(
                                                            "\nCOP wrote {out}"
                                                        ));
                                                        (text, false)
                                                    }
                                                    Err(error) => (error, true),
                                                }
                                            } else {
                                                (text, false)
                                            }
                                        }
                                        Err(error) => (error, true),
                                    }
                                }
                                None => (
                                    match net {
                                        Some(name) => format!("no COP Network named {name}"),
                                        None => "no COP Network in scene".to_string(),
                                    },
                                    true,
                                ),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_farm_submit" => {
                        let server = arguments
                            .get("server")
                            .and_then(|value| value.as_str())
                            .unwrap_or(crate::farm::DEFAULT_SERVER)
                            .to_string();
                        let result = (|| -> Result<String, String> {
                            let scene_path = arguments
                                .get("scene")
                                .and_then(|value| value.as_str())
                                .ok_or_else(|| "scene path is required".to_string())?;
                            let scene_text = std::fs::read_to_string(scene_path)
                                .map_err(|error| format!("could not read {scene_path}: {error}"))?;
                            let mut request = crate::farm::JobRequest::new(scene_text);
                            if let Some(name) =
                                arguments.get("name").and_then(|value| value.as_str())
                            {
                                request.name = name.to_string();
                            }
                            if let Some(frames) =
                                arguments.get("frames").and_then(|value| value.as_str())
                            {
                                let (start, end, step) = crate::farm::parse_frames(frames)?;
                                request.start = start;
                                request.end = end;
                                request.step = step;
                            }
                            if let Some(value) =
                                arguments.get("start").and_then(|value| value.as_i64())
                            {
                                request.start = value as i32;
                            }
                            if let Some(value) =
                                arguments.get("end").and_then(|value| value.as_i64())
                            {
                                request.end = value as i32;
                            }
                            if let Some(value) =
                                arguments.get("step").and_then(|value| value.as_i64())
                            {
                                request.step = (value as i32).max(1);
                            }
                            if let Some(value) =
                                arguments.get("chunk_size").and_then(|value| value.as_i64())
                            {
                                request.chunk_size = (value as i32).max(1);
                            }
                            if let Some(value) =
                                arguments.get("priority").and_then(|value| value.as_i64())
                            {
                                request.priority = value as i32;
                            }
                            match arguments.get("depends_on") {
                                Some(serde_json::Value::Array(items)) => {
                                    for item in items {
                                        if let Some(id) = item.as_u64() {
                                            request.depends_on.push(id);
                                        } else if let Some(id) = item
                                            .as_str()
                                            .and_then(|text| text.trim().parse::<u64>().ok())
                                        {
                                            request.depends_on.push(id);
                                        }
                                    }
                                }
                                Some(serde_json::Value::String(text)) => {
                                    for part in text.split([',', ' ']) {
                                        let part = part.trim();
                                        if part.is_empty() {
                                            continue;
                                        }
                                        let id = part
                                            .parse::<u64>()
                                            .map_err(|_| format!("bad dependency id '{part}'"))?;
                                        request.depends_on.push(id);
                                    }
                                }
                                Some(serde_json::Value::Number(number)) => {
                                    if let Some(id) = number.as_u64() {
                                        request.depends_on.push(id);
                                    }
                                }
                                _ => {}
                            }
                            if let Some(output) =
                                arguments.get("output").and_then(|value| value.as_str())
                            {
                                request.output = output.to_string();
                            }
                            if let Some(format) =
                                arguments.get("format").and_then(|value| value.as_str())
                            {
                                request.format = format.to_string();
                            } else if arguments.get("output").is_some() {
                                request.format.clear();
                            }
                            if let Some(value) =
                                arguments.get("width").and_then(|value| value.as_u64())
                            {
                                request.width = value as u32;
                            }
                            if let Some(value) =
                                arguments.get("height").and_then(|value| value.as_u64())
                            {
                                request.height = value as u32;
                            }
                            if let Some(value) =
                                arguments.get("samples").and_then(|value| value.as_u64())
                            {
                                request.samples = value as u32;
                            }
                            if let Some(value) =
                                arguments.get("bounces").and_then(|value| value.as_u64())
                            {
                                request.bounces = value as u32;
                            }
                            if let Some(value) = arguments
                                .get("path_trace")
                                .and_then(|value| value.as_bool())
                            {
                                request.path_trace = value;
                            }
                            if let Some(value) =
                                arguments.get("overwrite").and_then(|value| value.as_bool())
                            {
                                request.overwrite = value;
                            }
                            let detail = crate::farm::client_submit(&server, &request)?;
                            serde_json::to_string_pretty(&detail).map_err(|error| error.to_string())
                        })();
                        match result {
                            Ok(text) => (text, false),
                            Err(error) => (error, true),
                        }
                    }
                    "stream_farm_list" => {
                        let server = arguments
                            .get("server")
                            .and_then(|value| value.as_str())
                            .unwrap_or(crate::farm::DEFAULT_SERVER);
                        match crate::farm::client_snapshot(server).and_then(|snapshot| {
                            serde_json::to_string_pretty(&snapshot)
                                .map_err(|error| error.to_string())
                        }) {
                            Ok(text) => (text, false),
                            Err(error) => (error, true),
                        }
                    }
                    "stream_farm_status" | "stream_farm_pause" | "stream_farm_resume"
                    | "stream_farm_cancel" | "stream_farm_retry" => {
                        let server = arguments
                            .get("server")
                            .and_then(|value| value.as_str())
                            .unwrap_or(crate::farm::DEFAULT_SERVER);
                        let id = arguments.get("id").and_then(|value| {
                            value.as_u64().or_else(|| {
                                value
                                    .as_str()
                                    .and_then(|text| text.trim().parse::<u64>().ok())
                            })
                        });
                        let result = match (tool_name, id) {
                            (_, None) => Err("id is required".to_string()),
                            ("stream_farm_status", Some(id)) => crate::farm::client_job(server, id),
                            (_, Some(id)) => crate::farm::client_action(
                                server,
                                id,
                                tool_name.trim_start_matches("stream_farm_"),
                            ),
                        };
                        match result.and_then(|detail| {
                            serde_json::to_string_pretty(&detail).map_err(|error| error.to_string())
                        }) {
                            Ok(text) => (text, false),
                            Err(error) => (error, true),
                        }
                    }
                    "stream_list_node_types" => (
                        crate::nodes::NodeKind::PRIMARY
                            .iter()
                            .map(|kind| kind.label().to_string())
                            .collect::<Vec<_>>()
                            .join("\n"),
                        false,
                    ),
                    "stream_add_obj" => {
                        if let Some(graph) = &mut state_graph {
                            let kind_name = arguments
                                .get("kind")
                                .and_then(|value| value.as_str())
                                .unwrap_or("");
                            let kind = match kind_name.to_lowercase().as_str() {
                                "geo" => Some(crate::nodes::NodeKind::ObjGeo),
                                "xform" => Some(crate::nodes::NodeKind::ObjXform),
                                "merge" | "merge_obj" => Some(crate::nodes::NodeKind::ObjMerge),
                                "instance" | "instance_obj" => {
                                    Some(crate::nodes::NodeKind::ObjInstance)
                                }
                                "null" | "null_obj" => Some(crate::nodes::NodeKind::ObjNull),
                                "cam" | "camera" | "objcam" => Some(crate::nodes::NodeKind::ObjCam),
                                "light" | "objlight" => Some(crate::nodes::NodeKind::ObjLight),
                                _ => None,
                            };
                            match kind {
                                Some(kind) => {
                                    let title =
                                        arguments.get("title").and_then(|value| value.as_str());
                                    let id = if let Some(title) = title {
                                        graph.add_node_with(
                                            title.to_string(),
                                            kind,
                                            crate::nodes::defaults(kind),
                                            crate::anim::Anim::new(),
                                            [32.0, 32.0],
                                        )
                                    } else {
                                        graph.add_node(kind, [32.0, 32.0])
                                    };
                                    if let Some(parent) =
                                        arguments.get("parent").and_then(|value| value.as_str())
                                    {
                                        let _ = graph.set_obj_parent(id, parent);
                                    }
                                    (
                                        format!(
                                            "added object {} ({})",
                                            graph.node(id).unwrap().title,
                                            kind.label()
                                        ),
                                        false,
                                    )
                                }
                                None => ("unknown object type".to_string(), true),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_set_parent" => {
                        if let Some(graph) = &mut state_graph {
                            let node_name = arguments
                                .get("node")
                                .and_then(|value| value.as_str())
                                .unwrap_or("");
                            let parent = arguments
                                .get("parent")
                                .and_then(|value| value.as_str())
                                .unwrap_or("");
                            match find_node_by_path(graph, node_name) {
                                Some(id) => match graph.set_obj_parent(id, parent) {
                                    Ok(()) => ("parent set".to_string(), false),
                                    Err(error) => (error, true),
                                },
                                None => ("node not found".to_string(), true),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_cook_obj" => {
                        if let Some(graph) = &mut state_graph {
                            if let Some(node_name) =
                                arguments.get("node").and_then(|value| value.as_str())
                            {
                                if let Some(id) = find_node_by_path(graph, node_name) {
                                    graph.display = Some(id);
                                }
                            }
                            graph.set_frame(1.0);
                            match graph.evaluate() {
                                Some(geometry) => (
                                    format!(
                                        "points {} prims {}",
                                        geometry.point_count(),
                                        geometry.prim_count()
                                    ),
                                    false,
                                ),
                                None => ("cook failed".to_string(), true),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_apex_rig" => {
                        if let Some(graph) = &mut state_graph {
                            let count = arguments
                                .get("joints")
                                .and_then(|value| value.as_i64())
                                .unwrap_or(4)
                                .clamp(1, 64) as usize;
                            let mut joints = Vec::new();
                            for index in 0..count {
                                joints.push(crate::graph::ApexJoint {
                                    name: format!("joint_{}", index),
                                    parent: if index == 0 { None } else { Some(index - 1) },
                                    rest_t: glam::Vec3::new(index as f32 * 1.0, 0.0, 0.0),
                                    rest_r: glam::Vec3::ZERO,
                                    rest_s: glam::Vec3::ONE,
                                    local_r: glam::Vec3::ZERO,
                                });
                            }
                            // A simple skinned strip along the chain.
                            let mut points = Vec::new();
                            let mut bone = Vec::new();
                            let mut weight = Vec::new();
                            for index in 0..count {
                                points.push(glam::Vec3::new(index as f32, 0.0, 0.0));
                                bone.push(index);
                                weight.push(1.0);
                            }
                            graph.apex = crate::graph::ApexState {
                                joints,
                                clips: Vec::new(),
                                active_clip: None,
                                skin: Some(crate::graph::ApexSkin {
                                    points,
                                    bone,
                                    weight,
                                }),
                                frame: 1.0,
                            };
                            (format!("rig {} joints", count), false)
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_apex_pose" => {
                        if let Some(graph) = &mut state_graph {
                            let joint = arguments
                                .get("joint")
                                .and_then(|value| value.as_i64())
                                .unwrap_or(0) as usize;
                            let rx = arguments
                                .get("rx")
                                .and_then(|value| value.as_f64())
                                .unwrap_or(0.0) as f32;
                            let ry = arguments
                                .get("ry")
                                .and_then(|value| value.as_f64())
                                .unwrap_or(0.0) as f32;
                            let rz = arguments
                                .get("rz")
                                .and_then(|value| value.as_f64())
                                .unwrap_or(0.0) as f32;
                            if joint < graph.apex.joints.len() {
                                graph.apex.joints[joint].local_r = glam::Vec3::new(rx, ry, rz);
                                ("posed".to_string(), false)
                            } else {
                                ("joint not found".to_string(), true)
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_vellum_sim" => {
                        use crate::nodes::{Value, Values};
                        let number = |name: &str, fallback: f32| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_f64())
                                .map(|value| value as f32)
                                .unwrap_or(fallback)
                        };
                        let text = |name: &str, fallback: &str| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_str())
                                .unwrap_or(fallback)
                                .to_string()
                        };
                        let flag = |name: &str, fallback: bool| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_bool())
                                .unwrap_or(fallback)
                        };
                        let values = Values(vec![
                            Value::Float(number("time", 0.5)),
                            Value::Float(number("gravity", -9.8)),
                            Value::Float(number("stiffness", 0.8)),
                            Value::Int(number("iterations", 4.0).round() as i32),
                            Value::Text(text("pin", "border")),
                            Value::Float(number("floor", 0.0)),
                            Value::Float(number("damping", 0.02)),
                            Value::Bool(false),
                            Value::Text(text("stitch_a", "")),
                            Value::Text(text("stitch_b", "")),
                            Value::Float(number("stitch_strength", 0.8)),
                            Value::Float(number("stitch_distance", 0.15)),
                            Value::Float(number("tear", 0.0)),
                            Value::Float(number("plasticity", 0.0)),
                            Value::Float(number("plastic_falloff", 0.5)),
                            Value::Bool(flag("self_collision", false)),
                            Value::Float(number("self_thickness", 0.03)),
                            Value::Float(number("self_skip", 0.02)),
                            Value::Int(number("substeps", 4.0).round() as i32),
                        ]);
                        let mut config = crate::sim::VellumConfig::from_values(&values);
                        let pull = text("pull", "");
                        if !pull.trim().is_empty() {
                            let parts: Vec<f32> = pull
                                .split(',')
                                .filter_map(|part| part.trim().parse::<f32>().ok())
                                .collect();
                            if parts.len() == 3 {
                                config.external = glam::Vec3::new(parts[0], parts[1], parts[2]);
                            }
                        }
                        let input = if flag("input", false) {
                            match &mut state_graph {
                                Some(graph) => graph.evaluate(),
                                None => None,
                            }
                        } else {
                            None
                        };
                        let steps = arguments
                            .get("steps")
                            .and_then(|value| value.as_i64())
                            .map(|steps| steps.max(0) as usize)
                            .unwrap_or_else(|| {
                                (number("time", 0.5) * 60.0).ceil().clamp(0.0, 240.0) as usize
                            });
                        let out = crate::sim::vellum_solve(input.as_deref(), &config, steps);
                        let detail = |name: &str| -> f32 {
                            out.detail_attributes
                                .floats
                                .get(name)
                                .and_then(|values| values.first().copied())
                                .unwrap_or(0.0)
                        };
                        let torn = out
                            .groups
                            .points
                            .get("tear")
                            .map(|points| points.len())
                            .unwrap_or(0);
                        (
                            format!(
                                "points {} links {:.0} stitches {:.0} broken {:.0} broken_stitches {:.0} tear_points {torn} collisions {:.0} rest_scale {:.3} stiffness {:.3}",
                                out.point_count(),
                                detail("vellum_links"),
                                detail("vellum_stitches"),
                                detail("vellum_broken"),
                                detail("vellum_broken_stitches"),
                                detail("vellum_self_collisions"),
                                detail("vellum_plastic_rest_scale"),
                                detail("vellum_stiffness"),
                            ),
                            false,
                        )
                    }
                    "stream_flip_sim" => {
                        use crate::nodes::{Value, Values};
                        let number = |name: &str, fallback: f32| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_f64())
                                .map(|value| value as f32)
                                .unwrap_or(fallback)
                        };
                        let integer = |name: &str, fallback: i32| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_f64())
                                .map(|value| value.round() as i32)
                                .unwrap_or(fallback)
                        };
                        let text = |name: &str, fallback: &str| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_str())
                                .unwrap_or(fallback)
                                .to_string()
                        };
                        let flag = |name: &str, fallback: bool| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_bool())
                                .unwrap_or(fallback)
                        };
                        let vector = |name: &str, fallback: glam::Vec3| {
                            text(name, "")
                                .split(',')
                                .filter_map(|part| part.trim().parse::<f32>().ok())
                                .collect::<Vec<f32>>()
                                .try_into()
                                .ok()
                                .map(|parts: [f32; 3]| {
                                    glam::Vec3::new(parts[0], parts[1], parts[2])
                                })
                                .unwrap_or(fallback)
                        };
                        let cache = text("cache", "stream_flip_cache");
                        let values = Values(vec![
                            Value::Float(number("frame", 24.0)),
                            Value::Float(number("separation", 0.11)),
                            Value::Int(integer("grid", 24)),
                            Value::Float(number("gravity", -9.8)),
                            Value::Float(number("viscosity", 0.08)),
                            Value::Float(number("surface_tension", 0.12)),
                            Value::Int(integer("substeps", 2)),
                            Value::Bool(flag("reseed", true)),
                            Value::Float(number("vorticity", 0.3)),
                            Value::Float(number("flip", 0.95)),
                            Value::Vec3(vector("container", glam::Vec3::new(2.4, 2.4, 2.4))),
                            Value::Int(integer("start", 1)),
                            Value::Int(integer("end", 48)),
                            Value::Float(number("fps", 24.0)),
                            Value::Int(integer("seed", 1)),
                            Value::Text(cache.clone()),
                            Value::Bool(flag("write", false)),
                            Value::Bool(flag("read", true)),
                            Value::Bool(flag("open_top", true)),
                        ]);
                        let path = text("input", "");
                        let loaded = if path.trim().is_empty() {
                            Ok(None)
                        } else {
                            crate::import::load_path(&path).map(Some)
                        };
                        match loaded {
                            Err(error) => (format!("flip: cannot read {path}: {error}"), true),
                            Ok(input) => {
                                let out = crate::flip::solve_geometry(input.as_ref(), &values);
                                match crate::flip::last_error() {
                                    Some(error) => (format!("flip: {error}"), true),
                                    None => (flip_summary(&out, &values, &cache), false),
                                }
                            }
                        }
                    }
                    "stream_pyro_sim" => {
                        use crate::nodes::{Value, Values};
                        let number = |name: &str, fallback: f32| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_f64())
                                .map(|value| value as f32)
                                .unwrap_or(fallback)
                        };
                        let integer = |name: &str, fallback: i32| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_f64())
                                .map(|value| value.round() as i32)
                                .unwrap_or(fallback)
                        };
                        let text = |name: &str, fallback: &str| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_str())
                                .unwrap_or(fallback)
                                .to_string()
                        };
                        let vector = |name: &str, fallback: glam::Vec3| {
                            text(name, "")
                                .split(',')
                                .filter_map(|part| part.trim().parse::<f32>().ok())
                                .collect::<Vec<f32>>()
                                .try_into()
                                .ok()
                                .map(|parts: [f32; 3]| {
                                    glam::Vec3::new(parts[0], parts[1], parts[2])
                                })
                                .unwrap_or(fallback)
                        };
                        let values = Values(vec![
                            Value::Float(number("frame", 24.0)),
                            Value::Float(number("voxel", 0.14)),
                            Value::Vec3(vector("container", glam::Vec3::new(2.0, 3.0, 2.0))),
                            Value::Float(number("buoyancy", 4.0)),
                            Value::Float(number("dissipation", 0.4)),
                            Value::Float(number("cooling", 1.2)),
                            Value::Float(number("turbulence", 1.0)),
                            Value::Float(number("turbulence_freq", 1.6)),
                            Value::Float(number("fuel", 1.0)),
                            Value::Float(number("burn_temp", 1.2)),
                            Value::Float(number("burn_rate", 2.0)),
                            Value::Int(integer("divergence", 12)),
                            Value::Vec3(vector("wind", glam::Vec3::ZERO)),
                            Value::Float(number("source_radius", 0.35)),
                            Value::Int(integer("start", 1)),
                            Value::Int(integer("end", 48)),
                            Value::Float(number("fps", 24.0)),
                            Value::Int(integer("substeps", 2)),
                            Value::Int(integer("seed", 1)),
                        ]);
                        let path = text("source", "");
                        let loaded = if path.trim().is_empty() {
                            Ok(None)
                        } else {
                            crate::import::load_path(&path).map(Some)
                        };
                        match loaded {
                            Err(error) => (format!("pyro: cannot read {path}: {error}"), true),
                            Ok(source) => {
                                let out = crate::pyro::solve_geometry(source.as_ref(), &values);
                                (pyro_summary(&out), false)
                            }
                        }
                    }
                    "stream_ocean_sim" => mcp_ocean(&arguments),
                    "stream_mpm_sim" => match mcp_mpm(&arguments) {
                        Ok(text) => (text, false),
                        Err(error) => (format!("mpm: {error}"), true),
                    },
                    "stream_fem_sim" => match mcp_fem(&arguments) {
                        Ok(text) => (text, false),
                        Err(error) => (format!("fem: {error}"), true),
                    },
                    "stream_apex_cook" => {
                        if let Some(graph) = &mut state_graph {
                            if let Some(frame) =
                                arguments.get("frame").and_then(|value| value.as_f64())
                            {
                                graph.apex.frame = frame as f32;
                            }
                            if let Some(clip) =
                                arguments.get("clip").and_then(|value| value.as_str())
                            {
                                graph.apex.active_clip = Some(clip.to_string());
                            }
                            graph.set_frame(graph.apex.frame);
                            match crate::graph::apex_deform(&graph.apex, graph.apex.frame) {
                                Some(geometry) => (
                                    format!(
                                        "points {} prims {}",
                                        geometry.point_count(),
                                        geometry.prim_count()
                                    ),
                                    false,
                                ),
                                None => ("cook failed".to_string(), true),
                            }
                        } else {
                            ("no scene open".to_string(), true)
                        }
                    }
                    "stream_addons_install" => {
                        let path = arguments
                            .get("path")
                            .and_then(|value| value.as_str())
                            .unwrap_or("");
                        match crate::addons::store::install_file(std::path::Path::new(path)) {
                            Ok(asset) => (
                                format!(
                                    "Installed {}\n{}",
                                    asset.id,
                                    crate::addons::describe_asset(&asset)
                                ),
                                false,
                            ),
                            Err(error) => (format!("install failed: {error}"), true),
                        }
                    }
                    "stream_addons_list" => {
                        let assets = crate::addons::store::list();
                        if assets.is_empty() {
                            (
                                format!(
                                    "no add-ons installed (store: {})",
                                    crate::addons::store::dir_label()
                                ),
                                false,
                            )
                        } else {
                            let mut text = format!(
                                "{} add-on(s) in {}\n",
                                assets.len(),
                                crate::addons::store::dir_label()
                            );
                            for asset in &assets {
                                text.push_str(&crate::addons::describe_asset(asset));
                            }
                            (text, false)
                        }
                    }
                    "stream_addons_remove" => {
                        let target = arguments
                            .get("id")
                            .or_else(|| arguments.get("file"))
                            .or_else(|| arguments.get("type"))
                            .and_then(|value| value.as_str())
                            .unwrap_or("");
                        match crate::addons::store::remove(target) {
                            Ok(removed) => (
                                format!("Removed {} ({})", removed.id, removed.file_name),
                                false,
                            ),
                            Err(error) => (format!("remove failed: {error}"), true),
                        }
                    }
                    "stream_rig_pose" => {
                        let number = |name: &str, fallback: f32| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_f64())
                                .map(|value| value as f32)
                                .unwrap_or(fallback)
                        };
                        let integer = |name: &str, fallback: i32| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_f64())
                                .map(|value| value.round() as i32)
                                .unwrap_or(fallback)
                        };
                        let flag = |name: &str, fallback: bool| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_bool())
                                .unwrap_or(fallback)
                        };
                        let text = |name: &str, fallback: &str| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_str())
                                .unwrap_or(fallback)
                                .to_string()
                        };
                        let vector = |name: &str, fallback: glam::Vec3| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_str())
                                .and_then(|value| cli_rig_vec(value, "rig", name).ok())
                                .unwrap_or(fallback)
                        };
                        let frame = number("frame", 1.0);
                        let clip_name = text("clip_name", "");
                        if !clip_name.trim().is_empty() {
                            let clip_keys = text("clip_keys", "");
                            match crate::rigging::make_clip(
                                &clip_name,
                                &clip_keys,
                                number("clip_start", 0.0),
                                number("clip_end", 0.0),
                                number("clip_fps", 24.0),
                                flag("clip_looped", false),
                            ) {
                                Ok(clip) => crate::rigging::publish_clips(&[clip]),
                                Err(error) => {
                                    return Err(format!("rig: {error}"));
                                }
                            }
                        }
                        let skeleton = crate::rigging::Skeleton::chain(
                            integer("joints", 4).clamp(1, 64) as usize,
                            number("spacing", 0.8),
                            glam::Vec3::ZERO,
                            "joint",
                        );
                        let values = rig_pose_values(
                            frame,
                            clip_name.trim(),
                            integer("fk_joint", 1),
                            vector("rotate", glam::Vec3::ZERO),
                            vector("translate", glam::Vec3::ZERO),
                            flag("ik", false),
                            integer("ik_joint", 3),
                            vector("target", glam::Vec3::new(1.0, 1.5, 0.0)),
                            integer("chain", 3),
                            integer("iterations", 24),
                            number("tolerance", 0.001),
                            number("weight", 1.0),
                        );
                        match crate::rigging::pose_skeleton(&skeleton, &values, frame) {
                            Ok(outcome) => (rig_pose_readback(&skeleton, &outcome, frame), false),
                            Err(error) => (format!("rig: {error}"), true),
                        }
                    }
                    "stream_rig_clip" => {
                        let number = |name: &str, fallback: f32| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_f64())
                                .map(|value| value as f32)
                                .unwrap_or(fallback)
                        };
                        let flag = |name: &str, fallback: bool| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_bool())
                                .unwrap_or(fallback)
                        };
                        let text = |name: &str, fallback: &str| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_str())
                                .unwrap_or(fallback)
                                .to_string()
                        };
                        let name = text("name", "");
                        let keys = text("keys", "");
                        match crate::rigging::make_clip(
                            &name,
                            &keys,
                            number("start", 0.0),
                            number("end", 0.0),
                            number("fps", 24.0),
                            flag("looped", false),
                        ) {
                            Ok(clip) => {
                                let frames_text = text("frames", "1,13,25");
                                let frames: Vec<f32> = frames_text
                                    .split(',')
                                    .filter_map(|part| part.trim().parse::<f32>().ok())
                                    .collect();
                                let joint = arguments
                                    .get("joint")
                                    .and_then(|value| value.as_i64())
                                    .map(|joint| joint.max(0) as usize)
                                    .or_else(|| clip.animated_joints().first().copied())
                                    .unwrap_or(0);
                                let mut out = vec![crate::rigging::clip_summary(&clip)];
                                for frame in frames {
                                    let sampled = clip
                                        .sample(frame)
                                        .into_iter()
                                        .find(|sampled| sampled.joint == joint);
                                    match sampled {
                                        Some(sampled) => out.push(format!(
                                            "frame {frame:.0} joint {joint} rotation {} translation {}",
                                            rig_vec_text(sampled.rotation),
                                            rig_vec_text(sampled.translation)
                                        )),
                                        None => out.push(format!(
                                            "frame {frame:.0} joint {joint} has no keys"
                                        )),
                                    }
                                }
                                (out.join("\n"), false)
                            }
                            Err(error) => (format!("rig: {error}"), true),
                        }
                    }
                    "stream_apex_eval" => {
                        let number = |name: &str, fallback: f32| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_f64())
                                .map(|value| value as f32)
                                .unwrap_or(fallback)
                        };
                        let text = |name: &str, fallback: &str| {
                            arguments
                                .get(name)
                                .and_then(|value| value.as_str())
                                .unwrap_or(fallback)
                                .to_string()
                        };
                        let source = text("graph", "");
                        let source = source.trim();
                        let graph_text = if source.starts_with('{') {
                            source.to_string()
                        } else {
                            match std::fs::read_to_string(source) {
                                Ok(text) => text,
                                Err(error) => {
                                    return Err(format!("apex: cannot read {source}: {error}"));
                                }
                            }
                        };
                        match crate::apex::Graph::parse(&graph_text) {
                            Ok(graph) => {
                                let skeleton = crate::rigging::Skeleton::chain(
                                    arguments
                                        .get("joints")
                                        .and_then(|value| value.as_i64())
                                        .unwrap_or(4)
                                        .clamp(1, 64) as usize,
                                    number("spacing", 0.8),
                                    glam::Vec3::ZERO,
                                    "joint",
                                );
                                let frame = number("frame", 1.0);
                                match crate::apex::evaluate(&graph, &skeleton, frame, 24.0) {
                                    Ok(result) => {
                                        let rotations = result
                                            .rotations
                                            .iter()
                                            .enumerate()
                                            .filter(|(_, rotation)| {
                                                rotation.length_squared() > 1e-10
                                            })
                                            .map(|(joint, rotation)| {
                                                format!("{joint}:{}", rig_vec_text(*rotation))
                                            })
                                            .collect::<Vec<_>>()
                                            .join(" ");
                                        (
                                            format!(
                                                "apex nodes {} steps {} outputs {} frame {:.0} rotations [{}]",
                                                graph.nodes.len(),
                                                result.steps,
                                                result.outputs,
                                                frame,
                                                rotations
                                            ),
                                            false,
                                        )
                                    }
                                    Err(error) => (format!("apex: {error}"), true),
                                }
                            }
                            Err(error) => (format!("apex: {error}"), true),
                        }
                    }
                    _ => ("unknown tool".to_string(), true),
                };
                let tool_result =
                    serde_json::json!({"content":[{"type":"text","text":text}],"isError":is_error});
                (Some(tool_result), None)
            }
            "notifications/initialized" => (None, None),
            _ => (
                None,
                Some(serde_json::json!({"code":-32601,"message":"method not found"})),
            ),
        };

        if method.starts_with("notifications/") {
            continue;
        }
        if let Some(id) = id {
            let response = if let Some(error) = error {
                serde_json::json!({"jsonrpc":"2.0","id":id,"error":error})
            } else {
                serde_json::json!({"jsonrpc":"2.0","id":id,"result":result.unwrap_or(serde_json::json!({}))})
            };
            writeln!(stdout, "{}", response).ok();
            stdout.flush().ok();
        }
    }
    Ok(())
}
