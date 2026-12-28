//! Design tokens: the single source of every colour, size and duration.

use egui::Color32;

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

/// Semantic colours. Components read roles, never raw hex values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Window background, behind panels.
    pub canvas: Color32,
    /// Panel background.
    pub surface: Color32,
    /// Controls that sit on a panel (buttons).
    pub control: Color32,
    pub control_hover: Color32,
    pub control_active: Color32,
    /// Recessed wells: inputs, slider tracks, viewports.
    pub well: Color32,
    /// Menus and tooltips.
    pub overlay: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub text_faint: Color32,
    /// Filled accent (primary button, toggle on, slider fill).
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_active: Color32,
    /// Text and icons on top of `accent`.
    pub on_accent: Color32,
    /// Quiet accent wash for selected rows and text selection.
    pub accent_soft: Color32,
    /// Accent that stays legible as text or a thin line on `surface`.
    pub accent_text: Color32,
    pub danger: Color32,
    pub danger_hover: Color32,
    pub danger_active: Color32,
    pub on_danger: Color32,
}

/// An application identity. Neutrals are shared and untinted, as in Adobe's
/// tools, so an app is told apart by its accent alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accent {
    pub name: &'static str,
    /// Filled controls. White text must reach 4.5:1 on it.
    pub fill: u32,
    /// Accent used as text or a thin line on dark surfaces. Must reach 4.5:1
    /// on every dark surface, and 3:1 on the hovered control fill.
    pub on_dark: u32,
}

pub const CORE: Accent = Accent {
    name: "Core",
    fill: 0x1473E6,
    on_dark: 0x94C8FF,
};
pub const GROVE: Accent = Accent {
    name: "Grove",
    fill: 0x12805C,
    on_dark: 0x7CDDB4,
};
pub const STREAM: Accent = Accent {
    name: "Stream",
    fill: 0x5C5CE0,
    on_dark: 0xC0C0FF,
};
pub const MUSLIN: Accent = Accent {
    name: "Muslin",
    fill: 0xB8307A,
    on_dark: 0xFFB0D4,
};

/// Linear blend in sRGB space. `t` = 0 gives `a`, 1 gives `b`.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// WCAG 2 relative contrast ratio between two opaque colours.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    fn lum(c: Color32) -> f32 {
        let f = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

impl Palette {
    pub fn new(accent: Accent, mode: Mode) -> Self {
        let white = Color32::WHITE;
        let black = Color32::BLACK;
        let a = rgb(accent.fill);
        let accent_hover = mix(a, black, 0.12);
        let accent_active = mix(a, black, 0.24);
        match mode {
            Mode::Dark => Self {
                canvas: rgb(0x1D1D1D),
                surface: rgb(0x323232),
                control: rgb(0x505050),
                control_hover: rgb(0x5C5C5C),
                control_active: rgb(0x2A2A2A),
                well: rgb(0x262626),
                overlay: rgb(0x2C2C2C),
                border: rgb(0x454545),
                // Control outlines carry 3:1 against every panel surface
                // (was 0x6E6E6E, 2.5:1 on surface).
                border_strong: rgb(0x808080),
                text: rgb(0xEFEFEF),
                text_muted: rgb(0xC4C4C4),
                // Placeholder and quiet labels stay at WCAG AA body contrast
                // on panels, wells and overlays (was 0x8A8A8A, 3.7:1).
                text_faint: rgb(0x9C9C9C),
                accent: a,
                accent_hover,
                accent_active,
                on_accent: white,
                accent_soft: mix(rgb(0x323232), a, 0.28),
                accent_text: rgb(accent.on_dark),
                danger: rgb(0xD7373F),
                danger_hover: rgb(0xC9252D),
                danger_active: rgb(0xBB121A),
                on_danger: white,
            },
            Mode::Light => Self {
                canvas: rgb(0xE1E1E1),
                surface: rgb(0xF5F5F5),
                control: rgb(0xFFFFFF),
                control_hover: rgb(0xEAEAEA),
                control_active: rgb(0xDDDDDD),
                well: rgb(0xFFFFFF),
                overlay: rgb(0xFFFFFF),
                border: rgb(0xD5D5D5),
                // Control outlines carry 3:1 against every panel surface
                // (was 0x8E8E8E, 2.5:1 on the canvas).
                border_strong: rgb(0x7A7A7A),
                text: rgb(0x222222),
                text_muted: rgb(0x505050),
                // Placeholder and quiet labels at WCAG AA body contrast
                // (was 0x8E8E8E, 3.0:1 on surface).
                text_faint: rgb(0x6E6E6E),
                accent: a,
                accent_hover,
                accent_active,
                on_accent: white,
                accent_soft: mix(rgb(0xF5F5F5), a, 0.14),
                accent_text: mix(a, black, 0.18),
                // Deep enough for error text on light panels and for white
                // text on the filled danger button (was 0xD7373F, 4.3:1).
                danger: rgb(0xC9252D),
                danger_hover: rgb(0xB81F27),
                danger_active: rgb(0xA81A22),
                on_danger: white,
            },
        }
    }

    /// Error text and icons that sit on a panel surface. On dark surfaces the
    /// danger fill is lifted until it reaches AA body contrast.
    pub fn danger_text(&self) -> Color32 {
        if self.surface.r() < 128 {
            mix(self.danger, Color32::WHITE, 0.45)
        } else {
            self.danger
        }
    }
}

/// The typography system. Pick a role, not a size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextRole {
    /// Empty states and dialog titles.
    Heading,
    /// Panel and section titles.
    Title,
    /// Interface text and values.
    Body,
    /// Labels on buttons and tabs.
    Label,
    /// Help text, metadata, status.
    Detail,
    /// Numbers, paths, shortcuts.
    Code,
}

impl TextRole {
    pub const ALL: [TextRole; 6] = [
        TextRole::Heading,
        TextRole::Title,
        TextRole::Body,
        TextRole::Label,
        TextRole::Detail,
        TextRole::Code,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Comfortable,
    Compact,
    Dense,
}

impl Density {
    pub const ALL: [Density; 3] = [Density::Comfortable, Density::Compact, Density::Dense];
    pub fn label(self) -> &'static str {
        match self {
            Density::Comfortable => "Comfortable",
            Density::Compact => "Compact",
            Density::Dense => "Dense",
        }
    }
}

/// Every dimension that depends on density, in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// Height of buttons, inputs, dropdowns.
    pub control: f32,
    /// Horizontal padding inside a control.
    pub pad: f32,
    /// Gap between related controls and between rows.
    pub gap: f32,
    /// Padding around panel content and between groups.
    pub panel_pad: f32,
    pub icon: f32,
    pub font: f32,
    pub font_small: f32,
    pub tab: f32,
    pub section: f32,
    /// Width of the label column in property rows.
    pub label_col: f32,
    /// Toggle track size.
    pub toggle_w: f32,
    pub toggle_h: f32,
    pub thumb: f32,
}

impl Metrics {
    pub const fn new(d: Density) -> Self {
        match d {
            Density::Comfortable => Self {
                control: 28.0,
                pad: 10.0,
                gap: 6.0,
                panel_pad: 10.0,
                icon: 14.0,
                font: 13.5,
                font_small: 12.0,
                tab: 31.0,
                section: 29.0,
                label_col: 104.0,
                toggle_w: 28.0,
                toggle_h: 15.0,
                thumb: 13.0,
            },
            Density::Compact => Self {
                control: 22.0,
                pad: 8.0,
                gap: 4.0,
                panel_pad: 7.0,
                icon: 13.0,
                font: 12.5,
                font_small: 11.5,
                tab: 25.0,
                section: 23.0,
                label_col: 92.0,
                toggle_w: 24.0,
                toggle_h: 13.0,
                thumb: 11.0,
            },
            Density::Dense => Self {
                control: 19.0,
                pad: 6.0,
                gap: 2.0,
                panel_pad: 4.0,
                icon: 12.0,
                font: 12.0,
                font_small: 11.0,
                tab: 21.0,
                section: 20.0,
                label_col: 82.0,
                toggle_w: 20.0,
                toggle_h: 11.0,
                thumb: 9.0,
            },
        }
    }
}

/// Corner radii.
pub mod radius {
    pub const CONTROL: u8 = 4;
    pub const OVERLAY: u8 = 4;
}

/// Motion durations in seconds. Set `Theme::reduced_motion` to zero them.
pub mod motion {
    pub const FAST: f32 = 0.08;
    pub const BASE: f32 = 0.14;
}
