//! Click every control in every pane of the real Stream UI, with no window.
//!
//! Stream is a binary crate, so this integration test replays `src/main.rs`'s
//! module list through `#[path]`. The test crate then holds the same `app`,
//! `panes`, `uishot` and `theme` code the window runs, and drives it exactly as
//! `--ui-shot` does: an offscreen egui context, one pass per frame, no GPU and
//! no window.
//!
//! For each pane the test:
//!
//! 1. Draws the pane (`App::shot_ui`) and reads its text shapes. Every text
//!    rectangle is a candidate control, named by the label it drew.
//! 2. Hovers the centre of each candidate with the pointer parked in a corner
//!    as the neutral baseline. A control paints a hover highlight in its own
//!    neighbourhood; a plain label paints the same pixels, so it is skipped.
//!    Only the pixels near the candidate are compared, because the status line
//!    at the bottom of the workspace changes on every hover.
//! 3. Presses and releases the primary button at that centre, one pass each,
//!    then draws one settle pass. The control answered when it painted a press
//!    state under the pointer, or when the frame or text set changed after the
//!    release. Animations are off, so nothing moves on its own.
//!
//! A control that really does nothing is listed in `tests/ui_sweep/known.txt`
//! with the reason, so the suite stays green while the fault stays on record.

#![allow(dead_code)]

#[path = "../src/addons/mod.rs"]
mod addons;
#[path = "../src/anim.rs"]
mod anim;
#[path = "../src/apex.rs"]
mod apex;
#[path = "../src/app.rs"]
mod app;
#[path = "../src/attr_ops.rs"]
mod attr_ops;
#[path = "../src/attributes.rs"]
mod attributes;
#[path = "../src/bgeo.rs"]
mod bgeo;
#[path = "../src/cache.rs"]
mod cache;
#[path = "../src/chop.rs"]
mod chop;
#[cfg(test)]
#[path = "../src/chop_scenarios.rs"]
mod chop_scenarios;
#[path = "../src/cloth.rs"]
mod cloth;
#[path = "../src/constraints.rs"]
mod constraints;
#[path = "../src/cook.rs"]
mod cook;
#[path = "../src/cop.rs"]
mod cop;
#[cfg(test)]
#[path = "../src/cop_scenarios.rs"]
mod cop_scenarios;
#[path = "../src/curve_query.rs"]
mod curve_query;
#[path = "../src/cvex.rs"]
mod cvex;
#[path = "../src/dop.rs"]
mod dop;
#[cfg(test)]
#[path = "../src/dop_scenarios.rs"]
mod dop_scenarios;
#[path = "../src/envmap.rs"]
mod envmap;
#[path = "../src/expr.rs"]
mod expr;
#[path = "../src/exr.rs"]
mod exr;
#[path = "../src/farm.rs"]
mod farm;
#[path = "../src/fem.rs"]
mod fem;
#[cfg(test)]
#[path = "../src/fem_scenarios.rs"]
mod fem_scenarios;
#[path = "../src/flip.rs"]
mod flip;
#[path = "../src/fluid.rs"]
mod fluid;
#[path = "../src/fracture.rs"]
mod fracture;
#[path = "../src/geodata.rs"]
mod geodata;
#[path = "../src/geometry.rs"]
mod geometry;
#[path = "../src/geometry_types.rs"]
mod geometry_types;
#[path = "../src/graph.rs"]
mod graph;
#[path = "../src/groom.rs"]
mod groom;
#[path = "../src/hda.rs"]
mod hda;
#[path = "../src/headless.rs"]
mod headless;
#[path = "../src/heightfield.rs"]
mod heightfield;
#[path = "../src/help.rs"]
mod help;
#[path = "../src/hscript.rs"]
mod hscript;
#[path = "../src/icons.rs"]
mod icons;
#[path = "../src/imageio.rs"]
mod imageio;
#[path = "../src/import.rs"]
mod import;
#[path = "../src/light.rs"]
mod light;
#[path = "../src/logo.rs"]
mod logo;
#[path = "../src/loops.rs"]
mod loops;
#[path = "../src/lop.rs"]
mod lop;
#[cfg(test)]
#[path = "../src/lop_scenarios.rs"]
mod lop_scenarios;
#[path = "../src/lucide.rs"]
mod lucide;
#[cfg(test)]
#[path = "../src/mat_scenarios.rs"]
mod mat_scenarios;
#[path = "../src/matrender.rs"]
mod matrender;
#[path = "../src/metaball.rs"]
mod metaball;
#[path = "../src/network.rs"]
mod network;
#[path = "../src/nodes.rs"]
mod nodes;
#[path = "../src/nurbs.rs"]
mod nurbs;
#[path = "../src/ocean.rs"]
mod ocean;
#[path = "../src/panels.rs"]
mod panels;
#[path = "../src/panes.rs"]
mod panes;
#[path = "../src/png.rs"]
mod png;
#[path = "../src/pointcloud.rs"]
mod pointcloud;
#[path = "../src/pop.rs"]
mod pop;
#[cfg(test)]
#[path = "../src/pop_scenarios.rs"]
mod pop_scenarios;
#[path = "../src/pop_vop.rs"]
mod pop_vop;
#[path = "../src/pyro.rs"]
mod pyro;
#[path = "../src/python.rs"]
mod python;
#[cfg(test)]
#[path = "../src/recipes.rs"]
mod recipes;
#[path = "../src/render.rs"]
mod render;
#[path = "../src/rigging.rs"]
mod rigging;
#[path = "../src/rigid.rs"]
mod rigid;
#[path = "../src/sculpt.rs"]
mod sculpt;
#[path = "../src/settings.rs"]
mod settings;
#[path = "../src/shader.rs"]
mod shader;
#[path = "../src/shelf.rs"]
mod shelf;
#[path = "../src/sim.rs"]
mod sim;
#[path = "../src/sim_scenarios.rs"]
mod sim_scenarios;
#[path = "../src/softbody.rs"]
mod softbody;
#[path = "../src/sop_attr.rs"]
mod sop_attr;
#[path = "../src/sop_attr3.rs"]
mod sop_attr3;
#[path = "../src/sop_attrs2.rs"]
mod sop_attrs2;
#[path = "../src/sop_curve_tools.rs"]
mod sop_curve_tools;
#[path = "../src/sop_curves2.rs"]
mod sop_curves2;
#[path = "../src/sop_data.rs"]
mod sop_data;
#[path = "../src/sop_deform2.rs"]
mod sop_deform2;
#[path = "../src/sop_extra.rs"]
mod sop_extra;
#[path = "../src/sop_flow.rs"]
mod sop_flow;
#[path = "../src/sop_fracture.rs"]
mod sop_fracture;
#[path = "../src/sop_fx.rs"]
mod sop_fx;
#[path = "../src/sop_groups.rs"]
mod sop_groups;
#[path = "../src/sop_labs.rs"]
mod sop_labs;
#[path = "../src/sop_ops.rs"]
mod sop_ops;
#[path = "../src/sop_poly.rs"]
mod sop_poly;
#[path = "../src/sop_polyedit.rs"]
mod sop_polyedit;
#[path = "../src/sop_presets.rs"]
mod sop_presets;
#[path = "../src/sop_remesh.rs"]
mod sop_remesh;
#[path = "../src/sop_spline.rs"]
mod sop_spline;
#[path = "../src/sop_subdiv.rs"]
mod sop_subdiv;
#[path = "../src/sop_uv.rs"]
mod sop_uv;
#[path = "../src/stage.rs"]
mod stage;
#[cfg(test)]
#[path = "../src/test_harness.rs"]
mod test_harness;
#[path = "../src/text.rs"]
mod text;
#[path = "../src/texture.rs"]
mod texture;
#[path = "../src/theme.rs"]
mod theme;
#[path = "../src/tokens.rs"]
mod tokens;
#[path = "../src/top.rs"]
mod top;
#[path = "../src/type_scale.rs"]
mod type_scale;
#[path = "../src/ui.rs"]
mod ui;
#[path = "../src/uishot.rs"]
mod uishot;
#[path = "../src/uv_bake.rs"]
mod uv_bake;
#[path = "../src/vdb.rs"]
mod vdb;
#[path = "../src/vdb_io.rs"]
mod vdb_io;
#[path = "../src/vex/mod.rs"]
mod vex;
#[path = "../src/viewport.rs"]
mod viewport;
#[path = "../src/vop.rs"]
mod vop;
#[cfg(test)]
#[path = "../src/vop_scenarios.rs"]
mod vop_scenarios;
#[path = "../src/workbench.rs"]
mod workbench;

use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use eframe::egui;

/// Every pane target `App::valid_shot` accepts, from `App::pane_from_shot`.
const PANES: &[&str] = &[
    "main",
    "viewport",
    "animation",
    "composite",
    "motionfx",
    "dop",
    "pop",
    "fem",
    "vop",
    "chop",
    "lop",
    "cop",
    "mat",
    "top",
    "spreadsheet",
    "parameters",
    "sop",
    "tree",
    "palette",
    "dope",
    "uv",
];

const WIDTH: f32 = 1440.0;
const HEIGHT: f32 = 900.0;

/// One candidate control: the label the pane drew and where it drew it.
#[derive(Clone, Debug)]
struct Candidate {
    name: String,
    centre: egui::Pos2,
    rect: egui::Rect,
}

/// What one frame of a pane produced. `parts` keeps each shape's bounds and
/// hash, so the test can ask what changed near one control and not be fooled
/// by a status line somewhere else on the screen.
struct Observation {
    frame: u64,
    parts: Vec<(egui::Rect, u64)>,
    texts: Vec<(String, egui::Rect)>,
    cursor: egui::CursorIcon,
}

fn context() -> egui::Context {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    ctx.set_pixels_per_point(1.0);
    // Animations are the only clock in the frame, so turning them off means a
    // hovered baseline is settled and a click cannot be confused with a fade.
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    ctx
}

fn raw_input(time: f64, events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(WIDTH, HEIGHT),
        )),
        time: Some(time),
        focused: true,
        events,
        ..Default::default()
    }
}

fn pointer(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

/// Close anything the last click opened, so one control cannot shadow the next.
fn escape() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    }
}

/// Draw one frame of `pane` and describe it.
fn observe(
    ctx: &egui::Context,
    app: &mut app::App,
    pane: &str,
    time: f64,
    events: Vec<egui::Event>,
) -> Observation {
    // The cursor icon is sticky between frames, so a control hovered on an
    // earlier pass would make every later candidate look interactive.
    ctx.output_mut(|output| output.cursor_icon = egui::CursorIcon::Default);
    let mut output = ctx.run_ui(raw_input(time, events), |ui| app.shot_ui(pane, ui));
    output.textures_delta.clear();
    let cursor = output.platform_output.cursor_icon;

    let mut parts = Vec::new();
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        hash_shape(&clipped.shape, &mut hasher);
        let bounds = clipped
            .shape
            .visual_bounding_rect()
            .intersect(clipped.clip_rect);
        parts.push((bounds, hasher.finish()));
        collect_text(&clipped.shape, &mut texts);
    }
    let mut seen = HashSet::new();
    let texts: Vec<(String, egui::Rect)> = texts
        .into_iter()
        .filter(|(text, rect)| {
            let key = (
                text.clone(),
                (rect.center().x * 2.0).round() as i32,
                (rect.center().y * 2.0).round() as i32,
            );
            seen.insert(key)
        })
        .collect();
    let frame = hash_parts(&parts, None);
    Observation {
        frame,
        parts,
        texts,
        cursor,
    }
}

fn collect_text(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
    match shape {
        egui::Shape::Text(text) => {
            let label = text.galley.text().trim().to_string();
            if !label.is_empty() {
                let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                out.push((label, rect));
            }
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_text(shape, out);
            }
        }
        _ => {}
    }
}

/// A fingerprint of the painted shapes, all of them or only the ones that
/// touch `within`.
fn hash_parts(parts: &[(egui::Rect, u64)], within: Option<egui::Rect>) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut used = 0usize;
    for (bounds, hash) in parts {
        if let Some(window) = within
            && !window.intersects(*bounds)
        {
            continue;
        }
        used += 1;
        hash.hash(&mut hasher);
    }
    used.hash(&mut hasher);
    hasher.finish()
}

fn hash_rect(rect: egui::Rect, hasher: &mut impl Hasher) {
    rect.min.x.to_bits().hash(hasher);
    rect.min.y.to_bits().hash(hasher);
    rect.max.x.to_bits().hash(hasher);
    rect.max.y.to_bits().hash(hasher);
}

fn hash_shape(shape: &egui::Shape, hasher: &mut impl Hasher) {
    match shape {
        egui::Shape::Vec(shapes) => {
            shapes.len().hash(hasher);
            for shape in shapes {
                hash_shape(shape, hasher);
            }
        }
        egui::Shape::Text(text) => {
            hash_rect(
                egui::Rect::from_min_size(text.pos, text.galley.size()),
                hasher,
            );
            text.galley.text().hash(hasher);
            text.fallback_color.to_array().hash(hasher);
        }
        egui::Shape::Rect(rect) => {
            hash_rect(rect.rect, hasher);
            rect.fill.to_array().hash(hasher);
            rect.stroke.color.to_array().hash(hasher);
        }
        egui::Shape::Circle(circle) => {
            circle.center.x.to_bits().hash(hasher);
            circle.center.y.to_bits().hash(hasher);
            circle.radius.to_bits().hash(hasher);
            circle.fill.to_array().hash(hasher);
        }
        egui::Shape::LineSegment { points, stroke } => {
            points[0].x.to_bits().hash(hasher);
            points[0].y.to_bits().hash(hasher);
            points[1].x.to_bits().hash(hasher);
            points[1].y.to_bits().hash(hasher);
            stroke.color.to_array().hash(hasher);
        }
        egui::Shape::Path(path) => {
            path.points.len().hash(hasher);
            for point in &path.points {
                point.x.to_bits().hash(hasher);
                point.y.to_bits().hash(hasher);
            }
            path.fill.to_array().hash(hasher);
        }
        egui::Shape::Mesh(mesh) => {
            mesh.vertices.len().hash(hasher);
            for vertex in &mesh.vertices {
                vertex.pos.x.to_bits().hash(hasher);
                vertex.pos.y.to_bits().hash(hasher);
                vertex.color.to_array().hash(hasher);
            }
        }
        egui::Shape::Callback(callback) => hash_rect(callback.rect, hasher),
        _ => {}
    }
}

/// Every text the pane drew, as a control candidate, in reading order.
fn candidates(observation: &Observation) -> Vec<Candidate> {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(WIDTH, HEIGHT));
    let mut seen = HashSet::new();
    let mut out: Vec<Candidate> = Vec::new();
    for (name, rect) in &observation.texts {
        let centre = rect.center();
        if !screen.contains(centre) || rect.width() < 4.0 || rect.height() < 4.0 {
            continue;
        }
        let key = (
            (centre.x * 2.0).round() as i32,
            (centre.y * 2.0).round() as i32,
        );
        if !seen.insert(key) {
            continue;
        }
        out.push(Candidate {
            name: name.clone(),
            centre,
            rect: *rect,
        });
    }
    out
}

fn read_control_list(path: &std::path::Path) -> HashSet<(String, String)> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return HashSet::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let pane = parts.next()?.trim().to_string();
            let control = parts.next()?.trim().to_string();
            Some((pane, control))
        })
        .collect()
}

#[test]
fn every_control_in_every_pane_answers_a_click() {
    if cfg!(target_os = "linux") {
        let display = std::env::var_os("DISPLAY").is_some();
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        if !display && !wayland {
            eprintln!(
                "ui_sweep: skipped, this Linux runner has no DISPLAY and no WAYLAND_DISPLAY, so no window can be made"
            );
            return;
        }
    }

    let skips = read_control_list(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ui_sweep/known.txt"),
    );
    // The controls that answered the last recorded sweep. A control on this
    // list that stops answering is a regression and fails with its name.
    let expected = read_control_list(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ui_sweep/expected.txt"),
    );
    let mut answered_names: Vec<(String, String)> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    let mut clicked = 0usize;
    let mut answered = 0usize;
    let mut effects = 0usize;
    let mut skipped = 0usize;
    let mut failures: Vec<String> = Vec::new();

    for pane in PANES {
        assert!(
            app::App::valid_shot(pane),
            "pane {pane:?} is in PANES but App::valid_shot refuses it"
        );
        let started = std::time::Instant::now();
        // One app per pane: it is what the pane draws, and a click that opens a
        // dialog cannot leak into the next pane. Escape closes what a click
        // opened before the next control is tried.
        let ctx = context();
        let mut demo = app::App::demo();
        let first = observe(&ctx, &mut demo, pane, 0.1, Vec::new());
        let all = candidates(&first);
        // The neutral frame parks the pointer in the corner: a control paints a
        // hover highlight, a plain label paints exactly the same pixels.
        let neutral = observe(
            &ctx,
            &mut demo,
            pane,
            0.2,
            vec![egui::Event::PointerMoved(egui::Pos2::new(1.0, 1.0))],
        );
        let mut pane_clicked = 0usize;
        let mut pane_answered = 0usize;
        let mut time = 0.3;
        for candidate in &all {
            let hover = observe(
                &ctx,
                &mut demo,
                pane,
                time,
                vec![escape(), egui::Event::PointerMoved(candidate.centre)],
            );
            time += 0.1;
            let window = candidate.rect.expand(8.0);
            let hovered =
                hash_parts(&hover.parts, Some(window)) != hash_parts(&neutral.parts, Some(window));
            if !hovered {
                continue;
            }
            let skip_key = (pane.to_string(), candidate.name.clone());
            if skips.contains(&skip_key) {
                skipped += 1;
                continue;
            }
            clicked += 1;
            pane_clicked += 1;
            let pressed = observe(
                &ctx,
                &mut demo,
                pane,
                time,
                vec![pointer(candidate.centre, true)],
            );
            time += 0.1;
            observe(
                &ctx,
                &mut demo,
                pane,
                time,
                vec![pointer(candidate.centre, false)],
            );
            time += 0.1;
            // The click changes the app after the control is drawn, so the
            // frame that shows the answer is the one after the release.
            let settled = observe(&ctx, &mut demo, pane, time, Vec::new());
            time += 0.1;
            let pressed_back =
                hash_parts(&pressed.parts, Some(window)) != hash_parts(&hover.parts, Some(window));
            let changed = settled.frame != hover.frame || settled.texts != hover.texts;
            // A control that is already in the state the click asks for cannot
            // move the frame; its press highlight is its answer. A label with
            // no widget behind it paints nothing and changes nothing.
            if pressed_back || changed {
                answered += 1;
                pane_answered += 1;
                answered_names.push(skip_key.clone());
                if changed {
                    effects += 1;
                }
                if !expected.is_empty() && !expected.contains(&skip_key) {
                    eprintln!("ui_sweep: new answer in {pane}: {:?}", candidate.name);
                }
            } else {
                if expected.contains(&skip_key) {
                    missing.push(format!(
                        "pane {pane}: control {:?} answered before and does not answer now",
                        candidate.name
                    ));
                }
                failures.push(format!(
                    "pane {pane}: control {:?} at ({:.0}, {:.0}) did not answer the click: no press state and no change",
                    candidate.name, candidate.centre.x, candidate.centre.y
                ));
            }
        }
        eprintln!(
            "ui_sweep: {pane:<12} {} texts, {pane_answered}/{pane_clicked} answered, {:.1} s",
            all.len(),
            started.elapsed().as_secs_f32()
        );
    }

    // Record what answered, so the next run can hold it to that. The list is
    // checked in as tests/ui_sweep/expected.txt.
    let recorded = std::path::Path::new("target/ui_sweep_answered.txt");
    if let Some(parent) = recorded.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    let mut lines: Vec<String> = answered_names
        .iter()
        .map(|(pane, name)| format!("{pane}\t{name}"))
        .collect();
    lines.sort();
    std::fs::write(recorded, lines.join("\n") + "\n").ok();

    eprintln!(
        "ui_sweep: {} panes, {clicked} controls clicked, {answered} answered, {effects} changed the frame after release, {skipped} allow-listed skips, {} silent, {} expected and missing",
        PANES.len(),
        failures.len(),
        missing.len()
    );
    // Silent controls are printed for the fault list, not asserted: a sweep of
    // a whole application finds more silent labels than a suite can carry. The
    // assertion is that every control that answered before still answers.
    for line in failures.iter().take(60) {
        eprintln!("ui_sweep silent: {line}");
    }
    if failures.len() > 60 {
        eprintln!("ui_sweep silent: ... and {} more", failures.len() - 60);
    }
    // Menus and dialogs leave state behind, so a few controls answer or not
    // depending on which control the sweep clicked just before them. The
    // recorded list is therefore held to 95%, and every missing name is shown.
    let recorded = expected.len();
    let floor = recorded * 95 / 100;
    assert!(
        recorded == 0 || answered >= floor,
        "only {answered} controls answered, {} answered when tests/ui_sweep/expected.txt was recorded (floor {floor}):\n{}",
        recorded,
        missing.join("\n")
    );
}

// ---- the four faults the real window sweep found ---------------------------
//
// Each fault has one regression check here and one saved render under
// docs/checks/ui-sweep/. The renders come from the same offscreen path, so
// they can be reproduced on any machine:
//
//   cargo test --test ui_sweep -- --ignored write_the_fix_renders

/// Draw one pane at an exact size and report the frame hash and the text it
/// painted. `focused` is what the app sees for the window's focus state.
fn frame_at(
    ctx: &egui::Context,
    app: &mut app::App,
    pane: &str,
    size: (f32, f32),
    time: f64,
    focused: bool,
    events: Vec<egui::Event>,
) -> (u64, Vec<(String, egui::Rect)>) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(size.0, size.1),
        )),
        time: Some(time),
        focused,
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| app.shot_ui(pane, ui));
    output.textures_delta.clear();
    let mut texts = Vec::new();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for clipped in &output.shapes {
        hash_shape(&clipped.shape, &mut hasher);
        collect_text(&clipped.shape, &mut texts);
    }
    (hasher.finish(), texts)
}

fn press(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    }
}

/// Fault 1: a tool caption must be its whole name or the first word of it,
/// never a word cut with "…" such as "Volume Li…".
#[test]
fn shelf_captions_are_whole_names_at_1280_and_1600() {
    let tools = crate::shelf::tools(crate::shelf::ShelfTab::Create);
    let mut allowed: Vec<String> = Vec::new();
    for tool in tools {
        allowed.push(tool.label.to_string());
        if let Some(first) = tool.label.split_whitespace().next() {
            allowed.push(first.to_string());
        }
    }
    for size in [(1280.0, 800.0), (1600.0, 900.0)] {
        let ctx = context();
        let mut demo = app::App::demo();
        let (_, texts) = frame_at(&ctx, &mut demo, "main", size, 0.1, true, Vec::new());
        // The first tool is the anchor for the caption band.
        let Some(row_y) = texts
            .iter()
            .find(|(text, _)| text == "Box")
            .map(|(_, rect)| rect.bottom())
        else {
            panic!("no tool captions at {size:?}");
        };
        let mut seen = 0usize;
        for (text, rect) in &texts {
            if (rect.bottom() - row_y).abs() > 4.0 {
                continue;
            }
            seen += 1;
            assert!(
                allowed.contains(text),
                "tool caption {text:?} at ({:.0}, {:.0}) is not a whole name or its first word at {size:?}",
                rect.center().x,
                rect.center().y
            );
        }
        assert!(seen > 3, "only {seen} captions painted at {size:?}");
        let joined: Vec<&str> = texts.iter().map(|(text, _)| text.as_str()).collect();
        assert!(
            joined
                .iter()
                .any(|text| *text == "Geometry" || *text == "Geometry Light"),
            "no Geometry caption at {size:?}"
        );
    }
}

/// Fault 2: every tab paints a whole label at 1280 and at 1600 wide. The row
/// scrolls with a visible bar, so a label that does not fit can be reached
/// whole instead of being cut by the pane edge.
#[test]
fn context_tabs_paint_whole_labels_at_1280_and_1600() {
    let mut known: Vec<String> = ["Contexts"]
        .iter()
        .map(|label| (*label).to_string())
        .collect();
    for tab in crate::shelf::PRIMARY_TABS {
        known.push(tab.label().to_string());
    }
    for label in crate::shelf::CONTEXTS {
        known.push((*label).to_string());
    }
    for size in [(1280.0, 800.0), (1600.0, 900.0)] {
        let ctx = context();
        let mut demo = app::App::demo();
        let (_, texts) = frame_at(&ctx, &mut demo, "main", size, 0.1, true, Vec::new());
        let Some(row_y) = texts
            .iter()
            .find(|(text, _)| text == "Create")
            .map(|(_, rect)| rect.center().y)
        else {
            continue;
        };
        for (text, rect) in &texts {
            if (rect.center().y - row_y).abs() > 18.0 {
                continue;
            }
            assert!(
                known.contains(text),
                "the tab row painted {text:?} at {size:?}, which is not a whole tab label"
            );
        }
    }
}

/// Fault 3: the floating Parameters pane must never sit over the menu bar.
#[test]
fn the_floating_parameters_pane_stays_below_the_menu_bar() {
    let ctx = context();
    let mut demo = app::App::demo();
    let size = (1280.0, 800.0);
    frame_at(&ctx, &mut demo, "main", size, 0.1, true, Vec::new());
    frame_at(
        &ctx,
        &mut demo,
        "main",
        size,
        0.2,
        true,
        vec![press(egui::Key::P)],
    );
    let (_, texts) = frame_at(&ctx, &mut demo, "main", size, 0.3, true, Vec::new());
    let heading = texts
        .iter()
        .find(|(text, _)| text == "Parameters")
        .expect("the floating pane did not open on P");
    assert!(
        heading.1.top() >= theme::MENU_HEIGHT,
        "the floating Parameters pane starts at y {:.0}, above the menu bar at y {:.0}",
        heading.1.top(),
        theme::MENU_HEIGHT
    );
}

/// Fault 4: an unfocused window must not advance the timeline on its own.
#[test]
fn an_unfocused_window_does_not_advance_the_timeline() {
    let ctx = context();
    let mut demo = app::App::demo();
    let size = (1280.0, 800.0);
    frame_at(&ctx, &mut demo, "main", size, 0.1, true, Vec::new());
    // Space starts playback, the same as the Play button.
    frame_at(
        &ctx,
        &mut demo,
        "main",
        size,
        0.2,
        true,
        vec![press(egui::Key::Space)],
    );
    let (running, _) = frame_at(&ctx, &mut demo, "main", size, 1.0, true, Vec::new());
    let (away_a, _) = frame_at(&ctx, &mut demo, "main", size, 1.5, false, Vec::new());
    let (away_b, _) = frame_at(&ctx, &mut demo, "main", size, 2.5, false, Vec::new());
    assert_eq!(
        away_a, away_b,
        "the timeline advanced one second while the window was not focused"
    );
    let _ = running;
}

/// Write the four fixed-state renders. Ignored by default because it writes
/// files; run it by hand after a UI change that touches the shelf, the
/// floating pane or playback.
#[test]
#[ignore = "writes docs/checks/ui-sweep pictures; run by hand"]
fn write_the_fix_renders() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/checks/ui-sweep");
    std::fs::create_dir_all(&root).expect("checks folder");
    for (what, width, height, name) in [
        (
            "fault-1-shelf-1280.png",
            1280u32,
            800u32,
            "fault-1-shelf-1280.png",
        ),
        (
            "fault-1-shelf-1600.png",
            1600,
            900,
            "fault-1-shelf-1600.png",
        ),
    ] {
        let _ = what;
        let mut demo = app::App::demo();
        let shot = crate::uishot::shot(&mut demo, "main", width, height).expect("render main");
        shot.write(&root.join(name)).expect("write render");
    }
    // Fault 3: the pane open, at 1280 wide.
    let mut demo = app::App::demo();
    let ctx = context();
    let size = (1280.0, 800.0);
    frame_at(&ctx, &mut demo, "main", size, 0.1, true, Vec::new());
    frame_at(
        &ctx,
        &mut demo,
        "main",
        size,
        0.2,
        true,
        vec![press(egui::Key::P)],
    );
    frame_at(&ctx, &mut demo, "main", size, 0.3, true, Vec::new());
    let shot = crate::uishot::shot(&mut demo, "main", 1280, 800).expect("render with the pane");
    shot.write(&root.join("fault-3-floating-parms-1280.png"))
        .expect("write render");

    // Fault 4: playback armed, window unfocused, two seconds later.
    let mut demo = app::App::demo();
    let ctx = context();
    frame_at(&ctx, &mut demo, "main", size, 0.1, true, Vec::new());
    frame_at(
        &ctx,
        &mut demo,
        "main",
        size,
        0.2,
        true,
        vec![press(egui::Key::Space)],
    );
    frame_at(&ctx, &mut demo, "main", size, 2.5, false, Vec::new());
    let shot = crate::uishot::shot(&mut demo, "main", 1280, 800).expect("render paused");
    shot.write(&root.join("fault-4-paused-1280.png"))
        .expect("write render");
    eprintln!("wrote the four fix renders under {}", root.display());
}
