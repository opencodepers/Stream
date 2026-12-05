//! Wanted Design System — dark workstation theme.
//!
//! One calibrated surface ladder, 6/8/12 px radius scale, Pretendard type
//! scale and a small set of components. Dense Houdini-style chrome keeps the
//! same visual language as the surfaces and documents the rest of the product.

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Rect, RichText, Stroke, Vec2};

pub use egui::epaint::Shadow;

// ---- colour roles -----------------------------------------------------------

pub const PRIMARY: Color32 = Color32::from_rgb(0x4C, 0x8D, 0xFF);
pub const PRIMARY_HOVER: Color32 = Color32::from_rgb(0x66, 0x9F, 0xFF);
pub const PRIMARY_PRESSED: Color32 = Color32::from_rgb(0x33, 0x78, 0xEE);
pub const ON_PRIMARY: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
pub const PRIMARY_CONTAINER: Color32 = Color32::from_rgb(0x16, 0x2A, 0x47);
pub const ON_PRIMARY_CONTAINER: Color32 = Color32::from_rgb(0x9C, 0xC6, 0xFF);

/// Wanted's semantic accents, used for key states and node families.
pub const TERTIARY: Color32 = Color32::from_rgb(0xFF, 0xB1, 0x3C);
pub const SUCCESS: Color32 = Color32::from_rgb(0x38, 0xD9, 0x8B);

pub const ERROR: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x6B);
pub const ON_ERROR: Color32 = Color32::from_rgb(0x2A, 0x0C, 0x0C);
pub const ERROR_CONTAINER: Color32 = Color32::from_rgb(0x3B, 0x1E, 0x1E);

// ---- dark surface ladder ----------------------------------------------------

pub const SURFACE: Color32 = Color32::from_rgb(0x16, 0x17, 0x1B);
pub const SURFACE_DIM: Color32 = Color32::from_rgb(0x10, 0x11, 0x14);
pub const SURFACE_CONTAINER_LOWEST: Color32 = Color32::from_rgb(0x0C, 0x0D, 0x10);
pub const SURFACE_CONTAINER_LOW: Color32 = Color32::from_rgb(0x1B, 0x1C, 0x21);
pub const SURFACE_CONTAINER: Color32 = Color32::from_rgb(0x20, 0x21, 0x27);
pub const SURFACE_CONTAINER_HIGH: Color32 = Color32::from_rgb(0x2A, 0x2C, 0x33);

pub const ON_SURFACE: Color32 = Color32::from_rgb(0xF3, 0xF4, 0xF6);
pub const ON_SURFACE_VARIANT: Color32 = Color32::from_rgb(0xA2, 0xA7, 0xB0);
pub const OUTLINE: Color32 = Color32::from_rgb(0x7D, 0x83, 0x8E);
pub const OUTLINE_VARIANT: Color32 = Color32::from_rgb(0x2B, 0x2D, 0x34);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x23, 0x25, 0x2B);

pub const FIELD_BG: Color32 = Color32::from_rgb(0x1D, 0x1F, 0x24);
pub const FIELD_HOVER: Color32 = Color32::from_rgb(0x24, 0x26, 0x2C);
pub const FILL_SUBTLE: Color32 = Color32::from_rgb(0x23, 0x25, 0x2B);
pub const FILL_NORMAL: Color32 = Color32::from_rgb(0x2F, 0x32, 0x3A);

// ---- shape tokens -----------------------------------------------------------

pub const SHAPE_S: u8 = 6;
pub const SHAPE_M: u8 = 8;
pub const SHAPE_XL: u8 = 12;

/// Below this inspector width, parameter captions stack above their controls.
pub const COMPACT_INSPECTOR_WIDTH: f32 = 360.0;

/// Rows of workstation chrome.
pub const MENU_HEIGHT: f32 = 34.0;
pub const SHELF_TABS_HEIGHT: f32 = 34.0;
pub const SHELF_HEIGHT: f32 = 58.0;
pub const TOOLBAR_HEIGHT: f32 = 36.0;
pub const STATUS_HEIGHT: f32 = 28.0;
pub const TIMELINE_HEIGHT: f32 = 108.0;

// ---- type scale -------------------------------------------------------------

const MEDIUM_FAMILY: &str = "pretendard-medium";
const SEMIBOLD_FAMILY: &str = "pretendard-semibold";
const BOLD_FAMILY: &str = "pretendard-bold";
const READOUT_FAMILY: &str = "pretendard-readout";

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

/// Wanted keeps numerals in Pretendard; this face is the tabular readout role.
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(READOUT_FAMILY.into()))
}

pub fn headline_small() -> FontId {
    semibold(17.0)
}

pub fn title_medium() -> FontId {
    semibold(13.5)
}

pub fn title_small() -> FontId {
    semibold(12.0)
}

pub fn body_medium() -> FontId {
    regular(12.0)
}

pub fn body_small() -> FontId {
    regular(11.0)
}

pub fn label_large() -> FontId {
    medium(12.0)
}

pub fn label_medium() -> FontId {
    medium(11.0)
}

pub fn label_small() -> FontId {
    medium(10.0)
}

/// Small secondary readout used in chrome, not body copy.
pub fn micro() -> FontId {
    medium(9.5)
}

pub fn readout() -> FontId {
    medium(10.0)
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

/// Applies the Wanted dark palette, Pretendard type scale and spacing.
pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);

    // egui keeps separate light and dark styles and follows the operating
    // system by default. Applying the dark visuals only to the *current* theme
    // meant every popup menu used the light theme's white window fill while the
    // labels kept Stream's near-white text, so dropdowns rendered white on
    // white. Pin the app to the dark theme and install the same visuals for
    // both slots so a Windows theme change cannot wash the menus out either.
    ctx.set_theme(egui::ThemePreference::Dark);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = SURFACE;
    visuals.window_fill = SURFACE_CONTAINER;
    visuals.extreme_bg_color = SURFACE_CONTAINER_LOWEST;
    visuals.faint_bg_color = SURFACE_CONTAINER_LOW;
    visuals.override_text_color = Some(ON_SURFACE);
    visuals.error_fg_color = ERROR;
    visuals.warn_fg_color = TERTIARY;
    visuals.hyperlink_color = PRIMARY;
    visuals.window_corner_radius = CornerRadius::same(SHAPE_XL);
    visuals.menu_corner_radius = CornerRadius::same(SHAPE_XL);
    visuals.window_shadow = elevation3();
    visuals.popup_shadow = elevation2();
    visuals.window_stroke = Stroke::new(1.0, OUTLINE_VARIANT);
    visuals.selection.bg_fill = PRIMARY.gamma_multiply(0.28);
    visuals.selection.stroke = Stroke::new(1.0, PRIMARY);
    visuals.slider_trailing_fill = true;

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
    widgets.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, OUTLINE_VARIANT);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, ON_SURFACE_VARIANT);
    widgets.noninteractive.corner_radius = CornerRadius::same(SHAPE_S);

    widgets.inactive.bg_fill = FIELD_BG;
    widgets.inactive.weak_bg_fill = FIELD_BG;
    widgets.inactive.bg_stroke = Stroke::new(1.0, OUTLINE_VARIANT);
    widgets.inactive.fg_stroke = Stroke::new(1.0, ON_SURFACE);
    widgets.inactive.corner_radius = CornerRadius::same(SHAPE_S);

    widgets.hovered.bg_fill = FIELD_HOVER;
    widgets.hovered.weak_bg_fill = FIELD_HOVER;
    widgets.hovered.bg_stroke = Stroke::new(1.0, OUTLINE);
    widgets.hovered.fg_stroke = Stroke::new(1.0, ON_SURFACE);
    widgets.hovered.corner_radius = CornerRadius::same(SHAPE_S);

    widgets.active.bg_fill = PRIMARY;
    widgets.active.weak_bg_fill = PRIMARY;
    widgets.active.bg_stroke = Stroke::NONE;
    widgets.active.fg_stroke = Stroke::new(1.0, ON_PRIMARY);
    widgets.active.corner_radius = CornerRadius::same(SHAPE_S);

    widgets.open.bg_fill = FILL_NORMAL;
    widgets.open.weak_bg_fill = FILL_NORMAL;
    widgets.open.bg_stroke = Stroke::new(1.0, OUTLINE_VARIANT);
    widgets.open.fg_stroke = Stroke::new(1.0, ON_SURFACE);
    widgets.open.corner_radius = CornerRadius::same(SHAPE_S);

    ctx.set_visuals_of(egui::Theme::Dark, visuals.clone());
    ctx.set_visuals_of(egui::Theme::Light, visuals);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(6.0, 6.0);
        style.spacing.button_padding = egui::vec2(9.0, 4.0);
        style.spacing.interact_size = egui::vec2(30.0, 26.0);
        style.spacing.combo_width = 150.0;
        style.spacing.slider_width = 150.0;
        style.spacing.indent = 16.0;
        style.spacing.menu_margin = Margin::same(8);
        style
            .text_styles
            .insert(egui::TextStyle::Body, body_medium());
        style
            .text_styles
            .insert(egui::TextStyle::Button, label_large());
        style
            .text_styles
            .insert(egui::TextStyle::Small, body_small());
        style
            .text_styles
            .insert(egui::TextStyle::Heading, headline_small());
        style
            .text_styles
            .insert(egui::TextStyle::Monospace, mono(11.0));
    });
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut insert = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(
            name.to_owned(),
            std::sync::Arc::new(egui::FontData::from_static(bytes)),
        );
    };
    insert("pretendard", crate::text::FONT_REGULAR);
    insert("pretendard-medium-font", crate::text::FONT_MEDIUM);
    insert("pretendard-semibold-font", crate::text::FONT_SEMIBOLD);
    insert("pretendard-bold-font", crate::text::FONT_BOLD);

    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "pretendard".to_owned());

    fonts.families.insert(
        FontFamily::Name(MEDIUM_FAMILY.into()),
        vec!["pretendard-medium-font".to_owned(), "pretendard".to_owned()],
    );
    fonts.families.insert(
        FontFamily::Name(SEMIBOLD_FAMILY.into()),
        vec![
            "pretendard-semibold-font".to_owned(),
            "pretendard".to_owned(),
        ],
    );
    fonts.families.insert(
        FontFamily::Name(BOLD_FAMILY.into()),
        vec!["pretendard-bold-font".to_owned(), "pretendard".to_owned()],
    );
    fonts.families.insert(
        FontFamily::Name(READOUT_FAMILY.into()),
        vec!["pretendard-medium-font".to_owned(), "pretendard".to_owned()],
    );
    if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
        family.insert(0, "pretendard-medium-font".to_owned());
    }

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
        .layout_no_wrap(text.to_owned(), label_large(), ON_SURFACE);
    let size = egui::vec2((galley.size().x + 24.0).max(58.0), 28.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();

    let (fill, content, stroke) = match kind {
        ButtonKind::Filled => (
            if pressed {
                PRIMARY_PRESSED
            } else if hovered {
                PRIMARY_HOVER
            } else {
                PRIMARY
            },
            ON_PRIMARY,
            Stroke::NONE,
        ),
        ButtonKind::Outlined => (
            state_fill(
                if hovered {
                    FIELD_HOVER
                } else {
                    Color32::TRANSPARENT
                },
                ON_SURFACE,
                hovered,
                pressed,
            ),
            ON_SURFACE,
            Stroke::new(1.0, if hovered { OUTLINE } else { OUTLINE_VARIANT }),
        ),
        ButtonKind::Text => (
            if pressed {
                FILL_NORMAL
            } else if hovered {
                FILL_SUBTLE
            } else {
                Color32::TRANSPARENT
            },
            PRIMARY,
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

/// Wanted toggle: a 34 x 18 track with a 14 px thumb.
pub fn switch(ui: &mut egui::Ui, value: &mut bool, label: &str) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
    let mut changed = false;
    if response.clicked() {
        *value = !*value;
        changed = true;
    }

    let track = egui::Rect::from_min_size(
        egui::pos2(rect.right() - 34.0, rect.center().y - 9.0),
        egui::vec2(34.0, 18.0),
    );
    let t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("switch_anim"), *value, 0.14);
    let painter = ui.painter().clone();
    painter.rect(
        track,
        CornerRadius::same(9),
        mix(FIELD_BG, PRIMARY, t),
        Stroke::new(
            1.0,
            if response.hovered() && t < 0.5 {
                OUTLINE
            } else {
                Color32::TRANSPARENT
            },
        ),
        egui::StrokeKind::Inside,
    );
    painter.circle_filled(
        egui::pos2(
            track.left() + 9.0 + (track.width() - 18.0) * t,
            track.center().y,
        ),
        6.0,
        mix(ON_SURFACE_VARIANT, ON_PRIMARY, t),
    );

    if !label.is_empty() {
        painter.text(
            egui::pos2(rect.left(), rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            body_small(),
            if response.hovered() {
                ON_SURFACE
            } else {
                ON_SURFACE_VARIANT
            },
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
    changed
}

/// Wanted selectable chip with a 6 px radius.
pub fn chip(ui: &mut egui::Ui, text: &str, selected: bool) -> bool {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        label_medium(),
        if selected {
            ON_PRIMARY_CONTAINER
        } else {
            ON_SURFACE_VARIANT
        },
    );
    let size = egui::vec2((galley.size().x + 20.0).max(44.0), 24.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();

    let (fill, content, stroke) = if selected {
        (
            PRIMARY_CONTAINER,
            ON_PRIMARY_CONTAINER,
            Stroke::new(1.0, PRIMARY.gamma_multiply(0.55)),
        )
    } else {
        (
            state_fill(Color32::TRANSPARENT, ON_SURFACE, hovered, pressed),
            if hovered {
                ON_SURFACE
            } else {
                ON_SURFACE_VARIANT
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

/// Segmented control: a field container with quiet Wanted pill cells.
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
                .layout_no_wrap((*label).to_owned(), font.clone(), ON_SURFACE)
                .size()
                .x
                + 20.0
        })
        .collect();
    let total = widths.iter().sum::<f32>() + options.len().saturating_sub(1) as f32 + 4.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(total, 26.0), egui::Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(SHAPE_S + 1),
        FIELD_BG,
        Stroke::new(1.0, OUTLINE_VARIANT),
        egui::StrokeKind::Inside,
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink(2.0))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 1.0;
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
            ON_SURFACE
        } else {
            ON_SURFACE_VARIANT
        },
    );
    let size = egui::vec2(width, 22.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = response.hovered();
    let fill = if selected {
        SURFACE_CONTAINER_HIGH
    } else if hovered {
        FILL_SUBTLE
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(SHAPE_S), fill);
    }
    ui.painter().galley(
        rect.center() - galley.size() * 0.5,
        galley,
        if selected {
            ON_SURFACE
        } else {
            ON_SURFACE_VARIANT
        },
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Heavier field for the inspected node's name.
pub fn name_field(ui: &mut egui::Ui, text: &mut String, hint: &str) -> egui::Response {
    egui::Frame::new()
        .fill(FIELD_BG)
        .stroke(Stroke::new(1.0, OUTLINE_VARIANT))
        .corner_radius(CornerRadius::same(SHAPE_S))
        .inner_margin(Margin::symmetric(10, 5))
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

/// Compact Wanted text field.
pub fn text_field(ui: &mut egui::Ui, text: &mut String, hint: &str) -> egui::Response {
    egui::Frame::new()
        .fill(FIELD_BG)
        .stroke(Stroke::new(1.0, OUTLINE_VARIANT))
        .corner_radius(CornerRadius::same(SHAPE_S))
        .inner_margin(Margin::symmetric(9, 5))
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

/// A compact numeric field with a real border and a tabular readout.
pub fn number_field(ui: &mut egui::Ui, value: &mut f32, speed: f32) -> bool {
    let width = 66.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 25.0), egui::Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(SHAPE_S),
        FIELD_BG,
        Stroke::new(1.0, OUTLINE_VARIANT),
        egui::StrokeKind::Inside,
    );
    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(7.0, 2.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    inner.style_mut().override_font_id = Some(mono(10.5));
    inner.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    inner.visuals_mut().widgets.hovered.weak_bg_fill = Color32::TRANSPARENT;
    inner.visuals_mut().widgets.active.weak_bg_fill = Color32::TRANSPARENT;
    inner.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
    inner.visuals_mut().widgets.hovered.bg_stroke = Stroke::NONE;
    inner
        .add_sized(
            [width - 14.0, 19.0],
            egui::DragValue::new(value)
                .speed(speed)
                .fixed_decimals(2)
                .min_decimals(1),
        )
        .changed()
}

/// Section label in Wanted's quiet caption style.
pub fn overline(ui: &mut egui::Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(text)
            .font(label_small())
            .color(ON_SURFACE_VARIANT),
    );
    ui.add_space(2.0);
}

pub fn divider(ui: &mut egui::Ui) {
    ui.add_space(5.0);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(0), BORDER_SUBTLE);
    ui.add_space(5.0);
}

/// Raised menu surface at Wanted's 12 px menu radius.
pub fn menu_surface<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(SURFACE_CONTAINER)
        .stroke(Stroke::new(1.0, OUTLINE_VARIANT))
        .corner_radius(CornerRadius::same(SHAPE_XL))
        .inner_margin(Margin::same(6))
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
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 30.0), egui::Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(SHAPE_S), FILL_SUBTLE);
    }
    let mut left = rect.left() + 9.0;
    if let Some(icon) = icon {
        crate::icons::paint(
            ui.painter(),
            Rect::from_center_size(egui::pos2(left + 7.0, rect.center().y), Vec2::splat(15.0)),
            icon,
            if response.hovered() {
                ON_SURFACE
            } else {
                ON_SURFACE_VARIANT
            },
        );
        left += 22.0;
    }
    ui.painter().text(
        egui::pos2(left, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        body_small(),
        ON_SURFACE,
    );
    if !shortcut.is_empty() {
        ui.painter().text(
            egui::pos2(rect.right() - 9.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            shortcut,
            micro(),
            ON_SURFACE_VARIANT,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Wanted menu row: 30 px, 6 px hover layer, 11 px label.
pub fn menu_item(ui: &mut egui::Ui, text: &str) -> bool {
    menu_row(ui, None, text, "")
}

/// A compact menu row with a shortcut on the trailing edge.
pub fn menu_item_shortcut(ui: &mut egui::Ui, text: &str, shortcut: &str) -> bool {
    menu_row(ui, None, text, shortcut)
}

/// A Wanted slider with a 4 px rail and a round thumb. The numeric readout
/// trails the rail; animated channels use the warning accent.
pub fn value_slider_sized(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
    animated: bool,
) -> bool {
    let mut changed = false;
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, 26.0), egui::Sense::click_and_drag());
    let painter = ui.painter().clone();
    if response.hovered() || response.dragged() {
        painter.rect_filled(
            rect.expand2(Vec2::new(2.0, 0.0)),
            CornerRadius::same(SHAPE_S),
            FILL_SUBTLE.gamma_multiply(0.55),
        );
    }

    let readout_width = 44.0;
    let rail = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 2.0, rect.center().y - 2.0),
        egui::pos2(rect.right() - readout_width, rect.center().y + 2.0),
    );
    let accent = if animated { TERTIARY } else { PRIMARY };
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
    painter.rect_filled(track, CornerRadius::same(2), FILL_NORMAL);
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
        painter.circle_filled(center, 7.5, accent.gamma_multiply(0.22));
    }
    painter.circle_filled(center, 5.5, ON_SURFACE);

    painter.text(
        egui::pos2(rect.right(), rect.center().y),
        egui::Align2::RIGHT_CENTER,
        format!("{value:.2}"),
        mono(10.0),
        if animated {
            TERTIARY
        } else {
            ON_SURFACE_VARIANT
        },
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
    let size = if filled { 30.0 } else { 26.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let painter = ui.painter().clone();

    if filled {
        let fill = if pressed {
            PRIMARY_PRESSED
        } else if hovered {
            PRIMARY_HOVER
        } else {
            PRIMARY
        };
        painter.rect_filled(rect, CornerRadius::same(SHAPE_S), fill);
    } else {
        let fill = if pressed {
            FILL_NORMAL
        } else if hovered {
            FILL_SUBTLE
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
            ON_PRIMARY
        } else if hovered {
            ON_SURFACE
        } else {
            ON_SURFACE_VARIANT
        },
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Saturated family signal used by the node library rows.
pub fn category_accent(category: crate::nodes::Category) -> Color32 {
    match category {
        crate::nodes::Category::Generator => PRIMARY,
        crate::nodes::Category::Modifier => TERTIARY,
        crate::nodes::Category::Combiner => SUCCESS,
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

    #[test]
    fn menus_are_dark_and_legible_whatever_the_os_theme() {
        let ctx = egui::Context::default();
        super::apply(&ctx);

        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let style = ctx.style_of(theme);
            assert!(style.visuals.dark_mode, "{theme:?} must stay dark");
            assert_eq!(
                style.visuals.window_fill,
                super::SURFACE_CONTAINER,
                "popup menus must use the dark container surface"
            );
            let background = luminance(style.visuals.window_fill);
            let text = luminance(super::ON_SURFACE);
            let contrast = (text.max(background) + 0.05) / (text.min(background) + 0.05);
            assert!(
                contrast >= 7.0,
                "menu text contrast is only {contrast:.1}:1 on {theme:?}"
            );
            assert_eq!(style.visuals.override_text_color, Some(super::ON_SURFACE));
        }
    }
}
