//! Ember DS v1.0.0 — Rust/egui token bindings matching tokens.json 1:1.
use egui::{Color32, CornerRadius, Margin, Stroke, Vec2};

#[derive(Clone, Copy, Debug)]
pub struct EmberPalette {
    pub bg_canvas: Color32,
    pub bg_surface: Color32,
    pub bg_raised: Color32,
    pub bg_overlay: Color32,
    pub bg_sunken: Color32,
    pub bg_hover: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub text_disabled: Color32,
    pub accent_default: Color32,
    pub accent_text: Color32,
    pub accent_faint: Color32,
    pub status_up_text: Color32,
    pub status_up_faint: Color32,
    pub status_down_text: Color32,
    pub status_down_faint: Color32,
    pub status_warning_text: Color32,
    pub status_warning_faint: Color32,
    pub status_info_text: Color32,
    pub status_info_faint: Color32,
    pub focus: Color32,
    pub selection: Color32,
    pub pressed: Color32,
}

pub const DARK: EmberPalette = EmberPalette {
    bg_canvas: Color32::from_rgb(0x11, 0x12, 0x14),
    bg_surface: Color32::from_rgb(0x17, 0x19, 0x1c),
    bg_raised: Color32::from_rgb(0x1d, 0x20, 0x24),
    bg_overlay: Color32::from_rgb(0x24, 0x27, 0x2c),
    bg_sunken: Color32::from_rgb(0x0c, 0x0d, 0x0f),
    bg_hover: Color32::from_rgb(0x2b, 0x2f, 0x35),
    border_subtle: Color32::from_rgb(0x2a, 0x2e, 0x34),
    border_strong: Color32::from_rgb(0x40, 0x46, 0x4f),
    text_primary: Color32::from_rgb(0xf2, 0xf3, 0xf5),
    text_secondary: Color32::from_rgb(0xc5, 0xc9, 0xcf),
    text_muted: Color32::from_rgb(0xaa, 0xb0, 0xb8),
    text_disabled: Color32::from_rgb(0x96, 0x9d, 0xa7),
    accent_default: Color32::from_rgb(0xe2, 0xe5, 0xea),
    accent_text: Color32::from_rgb(0x11, 0x12, 0x14),
    accent_faint: Color32::from_rgb(0x26, 0x29, 0x2f),
    status_up_text: Color32::from_rgb(0x8d, 0xd8, 0xa9),
    status_up_faint: Color32::from_rgb(0x17, 0x33, 0x26),
    status_down_text: Color32::from_rgb(0xf3, 0xa0, 0xa5),
    status_down_faint: Color32::from_rgb(0x3a, 0x20, 0x25),
    status_warning_text: Color32::from_rgb(0xeb, 0xc7, 0x88),
    status_warning_faint: Color32::from_rgb(0x38, 0x2d, 0x1b),
    status_info_text: Color32::from_rgb(0x9d, 0xbe, 0xeb),
    status_info_faint: Color32::from_rgb(0x1c, 0x2b, 0x3d),
    focus: Color32::from_rgb(0xf2, 0xf3, 0xf5),
    selection: Color32::from_rgb(0x30, 0x34, 0x3c),
    pressed: Color32::from_rgb(0x34, 0x39, 0x41),
};

pub const LIGHT: EmberPalette = EmberPalette {
    bg_canvas: Color32::from_rgb(0xf4, 0xf3, 0xf0),
    bg_surface: Color32::from_rgb(0xff, 0xff, 0xff),
    bg_raised: Color32::from_rgb(0xfa, 0xf9, 0xf7),
    bg_overlay: Color32::from_rgb(0xff, 0xff, 0xff),
    bg_sunken: Color32::from_rgb(0xe9, 0xe8, 0xe4),
    bg_hover: Color32::from_rgb(0xef, 0xee, 0xea),
    border_subtle: Color32::from_rgb(0xdc, 0xda, 0xd4),
    border_strong: Color32::from_rgb(0xb9, 0xb7, 0xb0),
    text_primary: Color32::from_rgb(0x1b, 0x1d, 0x20),
    text_secondary: Color32::from_rgb(0x3d, 0x43, 0x4b),
    text_muted: Color32::from_rgb(0x4d, 0x55, 0x5f),
    text_disabled: Color32::from_rgb(0x5d, 0x65, 0x70),
    accent_default: Color32::from_rgb(0x1b, 0x1d, 0x20),
    accent_text: Color32::from_rgb(0xff, 0xff, 0xff),
    accent_faint: Color32::from_rgb(0xe9, 0xe8, 0xe4),
    status_up_text: Color32::from_rgb(0x14, 0x64, 0x3b),
    status_up_faint: Color32::from_rgb(0xe0, 0xf0, 0xe6),
    status_down_text: Color32::from_rgb(0xa1, 0x2d, 0x36),
    status_down_faint: Color32::from_rgb(0xf6, 0xe3, 0xe4),
    status_warning_text: Color32::from_rgb(0x75, 0x4e, 0x06),
    status_warning_faint: Color32::from_rgb(0xf5, 0xea, 0xd5),
    status_info_text: Color32::from_rgb(0x28, 0x57, 0x8f),
    status_info_faint: Color32::from_rgb(0xe1, 0xea, 0xf5),
    focus: Color32::from_rgb(0x1b, 0x1d, 0x20),
    selection: Color32::from_rgb(0xdf, 0xdd, 0xd7),
    pressed: Color32::from_rgb(0xdf, 0xdd, 0xd7),
};

pub mod metrics {
    pub const SPACE_1: f32 = 4.0;
    pub const SPACE_2: f32 = 8.0;
    pub const SPACE_3: f32 = 12.0;
    pub const SPACE_4: f32 = 16.0;
    pub const RADIUS_SM: u8 = 4;
    pub const RADIUS_MD: u8 = 6;
    pub const RADIUS_LG: u8 = 8;
    pub const ROW_DENSE: f32 = 22.0;
    pub const ROW_COMFORTABLE: f32 = 28.0;
    pub const CONTROL_DENSE: f32 = 22.0;
    pub const TARGET_MIN: f32 = 22.0;
    pub const PANEL_MIN: f32 = 200.0;
    pub const PANEL_MAX: f32 = 480.0;
    pub const MOTION_FAST: f32 = 0.090;
    pub const MOTION_BASE: f32 = 0.160;
    pub const MOTION_SLOW: f32 = 0.240;
}

pub fn apply_ember_style(ctx: &egui::Context, dark: bool) {
    let p = if dark { DARK } else { LIGHT };
    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    let mut style = (*ctx.style_of(theme)).clone();
    style.spacing.item_spacing = Vec2::new(metrics::SPACE_1, metrics::SPACE_1);
    style.spacing.button_padding = Vec2::new(6.0, 2.0);
    style.spacing.interact_size = Vec2::new(metrics::TARGET_MIN, metrics::TARGET_MIN);
    style.spacing.window_margin = Margin::same(metrics::SPACE_3 as i8);
    style.animation_time = metrics::MOTION_FAST;

    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = p.bg_surface;
    v.window_fill = p.bg_overlay;
    v.faint_bg_color = p.bg_raised;
    v.extreme_bg_color = p.bg_sunken;
    v.selection.bg_fill = p.selection;
    v.selection.stroke = Stroke::new(1.0, p.accent_default);
    v.window_stroke = Stroke::new(1.0, p.border_strong);
    v.window_corner_radius = CornerRadius::same(metrics::RADIUS_LG);
    v.error_fg_color = p.status_down_text;
    v.warn_fg_color = p.status_warning_text;
    v.hyperlink_color = p.accent_default;

    v.widgets.noninteractive.bg_fill = p.bg_surface;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border_subtle);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_secondary);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(metrics::RADIUS_SM);

    v.widgets.inactive.bg_fill = p.bg_raised;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border_strong);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    v.widgets.inactive.corner_radius = CornerRadius::same(metrics::RADIUS_SM);

    v.widgets.hovered.bg_fill = p.bg_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border_strong);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text_primary);
    v.widgets.hovered.corner_radius = CornerRadius::same(metrics::RADIUS_SM);

    v.widgets.active.bg_fill = p.pressed;
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.accent_default);
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.text_primary);
    v.widgets.active.corner_radius = CornerRadius::same(metrics::RADIUS_SM);

    style.visuals = v;
    ctx.set_style_of(theme, style);
}
