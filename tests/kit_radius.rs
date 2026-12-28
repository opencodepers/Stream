//! Kit radius test: every shared-kit widget paints the Tier 3 corner radius.
//!
//! The test paints a button, a text input, a select, a checkbox, a segmented
//! bar and a modal through the real kit at corner radius 0, 4, 8 and 16 in
//! both themes. It reads the painted rectangles and checks the corner radius
//! field and the corner geometry: at radius 0 the control corner pixel is
//! painted (square), at 4 and up it is cut away (rounded). The modal is an
//! overlay and uses the derived overlay token (base plus 2 px).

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

use egui::{Color32, CornerRadius, Pos2, Rect, Shape, Vec2};
use opencodepers_ui::ThemeExt;
use tokens::{Density, Mode, Overrides};

const WIDTH: f32 = 900.0;
const HEIGHT: f32 = 640.0;

#[derive(Clone, Debug)]
struct Painted {
    rect: Rect,
    corner: CornerRadius,
    fill: Color32,
}

struct Frame {
    shapes: Vec<Painted>,
    control: f32,
    box_side: f32,
    segment_height: f32,
}

fn corner_covered(rect: Rect, corner: CornerRadius, point: Pos2) -> bool {
    // Top-left corner only: the test probes near `rect.min`.
    let r = f32::from(corner.nw)
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0);
    if r <= 0.0 {
        return rect.contains(point);
    }
    let cx = rect.left() + r;
    let cy = rect.top() + r;
    if point.x >= cx || point.y >= cy {
        return rect.contains(point);
    }
    let dx = cx - point.x;
    let dy = cy - point.y;
    dx * dx + dy * dy <= r * r
}

fn render(mode: Mode, radius: u8) -> Frame {
    let ctx = egui::Context::default();
    let overrides = Overrides {
        corner_radius: Some(radius),
        ..Default::default()
    };
    theme::apply_with_overrides(&ctx, mode, Density::Dense, &overrides);
    ctx.set_pixels_per_point(1.0);
    let kit = ThemeExt::theme(&ctx);
    let control = kit.metrics.control;
    let box_side = kit.metrics.toggle_h + 2.0;
    let seg_pad = (kit.metrics.pad * 0.6).round();
    let segment_height = control + seg_pad * 2.0;
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(WIDTH, HEIGHT))),
        time: Some(0.25),
        ..Default::default()
    };
    let mut text = "geo_sphere".to_string();
    let mut pick = 0usize;
    let mut check = true;
    let mut segment = 0usize;
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let mut output = ctx.run_ui(input.clone(), |ui| {
            egui::Area::new(egui::Id::new("kit-radius-specimen"))
                .fixed_pos(Pos2::new(24.0, 20.0))
                .show(ui.ctx(), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 12.0);
                    ui.add(opencodepers_ui::Button::primary("Apply"));
                    ui.add(
                        opencodepers_ui::TextInput::new(&mut text)
                            .hint("Node name")
                            .width(200.0),
                    );
                    ui.add(
                        opencodepers_ui::Dropdown::new(
                            "kit-radius-select",
                            &mut pick,
                            &["Sphere", "Grid"],
                        )
                        .width(160.0),
                    );
                    ui.add(opencodepers_ui::Checkbox::new(&mut check).label("Snap"));
                    let segments = [
                        opencodepers_ui::Segment::new("Dense"),
                        opencodepers_ui::Segment::new("Comfortable"),
                    ];
                    ui.add(opencodepers_ui::Segmented::new(&mut segment, &segments));
                });
            let mut open = true;
            let _ = ui::dialog(
                ui.ctx(),
                "kit-radius-modal",
                "Render settings",
                &mut open,
                420.0,
                |ui| {
                    ui.add(opencodepers_ui::Button::primary("Confirm"));
                },
            );
        });
        output.textures_delta.clear();
        shapes.clear();
        fn walk(shape: &Shape, out: &mut Vec<Painted>) {
            match shape {
                Shape::Rect(rect) => out.push(Painted {
                    rect: rect.rect,
                    corner: rect.corner_radius,
                    fill: rect.fill,
                }),
                Shape::Vec(list) => {
                    for item in list {
                        walk(item, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut shapes);
        }
    }
    Frame {
        shapes,
        control,
        box_side,
        segment_height,
    }
}

fn find<'a>(frame: &'a Frame, what: &str, check: impl Fn(&Painted) -> bool) -> &'a Painted {
    frame
        .shapes
        .iter()
        .find(|shape| check(shape))
        .unwrap_or_else(|| panic!("the kit did not paint {what}"))
}

fn same_corners(corner: CornerRadius, expected: u8) -> bool {
    corner.nw == expected && corner.ne == expected && corner.sw == expected && corner.se == expected
}

#[test]
fn kit_widgets_paint_the_radius_token_and_overlay_derives_from_it() {
    for mode in Mode::ALL {
        for radius in [0u8, 4, 8, 16] {
            let tag = format!("{mode:?} radius {radius}");
            let frame = render(mode, radius);
            let t = tokens::tokens_with(
                mode,
                Density::Dense,
                &Overrides {
                    corner_radius: Some(radius),
                    ..Default::default()
                },
            );
            let control = t.components.kit.control;
            let overlay = t.components.kit.overlay;
            assert_eq!(control, radius, "{tag}: control token");
            assert_eq!(overlay, radius.saturating_add(2), "{tag}: overlay token");
            assert_eq!(
                t.components.button.radius, control,
                "{tag}: button token follows the control radius"
            );
            assert_eq!(t.components.input.radius, control, "{tag}: input token");
            assert_eq!(t.components.select.radius, control, "{tag}: select token");
            assert_eq!(
                t.components.checkbox.radius, control,
                "{tag}: checkbox token"
            );
            assert_eq!(
                t.components.segmented.radius, control,
                "{tag}: segmented token"
            );

            // Button: a control-height filled rectangle in the top band.
            let button = find(&frame, "a button", |s| {
                (s.rect.height() - frame.control).abs() < 0.5
                    && s.rect.left() >= 23.0
                    && s.rect.left() < 30.0
                    && s.rect.top() >= 18.0
                    && s.rect.top() < 30.0
                    && s.rect.width() > 30.0
            });
            assert!(
                same_corners(button.corner, control),
                "{tag}: button corner radius is {:?}, expected {control}",
                button.corner
            );

            // Input and select: 200 px and 160 px wide control-height rectangles.
            let input = find(&frame, "a text input", |s| {
                (s.rect.height() - frame.control).abs() < 0.5
                    && (s.rect.width() - 200.0).abs() < 0.5
                    && s.rect.left() >= 23.0
                    && s.rect.left() < 30.0
            });
            assert!(
                same_corners(input.corner, control),
                "{tag}: input corner radius is {:?}, expected {control}",
                input.corner
            );
            let select = find(&frame, "a select", |s| {
                (s.rect.height() - frame.control).abs() < 0.5
                    && (s.rect.width() - 160.0).abs() < 0.5
                    && s.rect.left() >= 23.0
                    && s.rect.left() < 30.0
            });
            assert!(
                same_corners(select.corner, control),
                "{tag}: select corner radius is {:?}, expected {control}",
                select.corner
            );

            // Checkbox: the square box at the left of its row.
            let checkbox = find(&frame, "a checkbox", |s| {
                (s.rect.width() - frame.box_side).abs() < 0.5
                    && (s.rect.height() - frame.box_side).abs() < 0.5
                    && s.rect.left() >= 23.0
                    && s.rect.left() < 30.0
            });
            assert!(
                same_corners(checkbox.corner, control),
                "{tag}: checkbox corner radius is {:?}, expected {control}",
                checkbox.corner
            );

            // Segmented bar: the full-width track and the selected segment.
            let track = find(&frame, "a segmented bar", |s| {
                (s.rect.height() - frame.segment_height).abs() < 0.5
                    && s.rect.width() > 100.0
                    && s.rect.left() >= 23.0
                    && s.rect.left() < 30.0
            });
            assert!(
                same_corners(track.corner, control),
                "{tag}: segmented bar corner radius is {:?}, expected {control}",
                track.corner
            );
            let selected = find(&frame, "a selected segment", |s| {
                (s.rect.height()
                    - (frame.segment_height - 2.0 * (frame.segment_height - frame.control) / 2.0))
                    .abs()
                    < 1.0
                    && s.rect.width() > 40.0
                    && s.rect.width() < track.rect.width()
                    && s.rect.top() > track.rect.top() + 1.0
                    && s.rect.bottom() < track.rect.bottom() - 1.0
            });
            assert!(
                same_corners(selected.corner, control),
                "{tag}: selected segment corner radius is {:?}, expected {control}",
                selected.corner
            );

            // Modal: the overlay frame uses the derived overlay radius.
            let modal = find(&frame, "a modal", |s| {
                s.rect.width() > 390.0 && s.rect.width() < 480.0 && s.rect.height() > 40.0
            });
            assert!(
                same_corners(modal.corner, overlay),
                "{tag}: modal corner radius is {:?}, expected overlay {overlay}",
                modal.corner
            );

            // Corner geometry: probe half a pixel inside each top-left corner.
            for (name, shape) in [
                ("button", button),
                ("input", input),
                ("select", select),
                ("checkbox", checkbox),
                ("segmented bar", track),
                ("selected segment", selected),
                ("modal", modal),
            ] {
                let probe = shape.rect.min + Vec2::splat(0.5);
                let covered = corner_covered(shape.rect, shape.corner, probe);
                if radius == 0 && name != "modal" {
                    assert!(
                        covered,
                        "{tag}: {name} at radius 0 must have a square corner"
                    );
                } else if shape.corner.nw >= 4 {
                    assert!(
                        !covered,
                        "{tag}: {name} at radius {} must round its corner away",
                        shape.corner.nw
                    );
                }
            }
        }
    }
}

#[test]
fn radius_sixteen_rounds_more_than_radius_four() {
    let four = render(Mode::Dark, 4);
    let sixteen = render(Mode::Dark, 16);
    let pick = |frame: &Frame| {
        find(frame, "a button", |s| {
            (s.rect.height() - frame.control).abs() < 0.5
                && s.rect.left() >= 23.0
                && s.rect.left() < 30.0
                && s.rect.top() >= 18.0
                && s.rect.top() < 30.0
                && s.rect.width() > 30.0
        })
        .clone()
    };
    let (b4, b16) = (pick(&four), pick(&sixteen));
    assert_eq!(b4.corner.nw, 4);
    assert_eq!(b16.corner.nw, 16);
    // A point 2 px inside the corner is painted at radius 4 but cut away at 16.
    let probe = b4.rect.min + Vec2::splat(2.0);
    assert!(corner_covered(b4.rect, b4.corner, probe));
    assert!(!corner_covered(b16.rect, b16.corner, probe));
}
