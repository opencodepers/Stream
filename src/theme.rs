//! Stream's theme: Ember DS v1.0.0.
//!
//! Every colour comes from `crate::ember_tokens` (`EmberPalette::DARK` and
//! `EmberPalette::LIGHT`). This module adds the runtime theme switch, the
//! Ember type scale and the small set of chrome components the editor uses.
//! The design rules live in `docs/ember/designsystem.md`.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Rect, RichText, Stroke, Vec2};

pub use egui::epaint::Shadow;

use crate::ember_tokens::{self, EmberPalette, metrics};

// ---- theme switch -----------------------------------------------------------

/// The editor starts in the dark theme.
static DARK: AtomicBool = AtomicBool::new(true);

pub fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

pub fn set_dark(on: bool) {
    DARK.store(on, Ordering::Relaxed);
}

pub fn toggle() {
    DARK.store(!dark(), Ordering::Relaxed);
}

/// The active palette. Every colour below reads this.
pub fn palette() -> EmberPalette {
    if dark() {
        ember_tokens::DARK
    } else {
        ember_tokens::LIGHT
    }
}

// ---- colour tokens ----------------------------------------------------------

pub fn bg_canvas() -> Color32 {
    palette().bg_canvas
}
pub fn bg_surface() -> Color32 {
    palette().bg_surface
}
pub fn bg_raised() -> Color32 {
    palette().bg_raised
}
pub fn bg_overlay() -> Color32 {
    palette().bg_overlay
}
pub fn bg_sunken() -> Color32 {
    palette().bg_sunken
}
pub fn bg_hover() -> Color32 {
    palette().bg_hover
}
pub fn border_subtle() -> Color32 {
    palette().border_subtle
}
pub fn border_strong() -> Color32 {
    palette().border_strong
}
pub fn text_primary() -> Color32 {
    palette().text_primary
}
pub fn text_secondary() -> Color32 {
    palette().text_secondary
}
pub fn text_muted() -> Color32 {
    palette().text_muted
}
pub fn text_disabled() -> Color32 {
    palette().text_disabled
}

/// The one accent: focus, selection, active mode, playhead and primary action.
pub fn accent() -> Color32 {
    palette().accent_default
}
pub fn accent_text() -> Color32 {
    palette().accent_text
}
pub fn accent_faint() -> Color32 {
    palette().accent_faint
}
pub fn focus() -> Color32 {
    palette().focus
}
pub fn selection() -> Color32 {
    palette().selection
}
pub fn bg_pressed() -> Color32 {
    palette().pressed
}

/// Hover shade of a filled accent control (accent mixed toward the surface).
pub fn accent_hover() -> Color32 {
    mix(accent(), bg_surface(), 0.12)
}

/// Pressed shade of a filled accent control.
pub fn accent_pressed() -> Color32 {
    mix(accent(), bg_surface(), 0.24)
}

// ---- semantic status pairs (text on matching faint) --------------------------

pub fn up() -> Color32 {
    palette().status_up_text
}
pub fn up_faint() -> Color32 {
    palette().status_up_faint
}
pub fn down() -> Color32 {
    palette().status_down_text
}
pub fn down_faint() -> Color32 {
    palette().status_down_faint
}
pub fn warning() -> Color32 {
    palette().status_warning_text
}
pub fn warning_faint() -> Color32 {
    palette().status_warning_faint
}
pub fn info() -> Color32 {
    palette().status_info_text
}
pub fn info_faint() -> Color32 {
    palette().status_info_faint
}

// ---- shape and size tokens ---------------------------------------------------

/// Radii: xs 2 (keyframes, bars), sm 4 (buttons, inputs, tabs), md 6 (nodes,
/// menus), lg 8 (panels, dialogs).
pub const SHAPE_XS: u8 = metrics::RADIUS_SM - 2;
pub const SHAPE_S: u8 = metrics::RADIUS_SM;
pub const SHAPE_M: u8 = metrics::RADIUS_MD;
pub const SHAPE_XL: u8 = metrics::RADIUS_LG;

/// Below this inspector width, parameter captions stack above their controls.
pub const COMPACT_INSPECTOR_WIDTH: f32 = 220.0;

/// Width of the Parameters pane in the dock.
pub const PARAMS_WIDTH: f32 = 300.0;

/// Width of the docs detail pane (DOP, COP, VOP, ...) in the dock.
pub const DETAIL_WIDTH: f32 = 380.0;

/// Rows of workstation chrome.
pub const MENU_HEIGHT: f32 = 24.0;
pub const SHELF_TABS_HEIGHT: f32 = 26.0;
pub const SHELF_HEIGHT: f32 = 44.0;
pub const TOOLBAR_HEIGHT: f32 = 28.0;
pub const STATUS_HEIGHT: f32 = 24.0;
pub const TIMELINE_HEIGHT: f32 = 84.0;

/// Dense and comfortable row heights.
pub const ROW_DENSE: f32 = metrics::ROW_DENSE;
pub const ROW_COMFORTABLE: f32 = metrics::ROW_COMFORTABLE;

// ---- type scale -------------------------------------------------------------

/// Dense workstation scale: panel titles 12, body 12, labels and captions 11.
/// No interface text goes below 11 px.
pub const FONT_DISPLAY: f32 = 24.0;
pub const FONT_TITLE: f32 = 12.0;
pub const FONT_HEADING: f32 = 12.0;
pub const FONT_BODY: f32 = 12.0;
pub const FONT_SMALL: f32 = 11.0;
pub const FONT_CAPTION: f32 = 11.0;
pub const FONT_MONO: f32 = 11.0;

const MEDIUM_FAMILY: &str = "inter-medium";
const SEMIBOLD_FAMILY: &str = "inter-semibold";
const BOLD_FAMILY: &str = "inter-bold";
const READOUT_FAMILY: &str = "jetbrains-readout";

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MEDIUM_FAMILY.into()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD_FAMILY.into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD_FAMILY.into()))
}

/// Numeric readout face (tabular figures).
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(READOUT_FAMILY.into()))
}

pub fn display() -> FontId {
    semibold(FONT_DISPLAY)
}

pub fn headline_small() -> FontId {
    semibold(FONT_HEADING)
}

pub fn title_medium() -> FontId {
    semibold(FONT_HEADING)
}

pub fn title_small() -> FontId {
    medium(FONT_BODY)
}

pub fn body_medium() -> FontId {
    regular(FONT_BODY)
}

pub fn body_small() -> FontId {
    regular(FONT_SMALL)
}

pub fn label_large() -> FontId {
    medium(FONT_SMALL)
}

pub fn label_medium() -> FontId {
    medium(FONT_CAPTION)
}

/// Section headers: 11 px semibold with letter spacing.
pub fn label_small() -> FontId {
    semibold(FONT_CAPTION)
}

/// Small secondary readout used in chrome, not body copy.
pub fn micro() -> FontId {
    medium(FONT_CAPTION)
}

pub fn readout() -> FontId {
    mono(FONT_MONO)
}

// ---- helpers ----------------------------------------------------------------

/// Linear (gamma space) mix of two colours, used for control state layers.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let blend = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        blend(a.r(), b.r()),
        blend(a.g(), b.g()),
        blend(a.b(), b.b()),
        blend(a.a(), b.a()),
    )
}

/// State layer: content colour at 5% (hover) or 9% (pressed).
fn state_fill(base: Color32, content: Color32, hovered: bool, pressed: bool) -> Color32 {
    if pressed {
        mix(base, content, 0.09)
    } else if hovered {
        mix(base, content, 0.05)
    } else {
        base
    }
}

pub fn elevation2() -> Shadow {
    Shadow {
        offset: [0, 8],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(120),
    }
}

pub fn elevation3() -> Shadow {
    Shadow {
        offset: [0, 14],
        blur: 44,
        spread: 0,
        color: Color32::from_black_alpha(160),
    }
}

/// Applies the active Ember palette, type scale and spacing to `ctx`.
pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.set_theme(if dark() {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
    ember_tokens::apply_ember_style(ctx, dark());

    // Install the same visuals in both egui theme slots so a Windows theme
    // change cannot wash the menus out.
    let current = if dark() {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    let mut visuals = ctx.style_of(current).visuals.clone();
    visuals.override_text_color = Some(text_primary());
    visuals.panel_fill = bg_surface();
    visuals.window_fill = bg_overlay();
    visuals.faint_bg_color = bg_raised();
    visuals.extreme_bg_color = bg_sunken();
    visuals.error_fg_color = down();
    visuals.warn_fg_color = warning();
    visuals.hyperlink_color = accent();
    visuals.window_corner_radius = CornerRadius::same(SHAPE_M);
    visuals.menu_corner_radius = CornerRadius::same(SHAPE_M);
    visuals.window_shadow = elevation3();
    visuals.popup_shadow = elevation2();
    visuals.window_stroke = Stroke::new(1.0, border_strong());
    visuals.selection.bg_fill = selection();
    visuals.selection.stroke = Stroke::new(1.0, accent());
    visuals.slider_trailing_fill = true;

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
    widgets.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, border_subtle());
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, text_secondary());
    widgets.noninteractive.corner_radius = CornerRadius::same(SHAPE_S);

    widgets.inactive.bg_fill = bg_raised();
    widgets.inactive.weak_bg_fill = bg_raised();
    widgets.inactive.bg_stroke = Stroke::new(1.0, border_strong());
    widgets.inactive.fg_stroke = Stroke::new(1.0, text_primary());
    widgets.inactive.corner_radius = CornerRadius::same(SHAPE_S);

    widgets.hovered.bg_fill = bg_hover();
    widgets.hovered.weak_bg_fill = bg_hover();
    widgets.hovered.bg_stroke = Stroke::new(1.0, border_strong());
    widgets.hovered.fg_stroke = Stroke::new(1.0, text_primary());
    widgets.hovered.corner_radius = CornerRadius::same(SHAPE_S);

    widgets.active.bg_fill = bg_pressed();
    widgets.active.weak_bg_fill = bg_pressed();
    widgets.active.bg_stroke = Stroke::new(1.0, accent());
    widgets.active.fg_stroke = Stroke::new(1.0, text_primary());
    widgets.active.corner_radius = CornerRadius::same(SHAPE_S);

    widgets.open.bg_fill = bg_overlay();
    widgets.open.weak_bg_fill = bg_overlay();
    widgets.open.bg_stroke = Stroke::new(1.0, border_subtle());
    widgets.open.fg_stroke = Stroke::new(1.0, text_primary());
    widgets.open.corner_radius = CornerRadius::same(SHAPE_S);

    ctx.set_visuals_of(egui::Theme::Dark, visuals.clone());
    ctx.set_visuals_of(egui::Theme::Light, visuals);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(4.0, 4.0);
        style.spacing.button_padding = egui::vec2(6.0, 2.0);
        style.spacing.interact_size = egui::vec2(metrics::TARGET_MIN, metrics::TARGET_MIN);
        style.spacing.combo_width = 130.0;
        style.spacing.slider_width = 120.0;
        style.spacing.indent = 12.0;
        style.spacing.menu_margin = Margin::same(4);
        style
            .text_styles
            .insert(egui::TextStyle::Body, body_medium());
        style
            .text_styles
            .insert(egui::TextStyle::Button, medium(FONT_BODY));
        style
            .text_styles
            .insert(egui::TextStyle::Small, body_small());
        style
            .text_styles
            .insert(egui::TextStyle::Heading, headline_small());
        style
            .text_styles
            .insert(egui::TextStyle::Monospace, mono(FONT_MONO));
    });
}

/// Bundled Ember faces: Inter for interface text, JetBrains Mono for numbers
/// and paths. Both are SIL OFL 1.1; the licence files sit next to the fonts.
fn install_fonts(ctx: &egui::Context) {
    // The default egui fonts are not bundled; every family is filled below.
    let mut fonts = egui::FontDefinitions::default();
    fonts.families.clear();
    let mut insert = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(
            name.to_owned(),
            std::sync::Arc::new(egui::FontData::from_static(bytes)),
        );
    };
    insert("inter", include_bytes!("../assets/fonts/Inter-Regular.ttf"));
    insert(
        "inter-medium-font",
        include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    );
    insert(
        "inter-semibold-font",
        include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    );
    insert(
        "inter-bold-font",
        include_bytes!("../assets/fonts/Inter-Bold.ttf"),
    );
    insert(
        "jbmono",
        include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    );
    insert(
        "jbmono-medium",
        include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf"),
    );

    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "inter".to_owned());
    proportional.push("jbmono".to_owned());

    fonts.families.insert(
        FontFamily::Name(MEDIUM_FAMILY.into()),
        vec![
            "inter-medium-font".to_owned(),
            "inter".to_owned(),
            "jbmono".to_owned(),
        ],
    );
    fonts.families.insert(
        FontFamily::Name(SEMIBOLD_FAMILY.into()),
        vec![
            "inter-semibold-font".to_owned(),
            "inter".to_owned(),
            "jbmono".to_owned(),
        ],
    );
    fonts.families.insert(
        FontFamily::Name(BOLD_FAMILY.into()),
        vec![
            "inter-bold-font".to_owned(),
            "inter".to_owned(),
            "jbmono".to_owned(),
        ],
    );
    fonts.families.insert(
        FontFamily::Name(READOUT_FAMILY.into()),
        vec![
            "jbmono-medium".to_owned(),
            "jbmono".to_owned(),
            "inter".to_owned(),
        ],
    );
    fonts.families.insert(
        FontFamily::Monospace,
        vec![
            "jbmono".to_owned(),
            "jbmono-medium".to_owned(),
            "inter".to_owned(),
        ],
    );

    ctx.set_fonts(fonts);
}

// ---- components -------------------------------------------------------------

/// Filled, outlined and text command buttons.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Filled,
    Outlined,
    Text,
}

pub fn button(ui: &mut egui::Ui, text: &str, kind: ButtonKind) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), label_large(), text_primary());
    let size = egui::vec2((galley.size().x + 16.0).max(44.0), metrics::ROW_DENSE);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();

    let (fill, content, stroke) = match kind {
        ButtonKind::Filled => (
            if pressed {
                accent_pressed()
            } else if hovered {
                accent_hover()
            } else {
                accent()
            },
            accent_text(),
            Stroke::NONE,
        ),
        ButtonKind::Outlined => (
            if pressed {
                bg_pressed()
            } else if hovered {
                bg_hover()
            } else {
                bg_raised()
            },
            text_primary(),
            Stroke::new(1.0, border_strong()),
        ),
        ButtonKind::Text => (
            if pressed {
                bg_pressed()
            } else if hovered {
                bg_hover()
            } else {
                Color32::TRANSPARENT
            },
            if hovered {
                text_primary()
            } else {
                text_secondary()
            },
            Stroke::NONE,
        ),
    };

    let painter = ui.painter().clone();
    painter.rect(
        rect,
        CornerRadius::same(SHAPE_S),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.center() - galley.size() * 0.5, galley, content);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn text_button(ui: &mut egui::Ui, text: &str) -> bool {
    button(ui, text, ButtonKind::Text).clicked()
}

/// Ember toggle: a 26 x 14 track with a 10 px thumb inside a dense row.
pub fn switch(ui: &mut egui::Ui, value: &mut bool, label: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), metrics::ROW_DENSE),
        egui::Sense::click(),
    );
    let mut changed = false;
    if response.clicked() {
        *value = !*value;
        changed = true;
    }

    let track = egui::Rect::from_min_size(
        egui::pos2(rect.right() - 26.0, rect.center().y - 7.0),
        egui::vec2(26.0, 14.0),
    );
    let t = ui.ctx().animate_bool_with_time(
        response.id.with("switch_anim"),
        *value,
        metrics::MOTION_BASE,
    );
    let painter = ui.painter().clone();
    painter.rect(
        track,
        CornerRadius::same(7),
        mix(bg_border_mix(), accent(), t),
        Stroke::new(
            1.0,
            if response.hovered() && t < 0.5 {
                border_strong()
            } else {
                Color32::TRANSPARENT
            },
        ),
        egui::StrokeKind::Inside,
    );
    painter.circle_filled(
        egui::pos2(
            track.left() + 7.0 + (track.width() - 14.0) * t,
            track.center().y,
        ),
        5.0,
        mix(text_muted(), accent_text(), t),
    );

    if !label.is_empty() {
        painter.text(
            egui::pos2(rect.left(), rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            body_small(),
            if response.hovered() {
                text_primary()
            } else {
                text_secondary()
            },
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
    changed
}

/// Off-track colour of a toggle.
fn bg_border_mix() -> Color32 {
    mix(bg_sunken(), border_strong(), 0.6)
}

/// Ember selectable chip: 4 px radius, accent-faint fill when selected.
pub fn chip(ui: &mut egui::Ui, text: &str, selected: bool) -> bool {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        label_medium(),
        if selected {
            text_primary()
        } else {
            text_secondary()
        },
    );
    let size = egui::vec2((galley.size().x + 12.0).max(36.0), metrics::ROW_DENSE);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();

    let (fill, content, stroke) = if selected {
        (accent_faint(), text_primary(), Stroke::new(1.0, accent()))
    } else {
        (
            state_fill(Color32::TRANSPARENT, text_primary(), hovered, pressed),
            if hovered {
                text_primary()
            } else {
                text_secondary()
            },
            Stroke::NONE,
        )
    };

    let painter = ui.painter().clone();
    painter.rect(
        rect,
        CornerRadius::same(SHAPE_S),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.center() - galley.size() * 0.5, galley, content);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Segmented control: dense sunken track, raised active segment.
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    options: &[(T, &str)],
    value: &mut T,
) -> bool {
    let font = label_medium();
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, label)| {
            ui.painter()
                .layout_no_wrap((*label).to_owned(), font.clone(), text_primary())
                .size()
                .x
                + 16.0
        })
        .collect();
    let total = widths.iter().sum::<f32>() + options.len().saturating_sub(1) as f32 + 4.0;
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(total, metrics::ROW_DENSE), egui::Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(SHAPE_S),
        bg_sunken(),
        Stroke::new(1.0, border_subtle()),
        egui::StrokeKind::Inside,
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink(2.0))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 2.0;
    let mut changed = false;
    for ((option, label), width) in options.iter().zip(widths) {
        let selected = *value == *option;
        if segment_sized(&mut child, label, width, selected) && !selected {
            *value = *option;
            changed = true;
        }
    }
    changed
}

fn segment_sized(ui: &mut egui::Ui, text: &str, width: f32, selected: bool) -> bool {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        label_medium(),
        if selected {
            text_primary()
        } else {
            text_secondary()
        },
    );
    let size = egui::vec2(width, 18.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = response.hovered();
    let fill = if selected {
        bg_overlay()
    } else if hovered {
        bg_hover()
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect(
            rect,
            CornerRadius::same(SHAPE_S),
            fill,
            if selected {
                Stroke::new(1.0, border_strong())
            } else {
                Stroke::NONE
            },
            egui::StrokeKind::Inside,
        );
    }
    ui.painter().galley(
        rect.center() - galley.size() * 0.5,
        galley,
        if selected {
            text_primary()
        } else {
            text_secondary()
        },
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Heavier field for the inspected node's name.
pub fn name_field(ui: &mut egui::Ui, text: &mut String, hint: &str) -> egui::Response {
    egui::Frame::new()
        .fill(bg_sunken())
        .stroke(Stroke::new(1.0, border_strong()))
        .corner_radius(CornerRadius::same(SHAPE_S))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY)
                    .background_color(Color32::TRANSPARENT)
                    .frame(egui::Frame::NONE)
                    .font(title_medium()),
            )
        })
        .inner
}

/// Compact text field: sunken fill, strong border.
pub fn text_field(ui: &mut egui::Ui, text: &mut String, hint: &str) -> egui::Response {
    egui::Frame::new()
        .fill(bg_sunken())
        .stroke(Stroke::new(1.0, border_strong()))
        .corner_radius(CornerRadius::same(SHAPE_S))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY)
                    .background_color(Color32::TRANSPARENT)
                    .frame(egui::Frame::NONE)
                    .font(body_small()),
            )
        })
        .inner
}

/// A compact number field with a real border and a tabular readout.
pub fn number_field(ui: &mut egui::Ui, value: &mut f32, speed: f32) -> bool {
    number_field_sized(ui, value, speed, 54.0)
}

pub fn number_field_sized(ui: &mut egui::Ui, value: &mut f32, speed: f32, width: f32) -> bool {
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(width, metrics::ROW_DENSE), egui::Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(SHAPE_S),
        bg_sunken(),
        Stroke::new(1.0, border_strong()),
        egui::StrokeKind::Inside,
    );
    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(4.0, 1.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    inner.style_mut().override_font_id = Some(mono(FONT_MONO));
    inner.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    inner.visuals_mut().widgets.hovered.weak_bg_fill = Color32::TRANSPARENT;
    inner.visuals_mut().widgets.active.weak_bg_fill = Color32::TRANSPARENT;
    inner.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
    inner.visuals_mut().widgets.hovered.bg_stroke = Stroke::NONE;
    inner
        .add_sized(
            [width - 8.0, 20.0],
            egui::DragValue::new(value)
                .speed(speed)
                .fixed_decimals(2)
                .min_decimals(1),
        )
        .changed()
}

/// Section header: 11 px semibold, upper case, with letter spacing.
pub fn overline(ui: &mut egui::Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(text.to_uppercase())
            .font(label_small())
            .extra_letter_spacing(0.6)
            .color(text_muted()),
    );
}

pub fn divider(ui: &mut egui::Ui) {
    ui.add_space(3.0);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(0), border_subtle());
    ui.add_space(4.0);
}

/// Raised menu surface: overlay fill, 6 px radius, overlay shadow.
pub fn menu_surface<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(bg_overlay())
        .stroke(Stroke::new(1.0, border_strong()))
        .corner_radius(CornerRadius::same(SHAPE_M))
        .inner_margin(Margin::same(4))
        .shadow(elevation2())
        .show(ui, add)
        .inner
}

fn menu_row(
    ui: &mut egui::Ui,
    icon: Option<crate::icons::Icon>,
    text: &str,
    shortcut: &str,
) -> bool {
    let width = ui.available_width();
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, metrics::ROW_DENSE), egui::Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(SHAPE_S), bg_hover());
    }
    let mut left = rect.left() + 6.0;
    if let Some(icon) = icon {
        crate::icons::paint(
            ui.painter(),
            Rect::from_center_size(egui::pos2(left + 7.0, rect.center().y), Vec2::splat(14.0)),
            icon,
            if response.hovered() {
                text_primary()
            } else {
                text_secondary()
            },
        );
        left += 20.0;
    }
    ui.painter().text(
        egui::pos2(left, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        body_small(),
        text_primary(),
    );
    if !shortcut.is_empty() {
        ui.painter().text(
            egui::pos2(rect.right() - 6.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            shortcut,
            mono(FONT_CAPTION),
            text_muted(),
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Ember menu row: 28 px, 4 px hover layer, 12 px label.
pub fn menu_item(ui: &mut egui::Ui, text: &str) -> bool {
    menu_row(ui, None, text, "")
}

/// A compact menu row with a shortcut on the trailing edge.
pub fn menu_item_shortcut(ui: &mut egui::Ui, text: &str, shortcut: &str) -> bool {
    menu_row(ui, None, text, shortcut)
}

/// Ember slider: 24 px hit height, 4 px track, 12 px bordered thumb and a
/// tabular readout. Animated channels use the warning token.
pub fn value_slider_sized(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
    animated: bool,
) -> bool {
    let mut changed = false;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width, metrics::ROW_DENSE),
        egui::Sense::click_and_drag(),
    );
    let painter = ui.painter().clone();
    if response.hovered() || response.dragged() {
        painter.rect_filled(
            rect,
            CornerRadius::same(SHAPE_S),
            bg_hover().gamma_multiply(0.55),
        );
    }

    let readout_width = 40.0;
    let rail = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 2.0, rect.center().y - 2.0),
        egui::pos2(rect.right() - readout_width, rect.center().y + 2.0),
    );
    let accent = if animated { warning() } else { accent() };
    if response.dragged() || response.clicked() {
        if let Some(position) = ui.input(|input| input.pointer.interact_pos()) {
            if rail.width() > 1.0 {
                let t = ((position.x - rail.left()) / rail.width()).clamp(0.0, 1.0);
                let next = *range.start() + (*range.end() - *range.start()) * t;
                if (next - *value).abs() > f32::EPSILON {
                    *value = next;
                    changed = true;
                }
            }
        }
    }

    let span = *range.end() - *range.start();
    let t = if span.abs() > f32::EPSILON {
        ((*value - *range.start()) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let track = egui::Rect::from_center_size(rail.center(), Vec2::new(rail.width(), 4.0));
    painter.rect_filled(track, CornerRadius::same(2), bg_hover());
    painter.rect_filled(
        egui::Rect::from_min_max(
            track.min,
            egui::pos2(track.left() + track.width() * t, track.bottom()),
        ),
        CornerRadius::same(2),
        accent,
    );
    let center = egui::pos2(rail.left() + rail.width() * t, rail.center().y);
    if response.hovered() || response.dragged() {
        painter.circle_filled(center, 7.0, accent.gamma_multiply(0.22));
    }
    painter.circle_filled(center, 5.0, bg_surface());
    painter.circle_stroke(center, 5.0, Stroke::new(1.0, accent));

    painter.text(
        egui::pos2(rect.right(), rect.center().y),
        egui::Align2::RIGHT_CENTER,
        format!("{value:.2}"),
        mono(FONT_CAPTION),
        if animated { warning() } else { text_muted() },
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    changed
}

/// Transport glyphs, painted with Lucide geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportIcon {
    ToStart,
    Play,
    Pause,
    StepBack,
    StepForward,
    ToEnd,
}

impl TransportIcon {
    fn icon(self) -> crate::icons::Icon {
        match self {
            TransportIcon::ToStart => crate::icons::Icon::ToStart,
            TransportIcon::Play => crate::icons::Icon::Play,
            TransportIcon::Pause => crate::icons::Icon::Pause,
            TransportIcon::StepBack => crate::icons::Icon::StepBack,
            TransportIcon::StepForward => crate::icons::Icon::StepForward,
            TransportIcon::ToEnd => crate::icons::Icon::ToEnd,
        }
    }
}

/// Square transport button. `filled` is the primary play/pause cell.
pub fn transport(ui: &mut egui::Ui, icon: TransportIcon, filled: bool) -> egui::Response {
    let size = metrics::ROW_DENSE;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let painter = ui.painter().clone();

    if filled {
        let fill = if pressed {
            accent_pressed()
        } else if hovered {
            accent_hover()
        } else {
            accent()
        };
        painter.rect_filled(rect, CornerRadius::same(SHAPE_S), fill);
    } else {
        let fill = if pressed {
            bg_pressed()
        } else if hovered {
            bg_hover()
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            painter.rect_filled(rect, CornerRadius::same(SHAPE_S), fill);
        }
    }

    crate::icons::paint(
        &painter,
        Rect::from_center_size(rect.center(), Vec2::splat(size * 0.6)),
        icon.icon(),
        if filled {
            accent_text()
        } else if hovered {
            text_primary()
        } else {
            text_secondary()
        },
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Node-family signal built from the semantic status tokens.
pub fn category_accent(category: crate::nodes::Category) -> Color32 {
    match category {
        crate::nodes::Category::Generator => info(),
        crate::nodes::Category::Modifier => warning(),
        crate::nodes::Category::Combiner => up(),
    }
}

#[cfg(test)]
mod tests {
    fn luminance(color: egui::Color32) -> f32 {
        let channel = |value: u8| {
            let value = value as f32 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    fn contrast(a: egui::Color32, b: egui::Color32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn both_themes_settle_on_ember_tokens() {
        super::set_dark(true);
        let ctx = egui::Context::default();
        super::apply(&ctx);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let style = ctx.style_of(theme);
            assert!(style.visuals.dark_mode, "{theme:?} uses the dark palette");
            assert_eq!(style.visuals.window_fill, super::bg_overlay());
            assert_eq!(style.visuals.panel_fill, super::bg_surface());
            assert_eq!(style.visuals.extreme_bg_color, super::bg_sunken());
            assert_eq!(
                style.visuals.override_text_color,
                Some(super::text_primary())
            );
        }
        assert!(
            contrast(super::text_primary(), super::bg_overlay()) >= 7.0,
            "dark menu text must stay legible"
        );

        super::set_dark(false);
        super::apply(&ctx);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let style = ctx.style_of(theme);
            assert!(!style.visuals.dark_mode, "{theme:?} uses the light palette");
            assert_eq!(style.visuals.window_fill, super::bg_overlay());
            assert_eq!(style.visuals.panel_fill, super::bg_surface());
        }
        assert!(
            contrast(super::text_primary(), super::bg_overlay()) >= 7.0,
            "light menu text must stay legible"
        );
        super::set_dark(true);
    }

    #[test]
    fn status_pairs_keep_contrast() {
        super::set_dark(true);
        for dark in [true, false] {
            super::set_dark(dark);
            for (text, faint, name) in [
                (super::up(), super::up_faint(), "up"),
                (super::down(), super::down_faint(), "down"),
                (super::warning(), super::warning_faint(), "warning"),
                (super::info(), super::info_faint(), "info"),
            ] {
                let ratio = contrast(text, faint);
                assert!(
                    ratio >= 4.5,
                    "{name} contrast is only {ratio:.1}:1 in {} theme",
                    if dark { "dark" } else { "light" }
                );
            }
            let muted = contrast(super::text_muted(), super::bg_surface());
            assert!(muted >= 4.5, "muted text contrast is {muted:.1}:1");
        }
        super::set_dark(true);
    }
}
