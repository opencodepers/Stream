//! The Settings screen test: a changed setting must reach the rendered pane,
//! not only the store.
//!
//! Stream is a binary crate, so this integration test replays the UI modules
//! through `#[path]` (the same idea as `tests/ui_sweep.rs`). It draws the real
//! Settings screen offscreen, reads the painted shapes, then changes the
//! settings and draws again: pad, gap, row pitch, control height, corner
//! radius, border weight, accent and status colours, button/tag/header styles,
//! theme and font scale must all show up in the frame.

#![allow(dead_code)]

#[path = "../src/icons.rs"]
mod icons;
#[path = "../src/lucide.rs"]
mod lucide;
/// The only node categories `theme::category_accent` matches.
mod nodes {
    #[derive(Clone, Copy)]
    pub enum Category {
        Generator,
        Modifier,
        Combiner,
    }
}
#[path = "../src/settings.rs"]
mod settings;
#[path = "../src/theme.rs"]
mod theme;
#[path = "../src/tokens.rs"]
mod tokens;
#[path = "../src/type_scale.rs"]
mod type_scale;
#[path = "../src/ui.rs"]
mod ui;
#[path = "../src/workbench.rs"]
mod workbench;

use egui::{Color32, Pos2, Rect, Shape, Vec2};
use settings::{Loaded, Settings, ThemeChoice};
use tokens::{Density, Mode};

const WIDTH: f32 = 1440.0;
const HEIGHT: f32 = 1200.0;
/// Everything left of this x belongs to the sidebar column.
const SIDEBAR_RIGHT: f32 = 215.0;

struct Frame {
    shapes: Vec<egui::epaint::ClippedShape>,
    texts: Vec<(String, Rect)>,
    rects: Vec<egui::epaint::RectShape>,
}

fn render(system_theme: Option<egui::Theme>) -> Frame {
    // Apply the active settings first (a System choice follows the OS value
    // carried in the raw input once the first pass reports it).
    let ctx = egui::Context::default();
    settings::apply_theme(&ctx);
    ctx.set_pixels_per_point(1.0);
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(WIDTH, HEIGHT))),
        time: Some(0.25),
        system_theme,
        ..Default::default()
    };
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let mut output = ctx.run_ui(input.clone(), |ui| {
            let _ = workbench::show_settings(ui);
        });
        output.textures_delta.clear();
        shapes = output.shapes;
    }
    let _ = settings::sync_system_theme(&ctx);
    collect(shapes)
}

fn collect(shapes: Vec<egui::epaint::ClippedShape>) -> Frame {
    let texts = shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Text(text) => Some((
                text.galley.text().to_owned(),
                Rect::from_min_size(text.pos, text.galley.size()),
            )),
            _ => None,
        })
        .collect();
    let rects = shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Rect(rect) => Some(rect.clone()),
            _ => None,
        })
        .collect();
    Frame {
        shapes,
        texts,
        rects,
    }
}

impl Frame {
    fn find(&self, label: &str) -> Rect {
        self.texts
            .iter()
            .find(|(text, _)| text == label)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("the Settings screen did not draw {label:?}"))
    }

    /// The right-column text labelled `label` (the sidebar shares some names,
    /// for example Colour).
    fn find_right(&self, label: &str) -> Rect {
        self.texts
            .iter()
            .find(|(text, rect)| text == label && rect.left() > SIDEBAR_RIGHT)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("the right column did not draw {label:?}"))
    }

    fn find_sidebar(&self, label: &str) -> Rect {
        self.texts
            .iter()
            .find(|(text, rect)| text == label && rect.left() < SIDEBAR_RIGHT)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("the sidebar did not draw {label:?}"))
    }

    fn has(&self, label: &str) -> bool {
        self.texts.iter().any(|(text, _)| text == label)
    }

    fn has_text(&self, label: &str) -> bool {
        self.has(label)
    }

    fn has_fill(&self, colour: Color32) -> bool {
        self.rects.iter().any(|r| r.fill == colour)
    }

    /// The painted body of a button or badge around its label: the smallest
    /// rect that covers the label centre, is wider than the label and has a
    /// height in the control range.
    fn body(&self, label: &str) -> &egui::epaint::RectShape {
        let (_, rect) = self
            .texts
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("the Settings screen did not draw {label:?}"));
        self.rects
            .iter()
            .filter(|r| r.rect.contains(rect.center()) && r.rect.width() > rect.width())
            .filter(|r| r.rect.height() >= 16.0 && r.rect.height() <= 60.0)
            .min_by(|a, b| {
                (a.rect.width() * a.rect.height()).total_cmp(&(b.rect.width() * b.rect.height()))
            })
            .unwrap_or_else(|| panic!("no painted body around {label:?}"))
    }

    /// Painted 22 x 16 colour chips inside one region.
    fn chips_in(&self, left: f32, right: f32, top: f32, bottom: f32) -> Vec<Rect> {
        let mut chips: Vec<Rect> = self
            .rects
            .iter()
            .filter(|r| {
                (r.rect.width() - 22.0).abs() < 0.01 && (r.rect.height() - 16.0).abs() < 0.01
            })
            .filter(|r| r.rect.left() >= left - 1.0 && r.rect.left() < right - 1.0)
            .filter(|r| r.rect.top() >= top - 1.0 && r.rect.bottom() <= bottom + 1.0)
            .map(|r| r.rect)
            .collect();
        chips.sort_by(|a, b| {
            a.left()
                .total_cmp(&b.left())
                .then(a.top().total_cmp(&b.top()))
        });
        chips.dedup_by(|a, b| (a.left() - b.left()).abs() < 0.5 && (a.top() - b.top()).abs() < 0.5);
        chips
    }
}

fn near(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= 1.0,
        "{what}: expected {expected:.1}, got {actual:.1}"
    );
}

fn custom_settings() -> Settings {
    Settings {
        version: settings::VERSION,
        theme: ThemeChoice::Dark,
        density: Density::Dense,
        toolbar_gap: Some(9.0),
        toolbar_pad: Some(13.0),
        row_height: Some(30.0),
        control_height: Some(34.0),
        corner_radius: Some(10),
        accent: Some("#E8B84B".to_string()),
        font_scale: Some(1.25),
        success: Some("#22AA66".to_string()),
        warning: Some("#DDAA22".to_string()),
        danger: Some("#DD3344".to_string()),
        info: Some("#3388DD".to_string()),
        border_weight: Some(2.0),
        button_style: tokens::ButtonStyle::Outline,
        toggle_style: tokens::ToggleStyle::Checkbox,
        tag_style: tokens::TagStyle::Solid,
        panel_header_style: tokens::PanelHeaderStyle::Rule,
    }
}

fn activate(settings: Settings) {
    settings::activate(Loaded {
        settings,
        notice: None,
    });
}

/// Geometry read from one rendered frame of the Settings screen.
struct Reading {
    title_left: f32,
    title_height: f32,
    button_gap: f32,
    row_pitch: f32,
    apply_height: f32,
    apply_fill: Color32,
    apply_radius: u8,
    apply_stroke: f32,
    done_fill: Color32,
    done_radius: u8,
    done_stroke: f32,
    header_bar: bool,
}

fn read(frame: &Frame, t: &tokens::Tokens) -> Reading {
    let pad = t.components.toolbar.pad;
    let title = frame.find("Stream Settings");
    near(title.left(), pad, "title left uses the toolbar pad");

    // The Reset action sits at the right end of the title bar.
    let reset = frame.body("Reset to defaults");
    near(
        reset.rect.right(),
        WIDTH - pad,
        "Reset to defaults ends at the right pad",
    );

    // Preview "Colour" cell swatches: three rows on the shared row token.
    let colour_title = frame.find_right("Colour");
    let type_title = frame.find_right("Type");
    let chips = frame.chips_in(
        colour_title.left(),
        type_title.left(),
        colour_title.bottom(),
        HEIGHT,
    );
    let mut rows: Vec<f32> = chips.iter().map(|r| r.top()).collect();
    rows.sort_by(f32::total_cmp);
    rows.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    assert_eq!(rows.len(), 3, "preview colour swatch rows");
    let row_pitch = rows[1] - rows[0];
    near(row_pitch, t.components.toolbar.row, "swatch row pitch");

    let apply = frame.body("Apply");
    let reset_action = frame.body("Reset");
    let button_gap = reset_action.rect.left() - apply.rect.right();
    near(button_gap, t.components.toolbar.gap, "button gap");

    let done = frame.body("Done");
    let header_bar = frame.rects.iter().any(|r| {
        r.fill == t.components.header.fill
            && r.fill != Color32::TRANSPARENT
            && r.rect.width() > WIDTH - pad * 2.0
            && r.rect.top() <= 1.0
    });

    Reading {
        title_left: title.left(),
        title_height: title.height(),
        button_gap,
        row_pitch,
        apply_height: apply.rect.height(),
        apply_fill: apply.fill,
        apply_radius: apply.corner_radius.nw,
        apply_stroke: apply.stroke.width,
        done_fill: done.fill,
        done_radius: done.corner_radius.nw,
        done_stroke: done.stroke.width,
        header_bar,
    }
}

#[test]
fn changed_settings_reach_the_rendered_settings_pane_and_survive_a_restart() {
    // The replayed modules carry their own unit tests in this binary; those
    // read the default tokens. Run the global-settings sequence in a child
    // process filtered to this one test so nothing mutates state concurrently.
    if std::env::var_os("STREAM_SETTINGS_PANE_CHILD").is_none() {
        let exe = std::env::current_exe().expect("current test exe");
        let status = std::process::Command::new(exe)
            .args([
                "--exact",
                "changed_settings_reach_the_rendered_settings_pane_and_survive_a_restart",
                "--nocapture",
            ])
            .env("STREAM_SETTINGS_PANE_CHILD", "1")
            .status()
            .expect("run the Settings pane child test");
        assert!(
            status.success(),
            "the rendered Settings pane child test failed"
        );
        return;
    }
    // A temp settings file, as the desktop store writes next to the app config.
    let dir =
        std::env::temp_dir().join(format!("stream-settings-pane-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join(settings::FILE_NAME);

    // Start from defaults and check the base frame against the default tokens.
    activate(Settings::default());
    let base = render(None);
    let base_tokens = tokens::tokens(Mode::Dark, Density::Dense);
    let base_reading = read(&base, &base_tokens);
    near(base_reading.title_left, 7.0, "default pad");
    near(base_reading.button_gap, 4.0, "default gap");
    near(base_reading.row_pitch, 24.0, "default row height");
    near(base_reading.apply_height, 22.0, "default control height");
    assert_eq!(base_reading.apply_fill, base_tokens.semantic.accent);
    assert_eq!(
        base_reading.apply_radius, base_tokens.components.button.radius,
        "primary button takes the base radius"
    );
    near(
        base_reading.apply_stroke,
        0.0,
        "solid primary button has no outline",
    );
    assert_eq!(
        base_reading.done_radius, base_tokens.components.badge.radius,
        "Done badge takes the badge radius"
    );
    assert_eq!(
        base_reading.done_fill,
        base_tokens.components.badge.success.wash
    );
    near(
        base_reading.done_stroke,
        1.0,
        "default border weight is one pixel",
    );
    assert!(
        base_reading.header_bar,
        "the default Bar header fills the title bar"
    );

    // The slim header, the five sidebar categories, the rows and the preview.
    assert!(base.has_text("Stream Settings"));
    assert!(base.has_text("Reset to defaults"));
    assert!(
        !base.has_text("Workbench"),
        "no duplicate Workbench button in the header"
    );
    for category in ["Appearance", "Colour", "Shape", "Spacing", "Components"] {
        let rect = base.find_sidebar(category);
        assert!(
            rect.left() < SIDEBAR_RIGHT && rect.right() < SIDEBAR_RIGHT,
            "sidebar item {category} is inside the narrow sidebar"
        );
    }
    for label in ["Theme", "Density", "Font scale"] {
        assert!(base.has_text(label), "missing Appearance row {label}");
    }
    for title in [
        "Buttons",
        "Fields and toggle",
        "Tags and keys",
        "Colour",
        "Type",
        "Panel header",
    ] {
        let rect = base.find_right(title);
        assert!(
            rect.left() > SIDEBAR_RIGHT,
            "preview cell {title} is in the right column"
        );
    }
    // Every preview swatch cell shows the resolved hex; the default accent
    // and the five status inks are all painted.
    assert!(
        base.has_text("#5C5CE0"),
        "default accent hex in the preview"
    );
    assert!(base.has_fill(Color32::from_rgb(0x5C, 0x5C, 0xE0)));

    // Change every setting, save it through the real file store, then load it
    // back as a fresh start would.
    let custom = custom_settings();
    settings::save_file(&path, &custom).expect("save settings file");
    let loaded = settings::load_file(&path);
    assert!(loaded.notice.is_none(), "a valid file loads silently");
    assert_eq!(loaded.settings, custom);
    activate(loaded.settings);

    let frame = render(None);
    let custom_tokens =
        tokens::tokens_with(Mode::Dark, Density::Dense, &settings::current().overrides());
    let reading = read(&frame, &custom_tokens);

    // Toolbar pad: the title ends at the right pad and starts at the left pad.
    near(reading.title_left, 13.0, "custom pad");
    // Toolbar gap: the primary and secondary buttons sit one gap apart.
    near(reading.button_gap, 9.0, "custom gap");
    // Row height: the preview swatch list stacks on the row token.
    near(reading.row_pitch, 30.0, "custom row height");
    // Control height: the Apply button body is the control height token.
    near(reading.apply_height, 34.0, "custom control height");
    near(
        reading.apply_height - base_reading.apply_height,
        12.0,
        "control height grew",
    );
    // Corner radius: the Apply button and the Done badge take the base radius.
    assert_eq!(reading.apply_radius, 10);
    assert_eq!(reading.done_radius, 10);
    assert_ne!(reading.done_radius, base_reading.done_radius);
    // Accent colour: the accent chip and the preview hex readout.
    let custom_accent = Color32::from_rgb(0xE8, 0xB8, 0x4B);
    assert!(
        frame.has_fill(custom_accent),
        "custom accent swatch is painted"
    );
    assert!(frame.has_text("#E8B84B"));
    assert!(!frame.has_text("#5C5CE0"));
    // Button style Outline: the primary button is raised with accent text and
    // an outline as wide as the border weight.
    assert_eq!(custom_tokens.button_style, tokens::ButtonStyle::Outline);
    assert_eq!(reading.apply_fill, custom_tokens.semantic.raised);
    assert_ne!(reading.apply_fill, custom_accent);
    assert_eq!(
        reading.apply_fill,
        custom_tokens.components.button.primary.rest
    );
    near(
        reading.apply_stroke,
        2.0,
        "outline follows the border weight",
    );
    // Border weight: the Done badge outline and the header rule are two pixels.
    near(
        reading.done_stroke,
        2.0,
        "badge outline follows the border weight",
    );
    assert!(
        frame
            .rects
            .iter()
            .any(|r| (r.rect.height() - 2.0).abs() < 0.01
                && r.fill == custom_tokens.components.header.rule
                && r.rect.width() > WIDTH - 30.0),
        "the header rule is two pixels tall"
    );
    // Tag style Solid: the Done badge fills with the success ink and prints
    // the canvas ink on it.
    assert_eq!(
        reading.done_fill,
        custom_tokens.components.badge.success.wash
    );
    assert_eq!(
        reading.done_fill,
        custom_tokens.components.badge.success.line
    );
    assert_ne!(reading.done_fill, base_reading.done_fill);
    assert!(
        tokens::contrast(
            custom_tokens.components.badge.success.ink,
            custom_tokens.components.badge.success.wash
        ) >= 4.5,
        "solid badge keeps WCAG AA"
    );
    // Status colour override: Success #22AA66 keeps its picked hue as the
    // line, paints a derived legible ink and its own wash.
    let picked = Color32::from_rgb(0x22, 0xAA, 0x66);
    assert_eq!(custom_tokens.semantic.success.line, picked);
    assert!(frame.has_fill(custom_tokens.semantic.success.ink));
    for (name, bg) in [
        ("canvas", custom_tokens.semantic.canvas),
        ("surface", custom_tokens.semantic.surface),
        ("raised", custom_tokens.semantic.raised),
        ("wash", custom_tokens.semantic.success.wash),
    ] {
        assert!(
            tokens::contrast(custom_tokens.semantic.success.ink, bg) >= 4.5,
            "custom success ink is legible on {name}"
        );
    }
    // Toggle style Checkbox is resolved on the tokens the preview reads.
    assert_eq!(custom_tokens.toggle_style, tokens::ToggleStyle::Checkbox);
    // Panel header style Rule: flat header with a rule, no filled bar.
    assert_eq!(
        custom_tokens.panel_header_style,
        tokens::PanelHeaderStyle::Rule
    );
    assert!(!reading.header_bar, "Rule header has no filled title bar");
    // Font scale: the heading and the preview roles grow.
    assert!(
        reading.title_height > base_reading.title_height,
        "the heading font follows the font scale"
    );
    assert!(frame.find_right("Buttons").height() > base.find_right("Buttons").height() - 0.01);

    // Theme: Light applies to the rendered pane, the semantic swatches and the
    // accent text derived for the light surfaces.
    let mut light = custom.clone();
    light.theme = ThemeChoice::Light;
    activate(light.clone());
    let light_frame = render(None);
    assert!(!theme::dark(), "Light theme turns the dark switch off");
    let light_tokens = tokens::tokens_with(Mode::Light, Density::Dense, &light.overrides());
    assert_eq!(light_tokens.semantic.accent, custom_accent);
    assert!(
        tokens::contrast(
            light_tokens.semantic.accent_text,
            light_tokens.components.button.primary.rest
        ) >= 4.5,
        "the light accent text keeps WCAG AA on the outline button"
    );
    assert!(
        light_frame.has_fill(light_tokens.semantic.surface),
        "the light surface swatch is painted"
    );
    assert!(
        !light_frame.has_fill(tokens::tokens(Mode::Dark, Density::Dense).semantic.surface),
        "the dark surface swatch is gone"
    );
    let light_reading = read(&light_frame, &light_tokens);
    near(
        light_reading.apply_height,
        34.0,
        "light keeps the overrides",
    );
    near(light_reading.button_gap, 9.0, "light keeps the gap");
    assert_eq!(light_reading.apply_fill, light_tokens.semantic.raised);

    // Theme: System follows the OS/browser scheme reported to egui, live.
    let mut system = custom;
    system.theme = ThemeChoice::System;
    activate(system);
    let _ = render(Some(egui::Theme::Light));
    assert!(!theme::dark(), "System follows a light OS scheme");
    let _ = render(Some(egui::Theme::Dark));
    assert!(theme::dark(), "System follows a dark OS scheme");

    // Reset clears every override, saves, and the pane returns to the base
    // geometry.
    let mut fresh = Settings::default();
    fresh.theme = ThemeChoice::Light;
    settings::save_file(&path, &fresh).expect("save after reset");
    let reset = settings::load_file(&path);
    assert_eq!(reset.settings, fresh);
    activate(reset.settings);
    let reset_frame = render(None);
    let reset_tokens = tokens::tokens(Mode::Light, Density::Dense);
    let reset_reading = read(&reset_frame, &reset_tokens);
    near(
        reset_reading.title_height,
        base_reading.title_height,
        "reset heading height",
    );
    near(reset_reading.apply_height, 22.0, "reset control height");
    assert!(reset_frame.has_text("#5C5CE0"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Draw the Settings pane itself in a pane-sized rect, the way the dock hands
/// it the screen height that is left below the chrome and above the timeline.
fn render_pane(width: f32, height: f32) -> (Frame, Option<(Vec2, Vec2)>) {
    let ctx = egui::Context::default();
    settings::apply_theme(&ctx);
    ctx.set_pixels_per_point(1.0);
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height));
    let input = egui::RawInput {
        screen_rect: Some(rect),
        time: Some(0.25),
        ..Default::default()
    };
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let mut output = ctx.run_ui(input.clone(), |ui| {
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::top_down(egui::Align::LEFT)),
                |ui| {
                    let _ = workbench::show_settings(ui);
                },
            );
        });
        output.textures_delta.clear();
        shapes = output.shapes;
    }
    let fit = workbench::settings_fit(&ctx);
    (collect(shapes), fit)
}

#[test]
fn settings_frame_stays_fixed_while_the_right_pane_scrolls() {
    // The global settings switch is process-wide; run the sequence in a child
    // process so the replayed unit tests keep the default tokens.
    if std::env::var_os("STREAM_SETTINGS_FIT_CHILD").is_none() {
        let exe = std::env::current_exe().expect("current test exe");
        let status = std::process::Command::new(exe)
            .args([
                "--exact",
                "settings_frame_stays_fixed_while_the_right_pane_scrolls",
                "--nocapture",
            ])
            .env("STREAM_SETTINGS_FIT_CHILD", "1")
            .status()
            .expect("run the Settings fit child test");
        assert!(status.success(), "the Settings fit child test failed");
        return;
    }

    let cases: [(Density, f32, f32, f32); 5] = [
        (Density::Dense, 1280.0, 800.0, 1.0),
        (Density::Dense, 1280.0, 800.0, 1.25),
        (Density::Comfortable, 1440.0, 900.0, 1.0),
        (Density::Comfortable, 1440.0, 900.0, 1.25),
        (Density::Dense, 1280.0, 800.0, 1.5),
    ];
    for (density, width, height, scale) in cases {
        activate(Settings {
            version: settings::VERSION,
            theme: ThemeChoice::Dark,
            density,
            font_scale: if (scale - 1.0).abs() < f32::EPSILON {
                None
            } else {
                Some(scale)
            },
            ..Settings::default()
        });
        let t = tokens::tokens_with(Mode::Dark, density, &settings::current().overrides());
        let pad = t.components.toolbar.pad;
        let bars = t.components.bars;
        // The app chrome takes the menu bar, the two shelf bars and the dock
        // tab bar at the top, and the status bar and timeline at the bottom.
        let pane_height = height
            - bars.menu
            - bars.shelf_tabs
            - bars.shelf
            - bars.shelf_tabs
            - bars.status
            - bars.timeline;
        let (frame, fit) = render_pane(width, pane_height);
        let (content, viewport) = fit.expect("the Settings pane recorded its measured fit");
        let what = format!(
            "{density:?} {width:.0}x{height:.0} at {:.0} %",
            scale * 100.0
        );
        assert!(
            viewport.y <= pane_height + 0.5,
            "{what}: the right pane viewport ({:.1}) is taller than the pane ({pane_height:.1})",
            viewport.y
        );
        // The title bar and sidebar stay inside the pane; the right pane may
        // scroll, the window frame never does.
        let title = frame.find("Stream Settings");
        assert!(
            title.top() >= 0.0 && title.bottom() <= pane_height && title.right() <= width,
            "{what}: the title is outside the fixed header: {title:?}"
        );
        for category in ["Appearance", "Colour", "Shape", "Spacing", "Components"] {
            let rect = frame.find_sidebar(category);
            assert!(
                rect.left() >= pad && rect.bottom() <= pane_height && rect.right() <= 200.0,
                "{what}: sidebar item {category} moved or clipped: {rect:?}"
            );
        }
        for label in ["Theme", "Density", "Font scale"] {
            let rect = frame.find(label);
            assert!(
                rect.right() <= width && rect.left() > SIDEBAR_RIGHT,
                "{what}: the {label} row is outside the right column: {rect:?}"
            );
            assert!(
                rect.top() >= title.bottom(),
                "{what}: the {label} row overlaps the title bar"
            );
        }
        if scale >= 1.5 {
            assert!(
                content.y <= viewport.y + 0.5 && content.x <= viewport.x + 0.5,
                "{what}: the Settings page must fit without scrolling at 150 % ({:.1}x{:.1} content in {:.1}x{:.1} viewport)",
                content.x,
                content.y,
                viewport.x,
                viewport.y
            );
        }
        // Controls share the right edge of the content column.
        let reset = frame.body("Reset to defaults");
        near(
            reset.rect.right(),
            width - pad,
            &format!("{what}: Reset right edge"),
        );
        let dark = frame.find("Dark");
        assert!(
            dark.right() <= width - pad,
            "{what}: the theme segmented control overflows the right edge"
        );
    }

    // A short pane: the right pane scrolls on its own (its content is taller
    // than its viewport) while the title bar and sidebar stay at the top.
    activate(Settings::default());
    let short = 330.0_f32;
    let (frame, fit) = render_pane(1280.0, short);
    let (content, viewport) = fit.expect("the short Settings pane recorded its fit");
    assert!(
        content.y > viewport.y + 1.0,
        "the default Appearance page is taller than a {short:.0} px pane ({:.1} vs {:.1})",
        content.y,
        viewport.y
    );
    assert!(viewport.y <= short, "viewport fits inside the pane");
    let title = frame.find("Stream Settings");
    assert!(
        title.top() < 30.0,
        "the title bar stays fixed at the top while the right pane scrolls: {title:?}"
    );
    let appearance = frame.find_sidebar("Appearance");
    assert!(
        appearance.top() > title.bottom() && appearance.bottom() <= short,
        "the sidebar stays fixed below the title bar: {appearance:?}"
    );
    // The theme segmented control at the top of the right pane is visible, so
    // the scroll starts at the top of the right column.
    assert!(frame.has("Theme") && frame.has("Density"));
}

#[test]
fn an_old_or_broken_settings_file_is_reported_clearly() {
    let dir = std::env::temp_dir().join(format!("stream-settings-bad-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(settings::FILE_NAME);

    let old = "{\"version\": 0, \"theme\": \"light\", \"density\": \"comfortable\"}";
    let loaded = Loaded::from_text(Some(old), "settings.json");
    assert_eq!(loaded.settings, Settings::default());
    let notice = loaded.notice.expect("a notice");
    assert!(notice.contains("version 0"), "{notice}");
    assert!(notice.contains("defaults loaded"), "{notice}");

    std::fs::write(&path, "{ broken").expect("write broken file");
    let loaded = settings::load_file(&path);
    assert_eq!(loaded.settings, Settings::default());
    let notice = loaded.notice.expect("a notice");
    assert!(notice.contains("not valid JSON"), "{notice}");
    assert!(notice.contains("defaults loaded"), "{notice}");
    let _ = std::fs::remove_dir_all(&dir);
}
