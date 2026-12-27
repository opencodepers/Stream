//! Stream's theme, built on the OpenCodePers UI design-system crate.
//!
//! The kit owns the palette, the STREAM accent, fonts, density, spacing and
//! the shared widgets. This module keeps Stream's runtime theme switch, the
//! dense editor layout constants and the small set of helpers the kit does not
//! provide (status colours, a selectable chip, transport buttons and plain
//! section labels). The design notes live in `docs/ember/designsystem.md`.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Color32, CornerRadius, FontId, Margin, Rect, RichText, Stroke, Vec2};

pub use egui::epaint::Shadow;
use opencodepers_ui::{
    Density, MenuItem, Mode, NumberInput, Palette, STREAM, Slider, Theme,
    tokens::{mix as kit_mix, radius},
};

// ---- theme switch -----------------------------------------------------------

/// The editor starts in the dark theme.
static DARK: AtomicBool = AtomicBool::new(true);
/// Stream's workstation density: the kit's Dense scale matches Stream's 22 px rows.
const DENSITY: Density = Density::Dense;

pub fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

pub fn set_dark(on: bool) {
    DARK.store(on, Ordering::Relaxed);
}

pub fn toggle() {
    DARK.store(!dark(), Ordering::Relaxed);
}

/// The kit theme Stream installs for the current mode and the STREAM accent.
pub fn kit_theme() -> Theme {
    Theme::new(
        STREAM,
        if dark() { Mode::Dark } else { Mode::Light },
        DENSITY,
    )
}

/// The active palette from the installed kit theme.
pub fn palette() -> Palette {
    kit_theme().palette
}

// ---- colour tokens ----------------------------------------------------------

pub fn bg_canvas() -> Color32 {
    palette().canvas
}
pub fn bg_surface() -> Color32 {
    palette().surface
}
pub fn bg_raised() -> Color32 {
    palette().control
}
pub fn bg_overlay() -> Color32 {
    palette().overlay
}
pub fn bg_sunken() -> Color32 {
    palette().well
}
pub fn bg_hover() -> Color32 {
    palette().control_hover
}
pub fn border_subtle() -> Color32 {
    palette().border
}
pub fn border_strong() -> Color32 {
    palette().border_strong
}
pub fn text_primary() -> Color32 {
    palette().text
}
pub fn text_secondary() -> Color32 {
    palette().text_muted
}
pub fn text_muted() -> Color32 {
    palette().text_faint
}
pub fn text_disabled() -> Color32 {
    palette().text_faint
}

/// The one accent: focus, selection, active mode, playhead and primary action.
pub fn accent() -> Color32 {
    palette().accent
}
/// Accent used as text or a thin line on a panel surface.
pub fn accent_text() -> Color32 {
    palette().accent_text
}
/// Text and icons painted on top of a filled accent control.
pub fn on_accent() -> Color32 {
    palette().on_accent
}
pub fn accent_faint() -> Color32 {
    palette().accent_soft
}
pub fn focus() -> Color32 {
    palette().accent_text
}
pub fn selection() -> Color32 {
    palette().accent_soft
}
pub fn bg_pressed() -> Color32 {
    palette().control_active
}

/// Hover shade of a filled accent control.
pub fn accent_hover() -> Color32 {
    palette().accent_hover
}

/// Pressed shade of a filled accent control.
pub fn accent_pressed() -> Color32 {
    palette().accent_active
}

// ---- semantic status pairs (text on matching faint) --------------------------
// The kit provides danger text and fill; Stream keeps its green/amber/blue
// status pairs and the light danger wash, which are not kit tokens.

fn status_color(dark_value: u32, light_value: u32) -> Color32 {
    let rgb = |hex: u32| Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
    if dark() {
        rgb(dark_value)
    } else {
        rgb(light_value)
    }
}

pub fn up() -> Color32 {
    status_color(0x8dd8a9, 0x14643b)
}
pub fn up_faint() -> Color32 {
    status_color(0x173326, 0xe0f0e6)
}
pub fn down() -> Color32 {
    palette().danger_text()
}
pub fn down_faint() -> Color32 {
    status_color(0x3a2025, 0xfae9ea)
}
pub fn warning() -> Color32 {
    status_color(0xebc788, 0x754e06)
}
pub fn warning_faint() -> Color32 {
    status_color(0x382d1b, 0xf5ead5)
}
pub fn info() -> Color32 {
    status_color(0x9dbeeb, 0x28578f)
}
pub fn info_faint() -> Color32 {
    status_color(0x1c2b3d, 0xe1eaf5)
}

// ---- shape and size tokens ---------------------------------------------------

/// Radii: xs 2 (keyframes, bars), sm 4 (buttons, inputs, tabs), md 6 (nodes,
/// menus), lg 8 (panels, dialogs). The kit names the 4 px control/overlay
/// radii; the extra steps keep Stream's denser editor forms.
pub const SHAPE_XS: u8 = 2;
pub const SHAPE_S: u8 = radius::CONTROL;
pub const SHAPE_M: u8 = 6;
pub const SHAPE_XL: u8 = 8;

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

/// Dense and comfortable row heights from the kit's density scale.
pub const ROW_DENSE: f32 = opencodepers_ui::Metrics::new(Density::Dense).control;
pub const ROW_COMFORTABLE: f32 = opencodepers_ui::Metrics::new(Density::Comfortable).control;

// ---- type scale -------------------------------------------------------------

/// Dense workstation scale: panel titles 12, body 12, labels and captions 11.
/// No interface text goes below 11 px. Faces come from the kit's bundled
/// Source Sans 3 and Source Code Pro families.
pub const FONT_DISPLAY: f32 = 24.0;
pub const FONT_TITLE: f32 = 12.0;
pub const FONT_HEADING: f32 = 12.0;
pub const FONT_BODY: f32 = 12.0;
pub const FONT_SMALL: f32 = 11.0;
pub const FONT_CAPTION: f32 = 11.0;
pub const FONT_MONO: f32 = 11.0;

pub fn regular(size: f32) -> FontId {
    opencodepers_ui::fonts::regular(size)
}

pub fn medium(size: f32) -> FontId {
    opencodepers_ui::fonts::medium(size)
}

pub fn semibold(size: f32) -> FontId {
    opencodepers_ui::fonts::semibold(size)
}

/// The kit bundles regular and semibold faces; bold maps to semibold.
pub fn bold(size: f32) -> FontId {
    opencodepers_ui::fonts::semibold(size)
}

/// Numeric readout face (tabular figures).
pub fn mono(size: f32) -> FontId {
    opencodepers_ui::fonts::mono(size)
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

/// Linear (gamma space) mix of two colours, from the kit tokens.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    kit_mix(a, b, t)
}

pub fn elevation2() -> Shadow {
    Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if dark() { 110 } else { 40 }),
    }
}

pub fn elevation3() -> Shadow {
    Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if dark() { 110 } else { 40 }),
    }
}

/// Installs the kit theme with the STREAM accent, its fonts, spacing and
/// widget styling for the active dark/light mode.
pub fn apply(ctx: &egui::Context) {
    opencodepers_ui::install(ctx, &kit_theme());
    // Editor-only geometry that the kit does not own.
    ctx.all_styles_mut(|style| {
        style.spacing.combo_width = 130.0;
        style.spacing.slider_width = 120.0;
        style.spacing.indent = 12.0;
        style.spacing.menu_margin = Margin::same(4);
    });
}

// ---- local helpers the kit does not provide ---------------------------------

/// Selectable chip used for node-family filters and mode toggles. The kit has
/// no chip component; the palette and type come from the kit theme.
pub fn chip(ui: &mut egui::Ui, text: &str, selected: bool) -> bool {
    let p = palette();
    let fg = if selected {
        p.accent_text
    } else {
        p.text_faint
    };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), label_medium(), fg);
    let size = egui::vec2((galley.size().x + 16.0).max(36.0), ROW_DENSE);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if selected {
        p.accent_soft
    } else {
        opencodepers_ui::primitives::state_fill(
            ui,
            &response,
            [Color32::TRANSPARENT, p.control_hover, p.control_active],
        )
    };
    let stroke = if selected {
        Stroke::new(1.0, p.accent_text)
    } else {
        Stroke::NONE
    };
    let painter = ui.painter().clone();
    painter.rect(
        rect,
        CornerRadius::same(SHAPE_S),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.center() - galley.size() * 0.5, galley, fg);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Compact frame adapter for Stream's `number_field` call sites, which keep
/// their `f32` values. The field itself is the kit's `NumberInput`.
pub fn number_field(ui: &mut egui::Ui, value: &mut f32, speed: f32) -> bool {
    number_field_sized(ui, value, speed, 54.0)
}

pub fn number_field_sized(ui: &mut egui::Ui, value: &mut f32, speed: f32, width: f32) -> bool {
    let mut shown = f64::from(*value);
    let response = ui.add(
        NumberInput::new(&mut shown)
            // The kit drags at a quarter of `step` per point; Stream's old
            // field moved at `speed` per point.
            .step(f64::from(speed.max(0.001)) * 4.0)
            .decimals(2)
            .width(width),
    );
    if response.changed() {
        *value = shown as f32;
        true
    } else {
        false
    }
}

/// Section header: 11 px semibold, upper case, with letter spacing. The kit's
/// `SectionHeader` is a collapsible disclosure; this stays a plain label.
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

/// Raised menu surface for Stream's own floating popups. Menu rows themselves
/// use the kit's `MenuItem`.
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

/// Kit menu row with an optional trailing shortcut.
pub fn menu_item(ui: &mut egui::Ui, text: &str) -> bool {
    ui.add(MenuItem::new(text)).clicked()
}

pub fn menu_item_shortcut(ui: &mut egui::Ui, text: &str, shortcut: &str) -> bool {
    ui.add(MenuItem::new(text).shortcut(shortcut)).clicked()
}

/// Kit slider adapter for Stream's `f32` values and width. The kit slider has
/// no separate animated-channel colour; the key editor still marks the channel.
pub fn value_slider_sized(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
    _animated: bool,
) -> bool {
    let mut shown = f64::from(*value);
    let low = f64::from(*range.start());
    let high = f64::from(*range.end());
    let step = ((high - low) / 100.0).clamp(0.001, 1.0);
    let response = ui.add(
        Slider::new(&mut shown, low..=high)
            .step(step)
            .decimals(2)
            .width(width),
    );
    if response.changed() {
        *value = shown as f32;
        true
    } else {
        false
    }
}

/// Transport glyphs, painted with Lucide geometry. The kit's icon set has no
/// transport glyphs, so Stream keeps this specialised control.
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
    let size = ROW_DENSE;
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
            on_accent()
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
    use std::sync::Mutex;

    use egui::epaint::Primitive;
    use opencodepers_ui::{Button, STREAM, ThemeExt};

    use super::*;

    static THEME_LOCK: Mutex<()> = Mutex::new(());

    fn luminance(color: Color32) -> f32 {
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

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn paints_primary_button(ctx: &egui::Context, color: Color32) -> bool {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 200.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            ui.add(Button::primary("Apply"));
        });
        output.textures_delta.clear();
        let shapes = ctx.tessellate(output.shapes, output.pixels_per_point);
        shapes.iter().any(|clipped| match &clipped.primitive {
            Primitive::Mesh(mesh) => mesh.vertices.iter().any(|vertex| vertex.color == color),
            _ => false,
        })
    }

    #[test]
    fn installs_stream_accent_and_paints_it() {
        let _guard = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let stream_fill = Color32::from_rgb(0x5C, 0x5C, 0xE0);
        assert_eq!(STREAM.fill, 0x5C5CE0);
        assert_eq!(STREAM.name, "Stream");

        set_dark(true);
        let ctx = egui::Context::default();
        apply(&ctx);
        let installed = ThemeExt::theme(&ctx);
        assert_eq!(
            installed.accent, STREAM,
            "Stream installs the kit's STREAM accent"
        );
        assert_eq!(installed.mode, Mode::Dark);
        assert_eq!(installed.density, Density::Dense);
        assert_eq!(installed.palette.accent, stream_fill);
        assert_eq!(accent(), stream_fill);
        assert_eq!(
            installed.palette.accent_text,
            Color32::from_rgb(0xC0, 0xC0, 0xFF)
        );
        assert_eq!(installed.palette.on_accent, Color32::WHITE);
        assert_eq!(
            ctx.style_of(egui::Theme::Dark).visuals.selection.bg_fill,
            installed.palette.accent_soft,
            "the kit theme setter writes its style into the egui context"
        );
        assert_eq!(
            ctx.style_of(egui::Theme::Dark).spacing.item_spacing,
            egui::vec2(installed.metrics.gap, installed.metrics.gap),
            "spacing comes from the kit density"
        );
        assert!(
            paints_primary_button(&ctx, stream_fill),
            "the kit primary button paints the STREAM accent fill"
        );

        set_dark(false);
        apply(&ctx);
        let installed = ThemeExt::theme(&ctx);
        assert_eq!(installed.accent, STREAM);
        assert_eq!(installed.mode, Mode::Light);
        assert_eq!(installed.palette.accent, stream_fill);
        assert_eq!(accent(), stream_fill);
        assert_eq!(
            ctx.style_of(egui::Theme::Light).visuals.selection.bg_fill,
            installed.palette.accent_soft
        );
        assert!(
            paints_primary_button(&ctx, stream_fill),
            "the STREAM accent is painted in the light theme too"
        );

        set_dark(true);
        apply(&ctx);
    }

    #[test]
    fn status_pairs_keep_contrast() {
        let _guard = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_dark(true);
        for dark in [true, false] {
            set_dark(dark);
            for (text, faint, name) in [
                (up(), up_faint(), "up"),
                (down(), down_faint(), "down"),
                (warning(), warning_faint(), "warning"),
                (info(), info_faint(), "info"),
            ] {
                let ratio = contrast(text, faint);
                assert!(
                    ratio >= 4.5,
                    "{name} contrast is only {ratio:.1}:1 in {} theme",
                    if dark { "dark" } else { "light" }
                );
            }
            let muted = contrast(text_muted(), bg_surface());
            assert!(muted >= 4.5, "muted text contrast is {muted:.1}:1");
        }
        set_dark(true);
        apply(&egui::Context::default());
    }
}
