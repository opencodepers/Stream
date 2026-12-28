//! The Settings screen test: a changed setting must reach the rendered pane,
//! not only the store.
//!
//! Stream is a binary crate, so this integration test replays the UI modules
//! through `#[path]` (the same idea as `tests/ui_sweep.rs`). It draws the real
//! Settings screen offscreen, reads the painted shapes, then changes the
//! settings and draws again: pad, gap, row pitch, control height, corner
//! radius, accent colour, theme and font scale must all show up in the frame.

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

    fn has(&self, label: &str) -> bool {
        self.texts.iter().any(|(text, _)| text == label)
    }

    fn find_prefix(&self, prefix: &str) -> Rect {
        self.texts
            .iter()
            .find(|(text, _)| text.starts_with(prefix))
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("the Settings screen did not draw text starting {prefix:?}"))
    }

    /// The smallest painted rectangle that covers `centre` and has the given
    /// height (the label itself is a text shape, not a rect).
    fn rect_at(&self, centre: Pos2, height: f32) -> &egui::epaint::RectShape {
        self.rects
            .iter()
            .filter(|r| (r.rect.height() - height).abs() <= 1.0)
            .filter(|r| r.rect.contains(centre))
            .min_by(|a, b| {
                (a.rect.width() * a.rect.height()).total_cmp(&(b.rect.width() * b.rect.height()))
            })
            .unwrap_or_else(|| {
                panic!(
                    "no {height:.0} px rect covers ({:.0}, {:.0})",
                    centre.x, centre.y
                )
            })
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

    fn has_fill(&self, colour: Color32) -> bool {
        self.rects.iter().any(|r| r.fill == colour)
    }

    fn has_text(&self, label: &str) -> bool {
        self.has(label)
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
    }
}

fn activate(settings: Settings) {
    settings::activate(Loaded {
        settings,
        notice: None,
    });
}

/// Geometry read from one rendered frame: pane pad, surface chip gap, swatch
/// row pitch, the Apply button body (height and fill), the Done badge radius,
/// the semantic accent chip and the typography readout.
struct Reading {
    title_left: f32,
    chip_gap: f32,
    row_pitch: f32,
    apply_height: f32,
    apply_fill: Color32,
    done_radius: u8,
    accent_fill: Color32,
    body_readout: Option<String>,
}

fn read(frame: &Frame) -> Reading {
    let tokens_now = tokens::tokens_with(
        match settings::current().theme {
            ThemeChoice::Light => Mode::Light,
            _ => Mode::Dark,
        },
        settings::current().density,
        &settings::current().overrides(),
    );
    let pad = tokens_now.components.toolbar.pad;

    let title = frame.find("Settings");
    near(title.left(), pad, "title left uses the toolbar pad");

    let titles = [
        "SURFACES",
        "INK AND ACCENT",
        "BADGES, PILLS AND KEYS",
        "BUTTONS",
    ];
    let xs: Vec<f32> = titles.iter().map(|name| frame.find(name).left()).collect();
    let surfaces_bottom = frame.find("SURFACES").bottom();
    let typography_top = frame.find("TYPOGRAPHY").top();

    let chips = frame.chips_in(xs[0], xs[1], surfaces_bottom, typography_top);
    assert_eq!(chips.len(), 8, "surface chip count");
    let chip_gap = chips[1].left() - chips[0].right();

    let ink_bottom = frame.find("INK AND ACCENT").bottom();
    let status_top = frame.find("STATUS").top();
    let grid = frame.chips_in(xs[1], xs[2], ink_bottom, status_top);
    let mut rows: Vec<f32> = grid.iter().map(|r| r.top()).collect();
    rows.sort_by(f32::total_cmp);
    rows.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    assert!(rows.len() >= 4, "swatch rows {}", rows.len());
    let row_pitch = rows[1] - rows[0];

    let apply = frame.find("Apply");
    // The Apply button body is the painted rect around the label; its height
    // is the control height token and its fill is the primary (accent) fill.
    let body = frame
        .rects
        .iter()
        .filter(|r| r.rect.contains(apply.center()) && r.rect.width() > apply.width())
        .filter(|r| r.rect.height() >= 18.0 && r.rect.height() <= 48.0)
        .min_by(|a, b| {
            (a.rect.width() * a.rect.height()).total_cmp(&(b.rect.width() * b.rect.height()))
        })
        .expect("Apply button body");
    let done = frame.find("Done");
    // The Done badge paints one rect (fill + stroke) on the badge row; its
    // height follows the badge token, which scales with the font scale.
    let badge_h = tokens_now.components.badge.height;
    let badge = frame
        .rects
        .iter()
        .filter(|r| (r.rect.height() - badge_h).abs() <= 1.0)
        .filter(|r| r.rect.contains(done.center()))
        .min_by(|a, b| {
            (a.rect.width() * a.rect.height()).total_cmp(&(b.rect.width() * b.rect.height()))
        })
        .expect("Done badge");

    // Semantic accent chip: the 22 x 16 chip in the swatch grid whose fill is
    // the accent fill of the active tokens; the hex readout sits beside it.
    let accent = tokens_now.semantic.accent;
    let accent_chip = grid.iter().any(|r| {
        frame
            .rects
            .iter()
            .any(|shape| shape.rect == *r && shape.fill == accent)
    });
    assert!(accent_chip, "the accent chip paints the accent fill");

    let body_readout = frame
        .texts
        .iter()
        .map(|(text, _)| text.clone())
        .find(|text| text.starts_with("body "));

    Reading {
        title_left: title.left(),
        chip_gap,
        row_pitch,
        apply_height: body.rect.height(),
        apply_fill: body.fill,
        done_radius: badge.corner_radius.nw,
        accent_fill: accent,
        body_readout,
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
    let base_reading = read(&base);
    let base_tokens = tokens::tokens(Mode::Dark, Density::Dense);
    near(base_reading.title_left, 7.0, "default pad");
    near(base_reading.chip_gap, 4.0, "default gap");
    near(base_reading.row_pitch, 24.0, "default row height");
    near(base_reading.apply_height, 22.0, "default control height");
    assert_eq!(base_reading.apply_fill, base_tokens.semantic.accent);
    assert_eq!(
        base_reading.done_radius,
        base_tokens.components.badge.radius
    );
    assert_eq!(
        base_reading.accent_fill,
        Color32::from_rgb(0x5C, 0x5C, 0xE0)
    );
    assert_eq!(base_reading.body_readout.as_deref(), Some("body  12.5/18"));
    assert!(base.has_text("Settings"));
    assert!(base.has_text("Reset to defaults"));
    assert!(base.has_text("Workbench"));
    assert!(base.has_text("#5C5CE0"));
    // The workbench specimens are on the same screen.
    for heading in [
        "SURFACES",
        "INK AND ACCENT",
        "BADGES, PILLS AND KEYS",
        "BUTTONS",
    ] {
        assert!(
            base.has_text(heading),
            "missing workbench section {heading}"
        );
    }
    let base_heading_height = base.find("Settings").height();

    // Change every setting, save it through the real file store, then load it
    // back as a fresh start would.
    let custom = custom_settings();
    settings::save_file(&path, &custom).expect("save settings file");
    let loaded = settings::load_file(&path);
    assert!(loaded.notice.is_none(), "a valid file loads silently");
    assert_eq!(loaded.settings, custom);
    activate(loaded.settings);

    let frame = render(None);
    let reading = read(&frame);

    // Toolbar pad: the title and the first column start at the pad token.
    near(reading.title_left, 13.0, "custom pad");
    let surfaces = frame.find("SURFACES");
    near(surfaces.left(), 13.0, "first column follows the pad");
    // Toolbar gap: every pair of surface chips sits one gap token apart.
    near(reading.chip_gap, 9.0, "custom gap");
    // Row height: the swatch list stacks on the row token.
    near(reading.row_pitch, 30.0, "custom row height");
    // Control height: the Apply button body is the control height token.
    near(reading.apply_height, 34.0, "custom control height");
    near(
        reading.apply_height - base_reading.apply_height,
        12.0,
        "control height grew",
    );
    // Corner radius: the Done badge takes the base radius token.
    assert_eq!(reading.done_radius, 10);
    assert_ne!(reading.done_radius, base_reading.done_radius);
    // Accent colour: the Apply button, the accent chip and the hex readout.
    let custom_accent = Color32::from_rgb(0xE8, 0xB8, 0x4B);
    assert_eq!(reading.apply_fill, custom_accent);
    assert_eq!(reading.accent_fill, custom_accent);
    assert!(frame.has_text("#E8B84B"));
    assert!(!frame.has_text("#5C5CE0"));
    // Font scale: the typography readout and the heading text grow.
    assert_eq!(reading.body_readout.as_deref(), Some("body  15.5/23"));
    assert!(
        frame.find("Settings").height() > base_heading_height,
        "the heading font follows the font scale"
    );
    // The theme stays dark and the surfaces match the default dark tokens.
    assert_eq!(
        reading.apply_fill,
        tokens::tokens_with(Mode::Dark, Density::Dense, &settings::current().overrides())
            .components
            .button
            .primary
            .rest
    );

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
            light_tokens.semantic.surface
        ) >= 4.5,
        "the light accent text keeps WCAG AA"
    );
    assert!(
        light_frame.has_fill(light_tokens.semantic.surface),
        "the light surface swatch is painted"
    );
    assert!(
        !light_frame.has_fill(tokens::tokens(Mode::Dark, Density::Dense).semantic.surface),
        "the dark surface swatch is gone"
    );
    let light_reading = read(&light_frame);
    near(
        light_reading.apply_height,
        34.0,
        "light keeps the overrides",
    );
    near(light_reading.chip_gap, 9.0, "light keeps the gap");
    assert_eq!(light_reading.apply_fill, custom_accent);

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
    assert_eq!(reset_frame.find("Settings").height(), base_heading_height);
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
    (
        Frame {
            shapes,
            texts,
            rects,
        },
        fit,
    )
}

#[test]
fn settings_fits_without_a_scroll_at_dense_1280x800_and_comfortable_1440x900() {
    // The global settings switch is process-wide; run the sequence in a child
    // process so the replayed unit tests keep the default tokens.
    if std::env::var_os("STREAM_SETTINGS_FIT_CHILD").is_none() {
        let exe = std::env::current_exe().expect("current test exe");
        let status = std::process::Command::new(exe)
            .args([
                "--exact",
                "settings_fits_without_a_scroll_at_dense_1280x800_and_comfortable_1440x900",
                "--nocapture",
            ])
            .env("STREAM_SETTINGS_FIT_CHILD", "1")
            .status()
            .expect("run the Settings fit child test");
        assert!(status.success(), "the Settings fit child test failed");
        return;
    }

    let settings_controls = [
        "Theme",
        "Density",
        "Font scale",
        "Accent",
        "Gap",
        "Pad",
        "Row",
        "Control",
        "Radius",
    ];
    let sections = [
        "SURFACES",
        "TYPOGRAPHY",
        "STATES",
        "INK AND ACCENT",
        "STATUS",
        "SPECTRUM",
        "BADGES, PILLS AND KEYS",
        "TEXT AND CODE",
        "BUTTONS",
        "PROPERTY GRID",
        "TABLE",
        "OVERLAYS AND TOASTS",
    ];
    let cases: [(Density, f32, f32, f32); 4] = [
        (Density::Dense, 1280.0, 800.0, 1.0),
        (Density::Dense, 1280.0, 800.0, 1.25),
        (Density::Comfortable, 1440.0, 900.0, 1.0),
        (Density::Comfortable, 1440.0, 900.0, 1.25),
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
            content.y <= viewport.y + 0.5,
            "{what}: the Settings preview scrolls: content {:.1} px, viewport {:.1} px (pane {:.1} px)",
            content.y,
            viewport.y,
            pane_height
        );
        for label in settings_controls {
            let rect = frame.find(label);
            assert!(
                rect.bottom() <= pane_height && rect.right() <= width,
                "{what}: the {label} setting is clipped at {rect:?} in a pane {width:.0} x {pane_height:.1}"
            );
        }
        for title in sections {
            let rect = frame.find(title);
            assert!(
                rect.bottom() <= pane_height && rect.right() <= width,
                "{what}: the {title} preview section is clipped at {rect:?} in a pane {width:.0} x {pane_height:.1}"
            );
        }
    }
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
