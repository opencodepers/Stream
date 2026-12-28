//! Font-scale test: icons, badges, pills and the chrome bars follow the font
//! factor and keep their content inside bounds at 75 %, 100 %, 125 % and
//! 150 %.
//!
//! The test applies the real settings path (settings::activate + theme::
//! apply_for), then paints a badge, an icon button, a pill and one strip per
//! chrome bar (menu, shelf tabs, shelf tools, pane toolbar, status bar and
//! timeline) through the same primitives the app uses. It reads the painted
//! shapes and checks that the text, dots, icon strokes and kit controls stay
//! inside the widget or bar rectangle. A token check covers the clamps at
//! both densities and themes.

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

use egui::{Pos2, Rect, Shape, Vec2};
use icons::Icon;
use opencodepers_ui::{Segment, Segmented};
use tokens::{Density, Mode, Overrides};
use ui::Tone;

const WIDTH: f32 = 1000.0;
const HEIGHT: f32 = 760.0;
const SCALES: [f32; 4] = [0.75, 1.0, 1.25, 1.5];
const TOL: f32 = 0.75;

#[derive(Default)]
struct Painted {
    rects: Vec<Rect>,
    glyphs: Vec<Rect>,
    points: Vec<Pos2>,
    circles: Vec<(Pos2, f32)>,
}

impl Painted {
    fn glyph_rect(&self) -> Rect {
        let mut out = Rect::NOTHING;
        for rect in &self.glyphs {
            out = out.union(*rect);
        }
        for (center, radius) in &self.circles {
            out = out.union(Rect::from_center_size(*center, Vec2::splat(radius * 2.0)));
        }
        for point in &self.points {
            out = out.union(Rect::from_min_max(*point, *point));
        }
        out
    }

    fn all_rect(&self) -> Rect {
        let mut out = self.glyph_rect();
        for rect in &self.rects {
            out = out.union(*rect);
        }
        out
    }
}

fn walk(shape: &Shape, out: &mut Painted) {
    match shape {
        Shape::Rect(rect) => out.rects.push(rect.rect),
        Shape::Text(text) => out
            .glyphs
            .push(Rect::from_min_size(text.pos, text.galley.size())),
        Shape::LineSegment { points, .. } => out.points.extend(points.iter().copied()),
        Shape::Path(path) => out.points.extend(path.points.iter().copied()),
        Shape::QuadraticBezier(curve) => out.points.extend(curve.points.iter().copied()),
        Shape::CubicBezier(curve) => out.points.extend(curve.points.iter().copied()),
        Shape::Circle(circle) => {
            out.circles.push((circle.center, circle.radius));
            out.points.push(circle.center - Vec2::splat(circle.radius));
            out.points.push(circle.center + Vec2::splat(circle.radius));
        }
        Shape::Vec(list) => {
            for item in list {
                walk(item, out);
            }
        }
        _ => {}
    }
}

/// Draw one widget in its own frame pass and return its rectangle and every
/// shape the pass painted.
fn pass(
    ctx: &egui::Context,
    input: &egui::RawInput,
    mut draw: impl FnMut(&mut egui::Ui, &mut Rect),
) -> (Rect, Painted) {
    let mut widget = Rect::NOTHING;
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let mut output = ctx.run_ui(input.clone(), |ui| {
            egui::Area::new(egui::Id::new("font-scale-specimen"))
                .fixed_pos(Pos2::new(16.0, 16.0))
                .show(ui.ctx(), |ui| {
                    let mut rect = Rect::NOTHING;
                    draw(ui, &mut rect);
                    widget = rect;
                });
        });
        output.textures_delta.clear();
        shapes = output.shapes;
    }
    let mut painted = Painted::default();
    for clipped in &shapes {
        walk(&clipped.shape, &mut painted);
    }
    (widget, painted)
}

fn inside(outer: Rect, inner: Rect, what: &str) {
    assert!(
        outer.expand(TOL).contains_rect(inner),
        "{what}: content {inner:?} is not inside bounds {outer:?}"
    );
}

/// Allocate an exact-size strip and draw content inside it with `layout`.
fn strip(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    layout: egui::Layout,
    add: impl FnOnce(&mut egui::Ui),
) -> Rect {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(layout), add);
    rect
}

fn near(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= 0.01,
        "{what}: expected {expected:.1}, got {actual:.1}"
    );
}

#[derive(Clone, Copy, Debug)]
struct Measured {
    badge: f32,
    pill: f32,
    icon: f32,
    bars: tokens::BarTokens,
}

/// Paint the widgets for one mode, density and font scale and check every
/// content shape stays inside its widget or bar bounds.
fn paint_at(mode: Mode, density: Density, scale: f32) -> Measured {
    let mut overrides = Overrides::default();
    if (scale - 1.0).abs() > 0.001 {
        overrides.font_scale = Some(scale);
    }
    let ctx = egui::Context::default();
    theme::apply_with_overrides(&ctx, mode, density, &overrides);
    ctx.set_pixels_per_point(1.0);
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(WIDTH, HEIGHT))),
        time: Some(0.25),
        ..Default::default()
    };
    let t = tokens::tokens_with(mode, density, &overrides);
    let bars = t.components.bars;
    let control = t.semantic.scale.control;
    let label = format!("{scale:.2} {density:?} {mode:?}");

    // Badge: text and dot inside the badge height token.
    let (rect, painted) = pass(&ctx, &input, |ui, out| {
        *out = ui::badge(ui, Tone::Accent, "Compile").rect;
    });
    near(rect.height(), t.components.badge.height, "badge height");
    let badge_height = rect.height();
    assert!(!painted.glyphs.is_empty(), "{label}: badge text missing");
    inside(rect, painted.glyph_rect(), &format!("{label}: badge"));

    // Pill: text and dot inside the pill height token.
    let (rect, painted) = pass(&ctx, &input, |ui, out| {
        *out = ui::pill(ui, Tone::Neutral, "Dense", true).rect;
    });
    near(rect.height(), t.components.pill.height, "pill height");
    let pill_height = rect.height();
    assert!(!painted.glyphs.is_empty(), "{label}: pill text missing");
    inside(rect, painted.glyph_rect(), &format!("{label}: pill"));

    // Icon button: every icon stroke keeps the inset inside the button.
    let (rect, painted) = pass(&ctx, &input, |ui, out| {
        *out = icons::icon_button(ui, Icon::Grid, false, "Grid").rect;
    });
    near(rect.height(), control, "icon button height");
    let icon = painted.glyph_rect();
    assert!(
        icon.width() > 4.0 && icon.height() > 4.0,
        "{label}: icon did not paint"
    );
    inside(rect, icon, &format!("{label}: icon button"));

    // Menu bar: text, the kit workspace segmented switch and an icon button.
    let mut segment = 0usize;
    let segments = [Segment::new("Build"), Segment::new("Main")];
    let (rect, painted) = pass(&ctx, &input, |ui, out| {
        *out = strip(
            ui,
            620.0,
            bars.menu,
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(egui::RichText::new("File").font(theme::regular(12.0)));
                ui.add(Segmented::new(&mut segment, &segments));
                icons::icon_button(ui, Icon::Help, false, "Help");
            },
        );
    });
    near(rect.height(), bars.menu, "menu bar height");
    inside(rect, painted.all_rect(), &format!("{label}: menu bar"));

    // Shelf tab strip: tab caption and an icon button.
    let (rect, painted) = pass(&ctx, &input, |ui, out| {
        *out = strip(
            ui,
            620.0,
            bars.shelf_tabs,
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(egui::RichText::new("Create").font(theme::medium(11.0)));
                icons::icon_button(ui, Icon::Grid, false, "Grid");
            },
        );
    });
    near(rect.height(), bars.shelf_tabs, "shelf tabs height");
    inside(rect, painted.all_rect(), &format!("{label}: shelf tabs"));

    // Shelf tools: one tool cell inside the shelf bar and its inset.
    let (rect, painted) = pass(&ctx, &input, |ui, out| {
        *out = strip(
            ui,
            620.0,
            bars.shelf,
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.add_space(tokens::space::S1);
                ui.horizontal(|ui| {
                    icons::tool_button(ui, Icon::Box, "Box", false, true, "Box", 80.0);
                });
            },
        );
    });
    near(rect.height(), bars.shelf, "shelf height");
    inside(rect, painted.all_rect(), &format!("{label}: shelf"));

    // Pane toolbar: summary text, a badge and an icon button.
    let (rect, painted) = pass(&ctx, &input, |ui, out| {
        *out = strip(
            ui,
            620.0,
            bars.toolbar,
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(egui::RichText::new("Parameters").font(theme::label_small()));
                ui::badge(ui, Tone::Neutral, "Live");
                icons::icon_button(ui, Icon::Settings, false, "Settings");
            },
        );
    });
    near(rect.height(), bars.toolbar, "pane toolbar height");
    inside(rect, painted.all_rect(), &format!("{label}: pane toolbar"));

    // Status bar: caption text, a pill and an icon button.
    let (rect, painted) = pass(&ctx, &input, |ui, out| {
        *out = strip(
            ui,
            620.0,
            bars.status,
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new("Shift+RMB to toggle full range").font(theme::body_small()),
                );
                ui::pill(ui, Tone::Neutral, "Dense", false);
                icons::icon_button(ui, Icon::Loop, false, "Loop");
            },
        );
    });
    near(rect.height(), bars.status, "status bar height");
    inside(rect, painted.all_rect(), &format!("{label}: status bar"));

    // Timeline: the transport row in its scaled top band inside the bar.
    let (rect, painted) = pass(&ctx, &input, |ui, out| {
        *out = strip(
            ui,
            620.0,
            bars.timeline,
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                strip(
                    ui,
                    620.0,
                    bars.timeline_top,
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        theme::transport(ui, theme::TransportIcon::Play, true);
                        ui.label(egui::RichText::new("Frame").font(theme::body_small()));
                        icons::icon_button(ui, Icon::Loop, false, "Loop");
                    },
                );
            },
        );
    });
    near(rect.height(), bars.timeline, "timeline height");
    inside(rect, painted.all_rect(), &format!("{label}: timeline"));

    Measured {
        badge: badge_height,
        pill: pill_height,
        icon: icon.width(),
        bars,
    }
}

fn token_expectations(mode: Mode, density: Density, scale: f32) {
    let mut overrides = Overrides::default();
    let plain = tokens::tokens_with(mode, density, &Overrides::default());
    if (scale - 1.0).abs() > 0.001 {
        overrides.font_scale = Some(scale);
    }
    let t = tokens::tokens_with(mode, density, &overrides);
    let label = format!("{scale:.2} {density:?} {mode:?}");
    let control = t.semantic.scale.control;
    let icon = t.semantic.scale.icon;
    let pad = t.semantic.scale.pad_x;
    let segmented = control + 2.0 * (pad * 0.6).round();
    let micro = &t.type_scale.micro;
    let cap = &t.type_scale.caption;

    // Icons and badges/pills clamp against the control height and text line.
    assert!(
        icon >= 8.0 && icon <= control - 6.0 + 0.01,
        "{label}: icon {icon} outside 8..{}",
        control - 6.0
    );
    assert!(
        t.components.badge.height >= micro.size + 6.0 - 0.01 && t.components.badge.height <= 40.0,
        "{label}: badge height {} cannot hold micro text {:.1}",
        t.components.badge.height,
        micro.size
    );
    assert!(
        t.components.pill.height >= micro.size + 6.0 - 0.01 && t.components.pill.height <= 44.0,
        "{label}: pill height {} cannot hold micro text {:.1}",
        t.components.pill.height,
        micro.size
    );

    // Every bar holds its content; the floors are the clamps at 75 %.
    let b = t.components.bars;
    assert!(
        b.menu >= segmented + 2.0 - 0.01,
        "{label}: menu bar {} clips the {segmented:.0} px workspace switch",
        b.menu
    );
    assert!(
        b.shelf_tabs >= control + 4.0 - 0.01,
        "{label}: shelf tabs {} clip the {control:.0} px tab button",
        b.shelf_tabs
    );
    assert!(
        b.shelf_icon >= 10.0 && b.shelf_icon <= 40.0,
        "{label}: shelf icon {} out of range",
        b.shelf_icon
    );
    assert!(
        b.shelf_cell >= 4.0 + b.shelf_icon + (cap.line_height - 1.0) - 0.01,
        "{label}: shelf cell {} clips its icon and caption",
        b.shelf_cell
    );
    assert!(
        b.shelf >= b.shelf_cell + 4.0 - 0.01,
        "{label}: shelf bar {} clips its cells",
        b.shelf
    );
    assert!(
        b.toolbar >= control + 6.0 - 0.01,
        "{label}: toolbar {} clips its controls",
        b.toolbar
    );
    let status_floor = control.max(cap.line_height).max(icon + 4.0) + 2.0;
    assert!(
        b.status >= status_floor - 0.01,
        "{label}: status bar {} below floor {status_floor:.1}",
        b.status
    );
    assert!(
        b.timeline_top >= control + 4.0 - 0.01,
        "{label}: timeline top {} clips its transport controls",
        b.timeline_top
    );
    let ruler_floor = (micro.line_height + 12.0).max(24.0);
    assert!(
        b.timeline >= b.timeline_top + 5.0 + ruler_floor - 0.01,
        "{label}: timeline {} leaves no room for the ruler",
        b.timeline
    );

    // At 100 % the values are the documented defaults.
    if (scale - 1.0).abs() < 0.001 {
        let (menu, tabs, shelf, toolbar, status) = match density {
            Density::Dense => (34.0, 26.0, 44.0, 28.0, 24.0),
            Density::Comfortable => (42.0, 32.0, 50.0, 34.0, 30.0),
        };
        near(b.menu, menu, &format!("{label}: menu"));
        near(b.shelf_tabs, tabs, &format!("{label}: shelf tabs"));
        near(b.shelf, shelf, &format!("{label}: shelf"));
        near(b.toolbar, toolbar, &format!("{label}: toolbar"));
        near(b.status, status, &format!("{label}: status"));
        near(b.timeline, 84.0, &format!("{label}: timeline"));
        let cell = match density {
            Density::Dense => 40.0,
            Density::Comfortable => 46.0,
        };
        near(b.shelf_cell, cell, &format!("{label}: shelf cell"));
        near(b.shelf_icon, 20.0, &format!("{label}: shelf icon"));
        near(b.timeline_top, 32.0, &format!("{label}: timeline top"));
        near(t.components.badge.height, 18.0, &format!("{label}: badge"));
        near(t.components.pill.height, 20.0, &format!("{label}: pill"));
        near(icon, plain.semantic.scale.icon, &format!("{label}: icon"));
    }

    // At 150 % every scaled metric has grown beyond its 100 % value (the
    // content floors never shrink a value below its base).
    if scale > 1.4 {
        let p = plain.components.bars;
        assert!(
            t.components.badge.height > plain.components.badge.height
                && t.components.pill.height > plain.components.pill.height,
            "{label}: badges and pills did not grow"
        );
        assert!(
            icon > plain.semantic.scale.icon,
            "{label}: icons did not grow"
        );
        for (name, scaled, base) in [
            ("menu", b.menu, p.menu),
            ("shelf tabs", b.shelf_tabs, p.shelf_tabs),
            ("shelf", b.shelf, p.shelf),
            ("toolbar", b.toolbar, p.toolbar),
            ("status", b.status, p.status),
            ("timeline", b.timeline, p.timeline),
        ] {
            assert!(
                scaled > base,
                "{label}: {name} bar did not grow ({scaled} vs {base})"
            );
            assert!(
                scaled >= (base * scale).round() - 1.0 + 0.01 || scaled >= base * 1.4,
                "{label}: {name} bar grew too little ({scaled} vs {base} at {scale}x)"
            );
        }
    }
}

#[test]
fn font_scale_drives_icons_badges_pills_and_bars() {
    for mode in [Mode::Dark, Mode::Light] {
        for density in [Density::Dense, Density::Comfortable] {
            for scale in SCALES {
                token_expectations(mode, density, scale);
            }
        }
    }
}

#[test]
fn painted_widgets_and_bars_keep_content_inside_bounds() {
    for density in [Density::Dense, Density::Comfortable] {
        for mode in [Mode::Dark, Mode::Light] {
            let mut measured = Vec::new();
            for scale in SCALES {
                measured.push((scale, paint_at(mode, density, scale)));
            }
            // The badge, pill, icon and each bar grow from 100 % to 150 %,
            // and nothing at 75 % shrinks below its content floor.
            let at = |scale: f32| {
                measured
                    .iter()
                    .find(|(value, _)| (value - scale).abs() < 0.001)
                    .map(|(_, m)| *m)
                    .expect("scale measured")
            };
            let (base, big) = (at(1.0), at(1.5));
            let label = format!("{density:?} {mode:?}");
            assert!(base.badge < big.badge, "{label}: badge did not grow");
            assert!(base.pill < big.pill, "{label}: pill did not grow");
            assert!(base.icon < big.icon, "{label}: icon did not grow");
            for (name, scaled, plain) in [
                ("menu", big.bars.menu, base.bars.menu),
                ("shelf tabs", big.bars.shelf_tabs, base.bars.shelf_tabs),
                ("shelf", big.bars.shelf, base.bars.shelf),
                ("toolbar", big.bars.toolbar, base.bars.toolbar),
                ("status", big.bars.status, base.bars.status),
                ("timeline", big.bars.timeline, base.bars.timeline),
            ] {
                assert!(
                    scaled > plain,
                    "{label}: {name} bar did not grow ({scaled} vs {plain})"
                );
            }
        }
    }
}
