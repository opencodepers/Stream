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

mod anim;
mod app;
mod attributes;
mod geometry;
mod graph;
mod hda;
mod icons;
mod import;
mod logo;
mod lucide;
mod network;
mod nodes;
mod panes;
mod png;
mod render;
mod shelf;
mod sim;
mod sop_attrs2;
mod sop_curves2;
mod sop_deform2;
mod sop_extra;
mod sop_ops;
mod sop_presets;
#[cfg(test)]
mod test_harness;
mod text;
mod theme;
mod vex;
mod viewport;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut shot_path = None;
    let mut shot_frame = 1.0f32;
    let mut index = 0;
    let mut export_icons = false;
    while index < args.len() {
        match args[index].as_str() {
            "--export-icons" => {
                // Regenerate the checked-in Windows icon from the same glyph
                // the app paints, so the taskbar can never drift from the UI.
                export_icons = true;
                index += 1;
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
            "-h" | "--help" => {
                println!("Stream");
                println!("  --shot <path>   capture the window to a PNG and exit");
                println!("  --frame <n>     frame used by --shot (default 1)");
                println!("  --export-icons  rewrite assets/stream.ico from the Stream mark");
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
    let shot = shot_path.map(|path| app::ShotRequest {
        path,
        frame: shot_frame,
    });

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1580.0, 950.0])
            .with_min_inner_size([1280.0, 680.0])
            .with_title("Stream")
            .with_app_id("Stream")
            .with_icon(std::sync::Arc::new(logo::icon_data(64))),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "Stream",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, shot)))),
    )
}
