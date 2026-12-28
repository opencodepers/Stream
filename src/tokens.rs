//! Stream's three-tier visual tokens.
//!
//! * **Tier 1 — core scales** ([`NEUTRAL`], semantic [`Ramp`]s, [`space`],
//!   [`radius`], [`z`], [`motion`], [`Dense`] density scale). Raw values with no
//!   meaning attached. No widget reads Tier 1 directly for colour.
//! * **Tier 2 — semantic roles** ([`Semantic`]). What a colour or size means in
//!   the active mode: surface, ink, border, focus ring, status, the Full
//!   Spectrum category/data hues, elevation and density. Light and dark both
//!   meet WCAG AA for every pair, proved by the tests below.
//! * **Tier 3 — component tokens** ([`Components`]). Per-primitive geometry and
//!   state colours derived from Tier 2 and the density scale, never from raw
//!   hex values. Primitives in `ui.rs` and the kit adapters read only these.
//!
//! The definition layer is this file. A guard test scans every widget module
//! and fails if a colour literal appears there, so themes change in one place.

#![allow(dead_code)]

use egui::epaint::Shadow;
use egui::{Color32, CornerRadius};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// helpers (the only place that builds colours from numbers)
// ---------------------------------------------------------------------------

/// Opaque sRGB colour from a `0xRRGGBB` literal.
pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The same colour at an alpha (0..=255), premultiplied by egui on creation.
pub fn alpha(color: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
}

/// Darken a colour towards black by `amount` (0..=1).
pub fn shade(color: Color32, amount: f32) -> Color32 {
    mix(color, Color32::BLACK, amount)
}

/// Linear blend in sRGB space. `t` = 0 gives `a`, 1 gives `b`.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// Scene-data colour (linear 0..1 RGB) converted to an 8-bit sRGB token.
pub fn srgb(color: [f32; 3]) -> Color32 {
    let convert = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(convert(color[0]), convert(color[1]), convert(color[2]))
}

/// The identity tint for `Painter::image`: draw the texture unchanged.
pub const TINT: Color32 = Color32::WHITE;

/// WCAG 2 relative contrast ratio between two opaque colours.
pub fn contrast(a: Color32, b: Color32) -> f32 {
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
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

// ---------------------------------------------------------------------------
// Tier 1: core scales
// ---------------------------------------------------------------------------

/// The mode a token set is resolved for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Dark,
    Light,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::Dark, Mode::Light];
    pub fn label(self) -> &'static str {
        match self {
            Mode::Dark => "Dark",
            Mode::Light => "Light",
        }
    }
}

/// The two workstation densities. Dense is the default editor rhythm; the
/// comfortable scale is for dialogs, forms and the specimen's comparison row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    Dense,
    Comfortable,
}

impl Density {
    pub const ALL: [Density; 2] = [Density::Dense, Density::Comfortable];
    pub fn label(self) -> &'static str {
        match self {
            Density::Dense => "Dense",
            Density::Comfortable => "Comfortable",
        }
    }
}

/// One shared neutral scale, dark (0) to light (17). Dark-mode surfaces use the
/// low steps, light-mode surfaces the high steps; border strong is the same
/// step in both modes so outlines keep 3:1 on every surface.
pub const NEUTRAL: [Color32; 18] = [
    rgb(0x08090B), // 0
    rgb(0x0D0F12), // 1  dark canvas
    rgb(0x12151A), // 2  dark sunken
    rgb(0x171B21), // 3  dark surface
    rgb(0x1D2229), // 4  dark raised
    rgb(0x232930), // 5  dark overlay / pressed
    rgb(0x2A313A), // 6  dark hover
    rgb(0x333B46), // 7  dark border subtle
    rgb(0x46505D), // 8
    rgb(0x606C7C), // 9
    rgb(0x748192), // 10 border strong (both modes)
    rgb(0xC9CFD6), // 11
    rgb(0xD8DCE2), // 12 light border subtle
    rgb(0xE1E4E8), // 13 light pressed
    rgb(0xE8EAED), // 14 light canvas
    rgb(0xF1F2F4), // 15 light sunken / hover
    rgb(0xF8F9FA), // 16 light surface
    rgb(0xFFFFFF), // 17 light raised / overlay
];

/// A semantic hue ramp. Darkness steps are tuned for the dark theme, lightness
/// steps for the light theme. Tier 2 picks one ink, one wash and one line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    pub wash_dark: Color32,
    pub line_dark: Color32,
    pub ink_dark: Color32,
    pub ink_light: Color32,
    pub line_light: Color32,
    pub wash_light: Color32,
}

impl Ramp {
    pub fn status(self, mode: Mode) -> Status {
        match mode {
            Mode::Dark => Status {
                ink: self.ink_dark,
                wash: self.wash_dark,
                line: self.line_dark,
            },
            Mode::Light => Status {
                ink: self.ink_light,
                wash: self.wash_light,
                line: self.line_light,
            },
        }
    }
}

pub const VIOLET: Ramp = Ramp {
    wash_dark: rgb(0x25254A),
    line_dark: rgb(0x8A8AF0),
    ink_dark: rgb(0xC3C3FF),
    ink_light: rgb(0x3A3AB8),
    line_light: rgb(0x6A6ADF),
    wash_light: rgb(0xE8E8FB),
};
pub const BLUE: Ramp = Ramp {
    wash_dark: rgb(0x15253B),
    line_dark: rgb(0x3E78CC),
    ink_dark: rgb(0x93BDF7),
    ink_light: rgb(0x1F559F),
    line_light: rgb(0x2F6FC4),
    wash_light: rgb(0xE0ECFA),
};
pub const CYAN: Ramp = Ramp {
    wash_dark: rgb(0x0F2930),
    line_dark: rgb(0x2A93A8),
    ink_dark: rgb(0x7ED6E6),
    ink_light: rgb(0x0C5F70),
    line_light: rgb(0x1B8A9E),
    wash_light: rgb(0xDDF3F7),
};
pub const GREEN: Ramp = Ramp {
    wash_dark: rgb(0x122A1F),
    line_dark: rgb(0x2E8A57),
    ink_dark: rgb(0x6FD39A),
    ink_light: rgb(0x11603A),
    line_light: rgb(0x2E8B57),
    wash_light: rgb(0xDEF3E7),
};
pub const AMBER: Ramp = Ramp {
    wash_dark: rgb(0x2E2413),
    line_dark: rgb(0xA9791F),
    ink_dark: rgb(0xF0C26B),
    ink_light: rgb(0x7A4D05),
    line_light: rgb(0xB7791F),
    wash_light: rgb(0xF8EBD2),
};
pub const ORANGE: Ramp = Ramp {
    wash_dark: rgb(0x33200F),
    line_dark: rgb(0xC2712C),
    ink_dark: rgb(0xF6A96F),
    ink_light: rgb(0x8A3F0B),
    line_light: rgb(0xC86A1F),
    wash_light: rgb(0xFBE8D8),
};
pub const ROSE: Ramp = Ramp {
    wash_dark: rgb(0x341922),
    line_dark: rgb(0xC74A68),
    ink_dark: rgb(0xF59BB0),
    ink_light: rgb(0xA02548),
    line_light: rgb(0xC53B60),
    wash_light: rgb(0xFBE2E9),
};
pub const MAGENTA: Ramp = Ramp {
    wash_dark: rgb(0x2A1B38),
    line_dark: rgb(0x9A5BC8),
    ink_dark: rgb(0xDCA9F5),
    ink_light: rgb(0x6E2A9A),
    line_light: rgb(0x8E4BC0),
    wash_light: rgb(0xF2E6FA),
};
pub const RED: Ramp = Ramp {
    wash_dark: rgb(0x351A1E),
    line_dark: rgb(0xD24A54),
    ink_dark: rgb(0xFF9AA2),
    ink_light: rgb(0xA6222D),
    line_light: rgb(0xC5303A),
    wash_light: rgb(0xFBE3E4),
};

/// Status ramps reuse the spectrum hues; danger has its own red ramp.
pub const SUCCESS: Ramp = GREEN;
pub const WARNING: Ramp = AMBER;
pub const DANGER: Ramp = RED;
pub const INFO: Ramp = BLUE;

/// The Full Spectrum: eight categorical/data hues. Colour here encodes a
/// category (node family, socket type, job state) or data series, never decor.
pub const SPECTRUM_RAMPS: [Ramp; 8] = [VIOLET, BLUE, CYAN, GREEN, AMBER, ORANGE, ROSE, MAGENTA];
pub const SPECTRUM_NAMES: [&str; 8] = [
    "Violet", "Blue", "Cyan", "Green", "Amber", "Orange", "Rose", "Magenta",
];

/// The single accent fill. White text on it is at least 4.5:1 in both modes.
pub const ACCENT_FILL: Color32 = rgb(0x5C5CE0);

/// Colour-picker presets: the eight Full Spectrum hues at mid lightness, plus
/// white, mid grey, near-black and the accent hue. These are data colours
/// (0..1 sRGB), drawn through `tokens::srgb`; they are not UI chrome.
pub const PICKER_SWATCHES: [[f32; 3]; 12] = [
    [0.42, 0.38, 0.90],
    [0.24, 0.52, 0.92],
    [0.15, 0.68, 0.80],
    [0.22, 0.68, 0.42],
    [0.90, 0.66, 0.20],
    [0.92, 0.50, 0.20],
    [0.90, 0.38, 0.52],
    [0.76, 0.38, 0.88],
    [1.0, 1.0, 1.0],
    [0.5, 0.5, 0.5],
    [0.05, 0.05, 0.06],
    [0.36, 0.36, 0.88],
];

/// Filled destructive red for the kit's destructive button; white on it
/// reaches 4.5:1 in both modes.
pub const DANGER_FILL: Color32 = rgb(0xC9353F);

/// Spacing scale on a 2/4 px rhythm. `space::step(4)` is 8 px.
pub mod space {
    pub const S0: f32 = 0.0;
    pub const S1: f32 = 2.0;
    pub const S2: f32 = 4.0;
    pub const S3: f32 = 6.0;
    pub const S4: f32 = 8.0;
    pub const S5: f32 = 12.0;
    pub const S6: f32 = 16.0;
    pub const S7: f32 = 20.0;
    pub const S8: f32 = 24.0;
    pub const S9: f32 = 32.0;
    pub const SCALE: [f32; 10] = [S0, S1, S2, S3, S4, S5, S6, S7, S8, S9];
}

/// Corner radii. Controls are 4, overlays 6, dialogs and drawers 8.
pub mod radius {
    pub const XS: u8 = 2;
    pub const SM: u8 = 4;
    pub const MD: u8 = 6;
    pub const LG: u8 = 8;
    pub const FULL: u8 = 255;
    pub const SCALE: [u8; 4] = [XS, SM, MD, LG];

    pub fn corner(step: u8) -> egui::CornerRadius {
        egui::CornerRadius::same(step)
    }
}

/// Z layers, bottom to top. Overlays of a higher layer draw above lower ones.
pub mod z {
    pub const BASE: u16 = 0;
    pub const DOCK: u16 = 10;
    pub const STICKY: u16 = 20;
    pub const DRAWER: u16 = 30;
    pub const FLYOUT: u16 = 40;
    pub const DIALOG: u16 = 50;
    pub const TOAST: u16 = 60;
    pub const TOOLTIP: u16 = 70;

    pub fn order(_layer: u16) -> egui::Order {
        egui::Order::Middle
    }
    pub const ALL: [(&str, u16); 8] = [
        ("Base", BASE),
        ("Dock", DOCK),
        ("Sticky", STICKY),
        ("Drawer", DRAWER),
        ("Flyout", FLYOUT),
        ("Dialog", DIALOG),
        ("Toast", TOAST),
        ("Tooltip", TOOLTIP),
    ];
}

/// Motion durations (seconds) and curves. Widgets that animate use `fast` for
/// hover/press and `base` for state changes; the kit's `reduced_motion` flag
/// snaps both to zero.
pub mod motion {
    /// Hover, pressed, focus, switch thumb.
    pub const FAST: f32 = 0.08;
    /// Popup entry, value update, toggle.
    pub const BASE: f32 = 0.14;
    /// Drawer and dialog entry/exit.
    pub const SLOW: f32 = 0.24;
    /// Cubic-bezier control points: ease-out standard, ease-in exit, linear.
    pub const STANDARD: [f32; 4] = [0.2, 0.0, 0.0, 1.0];
    pub const EXIT: [f32; 4] = [0.4, 0.0, 1.0, 1.0];
    pub const LINEAR: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
}

/// Stroke widths. One hairline everywhere; two for the focus ring.
pub mod stroke {
    pub const HAIRLINE: f32 = 1.0;
    pub const FOCUS: f32 = 2.0;
    pub const EMPHASIS: f32 = 1.5;
}

/// One density step. These numbers mirror the shared kit's Compact (dense)
/// and Comfortable metrics, so Stream primitives and kit components change
/// density together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DensityScale {
    /// Height of buttons, inputs, selects, sliders.
    pub control: f32,
    /// Height of a normal control row (label + control).
    pub row: f32,
    /// Horizontal padding inside a control.
    pub pad_x: f32,
    /// Gap between related controls.
    pub gap: f32,
    /// Padding around panel content.
    pub panel_pad: f32,
    /// Square icon box.
    pub icon: f32,
    /// Height of a tab strip item.
    pub tab: f32,
    /// Height of a section header.
    pub section: f32,
    /// Width of the label column in a property grid.
    pub label_col: f32,
    pub toggle_w: f32,
    pub toggle_h: f32,
    pub thumb: f32,
    pub box_size: f32,
    pub radio_size: f32,
    pub table_row: f32,
    pub table_header: f32,
    pub menu_row: f32,
    pub slider_track: f32,
    pub slider_thumb: f32,
    pub focus_ring: f32,
    pub hairline: f32,
}

/// Dense workstation scale: 22 px controls, 24 px rows, 4 px gaps.
pub const DENSE: DensityScale = DensityScale {
    control: 22.0,
    row: 24.0,
    pad_x: 8.0,
    gap: 4.0,
    panel_pad: 7.0,
    icon: 13.0,
    tab: 25.0,
    section: 23.0,
    label_col: 92.0,
    toggle_w: 24.0,
    toggle_h: 13.0,
    thumb: 11.0,
    box_size: 14.0,
    radio_size: 14.0,
    table_row: 24.0,
    table_header: 22.0,
    menu_row: 22.0,
    slider_track: 4.0,
    slider_thumb: 12.0,
    focus_ring: 2.0,
    hairline: 1.0,
};

/// Comfortable scale: 28 px controls, 30 px rows, 6 px gaps.
pub const COMFORTABLE: DensityScale = DensityScale {
    control: 28.0,
    row: 30.0,
    pad_x: 10.0,
    gap: 6.0,
    panel_pad: 10.0,
    icon: 14.0,
    tab: 31.0,
    section: 29.0,
    label_col: 104.0,
    toggle_w: 28.0,
    toggle_h: 15.0,
    thumb: 13.0,
    box_size: 16.0,
    radio_size: 16.0,
    table_row: 30.0,
    table_header: 28.0,
    menu_row: 28.0,
    slider_track: 4.0,
    slider_thumb: 14.0,
    focus_ring: 2.0,
    hairline: 1.0,
};

impl Density {
    pub fn scale(self) -> DensityScale {
        match self {
            Density::Dense => DENSE,
            Density::Comfortable => COMFORTABLE,
        }
    }
}

// ---------------------------------------------------------------------------
// Tier 1: typography scales
// ---------------------------------------------------------------------------

/// Font families bundled with Stream. UI and controls use Source Sans 3;
/// numbers, micro-UI and data tables use Inter with tabular digits; code,
/// paths and expressions use JetBrains Mono.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeFamily {
    Sans,
    SansMedium,
    SansSemibold,
    Inter,
    InterMedium,
    InterSemibold,
    Mono,
}

/// A typography role name, used to look a role up in a `TypeScale`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeRole {
    Display,
    Title,
    Heading,
    Section,
    Overline,
    Label,
    Body,
    Caption,
    Micro,
    Data,
    DataStrong,
    Code,
}

impl TypeRole {
    pub const ALL: [TypeRole; 12] = [
        TypeRole::Display,
        TypeRole::Title,
        TypeRole::Heading,
        TypeRole::Section,
        TypeRole::Overline,
        TypeRole::Label,
        TypeRole::Body,
        TypeRole::Caption,
        TypeRole::Micro,
        TypeRole::Data,
        TypeRole::DataStrong,
        TypeRole::Code,
    ];

    pub fn name(self) -> &'static str {
        match self {
            TypeRole::Display => "display",
            TypeRole::Title => "title",
            TypeRole::Heading => "heading",
            TypeRole::Section => "section",
            TypeRole::Overline => "overline",
            TypeRole::Label => "label",
            TypeRole::Body => "body",
            TypeRole::Caption => "caption",
            TypeRole::Micro => "micro",
            TypeRole::Data => "data",
            TypeRole::DataStrong => "data strong",
            TypeRole::Code => "code",
        }
    }
}

/// One resolved type role: size, explicit line height, tracking and family.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeRoleTokens {
    /// Em size in points. Always on a half-pixel step (multiple of 0.5).
    pub size: f32,
    /// Explicit line height in points; always a whole pixel.
    pub line_height: f32,
    /// Extra letter spacing in points (overlines, micro-UI, section labels).
    pub tracking: f32,
    pub family: TypeFamily,
    pub uppercase: bool,
}

/// Tier 2 typography roles: twelve roles cover every surface. Sizes grow by
/// half a point from the dense to the comfortable step; line heights grow by
/// one to two whole pixels; families and weights never change with density.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeScale {
    pub display: TypeRoleTokens,
    pub title: TypeRoleTokens,
    pub heading: TypeRoleTokens,
    pub section: TypeRoleTokens,
    pub overline: TypeRoleTokens,
    pub label: TypeRoleTokens,
    pub body: TypeRoleTokens,
    pub caption: TypeRoleTokens,
    pub micro: TypeRoleTokens,
    pub data: TypeRoleTokens,
    pub data_strong: TypeRoleTokens,
    pub code: TypeRoleTokens,
}

impl TypeScale {
    pub fn role(&self, role: TypeRole) -> TypeRoleTokens {
        match role {
            TypeRole::Display => self.display,
            TypeRole::Title => self.title,
            TypeRole::Heading => self.heading,
            TypeRole::Section => self.section,
            TypeRole::Overline => self.overline,
            TypeRole::Label => self.label,
            TypeRole::Body => self.body,
            TypeRole::Caption => self.caption,
            TypeRole::Micro => self.micro,
            TypeRole::Data => self.data,
            TypeRole::DataStrong => self.data_strong,
            TypeRole::Code => self.code,
        }
    }

    pub fn all(&self) -> [(TypeRole, TypeRoleTokens); 12] {
        TypeRole::ALL.map(|role| (role, self.role(role)))
    }
}

const fn role(
    size: f32,
    line_height: f32,
    tracking: f32,
    family: TypeFamily,
    uppercase: bool,
) -> TypeRoleTokens {
    TypeRoleTokens {
        size,
        line_height,
        tracking,
        family,
        uppercase,
    }
}

/// Dense type scale: 12.5 px body on 18 px, Inter data on 16 px, mono 11.5.
pub const TYPE_DENSE: TypeScale = TypeScale {
    display: role(20.0, 26.0, 0.0, TypeFamily::SansSemibold, false),
    title: role(15.0, 20.0, 0.0, TypeFamily::SansSemibold, false),
    heading: role(13.0, 18.0, 0.0, TypeFamily::SansSemibold, false),
    section: role(11.0, 15.0, 0.2, TypeFamily::SansSemibold, false),
    overline: role(10.5, 14.0, 0.6, TypeFamily::InterMedium, true),
    label: role(12.5, 16.0, 0.0, TypeFamily::SansMedium, false),
    body: role(12.5, 18.0, 0.0, TypeFamily::Sans, false),
    caption: role(11.5, 15.0, 0.0, TypeFamily::Sans, false),
    micro: role(10.5, 13.0, 0.1, TypeFamily::InterMedium, false),
    data: role(12.5, 16.0, 0.0, TypeFamily::Inter, false),
    data_strong: role(12.5, 16.0, 0.0, TypeFamily::InterSemibold, false),
    code: role(11.5, 16.0, 0.0, TypeFamily::Mono, false),
};

/// Comfortable type scale: 13 px body on 19 px, Inter data on 18 px, mono 12.
pub const TYPE_COMFORTABLE: TypeScale = TypeScale {
    display: role(22.0, 28.0, 0.0, TypeFamily::SansSemibold, false),
    title: role(16.0, 22.0, 0.0, TypeFamily::SansSemibold, false),
    heading: role(14.0, 20.0, 0.0, TypeFamily::SansSemibold, false),
    section: role(12.0, 16.0, 0.2, TypeFamily::SansSemibold, false),
    overline: role(11.0, 15.0, 0.6, TypeFamily::InterMedium, true),
    label: role(13.0, 18.0, 0.0, TypeFamily::SansMedium, false),
    body: role(13.0, 19.0, 0.0, TypeFamily::Sans, false),
    caption: role(12.0, 16.0, 0.0, TypeFamily::Sans, false),
    micro: role(11.0, 14.0, 0.1, TypeFamily::InterMedium, false),
    data: role(13.0, 18.0, 0.0, TypeFamily::Inter, false),
    data_strong: role(13.0, 18.0, 0.0, TypeFamily::InterSemibold, false),
    code: role(12.0, 18.0, 0.0, TypeFamily::Mono, false),
};

/// Tier 2 typography for a density step.
pub fn type_scale(density: Density) -> TypeScale {
    match density {
        Density::Dense => TYPE_DENSE,
        Density::Comfortable => TYPE_COMFORTABLE,
    }
}

// ---------------------------------------------------------------------------
// Tier 2: semantic roles
// ---------------------------------------------------------------------------

/// A status hue resolved for a mode: text/icon ink, wash background, outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    pub ink: Color32,
    pub wash: Color32,
    pub line: Color32,
}

/// One Full Spectrum category/data hue resolved for a mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spectrum {
    pub name: &'static str,
    pub ink: Color32,
    pub wash: Color32,
    pub line: Color32,
}

/// Elevation shadows, used only for overlays (flyouts, dialogs, toasts).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Elevations {
    pub flyout: Shadow,
    pub drawer: Shadow,
    pub dialog: Shadow,
    pub toast: Shadow,
}

/// Tier 2: every colour and size means something. Widgets read these roles,
/// never raw hex values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Semantic {
    pub mode: Mode,
    pub density: Density,
    pub scale: DensityScale,

    // Surfaces, from the recessed well to the overlay above the panel.
    pub canvas: Color32,
    pub sunken: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub overlay: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub selection: Color32,

    // Ink. Primary carries data; secondary labels; muted metadata; disabled
    // stays readable; on_accent sits on the filled accent.
    pub ink: Color32,
    pub ink_secondary: Color32,
    pub ink_muted: Color32,
    pub ink_disabled: Color32,
    pub on_accent: Color32,

    // Borders and focus.
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub focus_ring: Color32,

    // Accent: focus, selection, active mode and one primary action per region.
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_pressed: Color32,
    pub accent_text: Color32,
    pub accent_wash: Color32,

    // State.
    pub success: Status,
    pub warning: Status,
    pub danger: Status,
    pub info: Status,
    pub neutral: Status,

    // Category and data.
    pub spectrum: [Spectrum; 8],

    // Overlay surfaces.
    pub scrim: Color32,
    pub elevations: Elevations,
}

impl Semantic {
    pub fn new(mode: Mode, density: Density) -> Self {
        let scale = density.scale();
        let accent = ACCENT_FILL;
        let accent_hover = shade(accent, 0.12);
        let accent_pressed = shade(accent, 0.24);
        let spectrum = std::array::from_fn(|index| {
            let ramp = SPECTRUM_RAMPS[index].status(mode);
            Spectrum {
                name: SPECTRUM_NAMES[index],
                ink: ramp.ink,
                wash: ramp.wash,
                line: ramp.line,
            }
        });
        match mode {
            Mode::Dark => {
                let ink = rgb(0xE9EDF1);
                let ink_secondary = rgb(0xBFC7D1);
                let ink_muted = rgb(0x9AA5B2);
                let border_subtle = NEUTRAL[7];
                let border_strong = NEUTRAL[10];
                let accent_text = rgb(0xC3C3FF);
                let accent_wash = rgb(0x27274A);
                Self {
                    mode,
                    density,
                    scale,
                    canvas: NEUTRAL[1],
                    sunken: NEUTRAL[2],
                    surface: NEUTRAL[3],
                    raised: NEUTRAL[4],
                    overlay: NEUTRAL[5],
                    hover: NEUTRAL[6],
                    pressed: NEUTRAL[5],
                    selection: accent_wash,
                    ink,
                    ink_secondary,
                    ink_muted,
                    ink_disabled: rgb(0x707B89),
                    on_accent: rgb(0xFFFFFF),
                    border_subtle,
                    border_strong,
                    focus_ring: accent_text,
                    accent,
                    accent_hover,
                    accent_pressed,
                    accent_text,
                    accent_wash,
                    success: SUCCESS.status(mode),
                    warning: WARNING.status(mode),
                    danger: DANGER.status(mode),
                    info: INFO.status(mode),
                    neutral: Status {
                        ink: ink_secondary,
                        wash: NEUTRAL[4],
                        line: border_subtle,
                    },
                    spectrum,
                    scrim: alpha(rgb(0x000000), 150),
                    elevations: Elevations {
                        flyout: shadow([0, 6], 16, 0, alpha(rgb(0x000000), 120)),
                        drawer: shadow([-4, 8], 22, 0, alpha(rgb(0x000000), 140)),
                        dialog: shadow([0, 10], 28, 0, alpha(rgb(0x000000), 160)),
                        toast: shadow([0, 8], 20, 0, alpha(rgb(0x000000), 140)),
                    },
                }
            }
            Mode::Light => {
                let ink = rgb(0x14181E);
                let ink_secondary = rgb(0x3D4652);
                let ink_muted = rgb(0x565F6C);
                let border_subtle = NEUTRAL[12];
                let border_strong = NEUTRAL[10];
                let accent_text = rgb(0x3A3AB8);
                let accent_wash = rgb(0xE7E7FA);
                Self {
                    mode,
                    density,
                    scale,
                    canvas: NEUTRAL[14],
                    sunken: NEUTRAL[15],
                    surface: NEUTRAL[16],
                    raised: NEUTRAL[17],
                    overlay: NEUTRAL[17],
                    hover: NEUTRAL[15],
                    pressed: NEUTRAL[13],
                    selection: accent_wash,
                    ink,
                    ink_secondary,
                    ink_muted,
                    ink_disabled: rgb(0x7C8694),
                    on_accent: rgb(0xFFFFFF),
                    border_subtle,
                    border_strong,
                    focus_ring: accent_text,
                    accent,
                    accent_hover,
                    accent_pressed,
                    accent_text,
                    accent_wash,
                    success: SUCCESS.status(mode),
                    warning: WARNING.status(mode),
                    danger: DANGER.status(mode),
                    info: INFO.status(mode),
                    neutral: Status {
                        ink: ink_secondary,
                        wash: NEUTRAL[15],
                        line: border_subtle,
                    },
                    spectrum,
                    scrim: alpha(rgb(0x14181E), 80),
                    elevations: Elevations {
                        flyout: shadow([0, 6], 16, 0, alpha(rgb(0x14181E), 36)),
                        drawer: shadow([-4, 8], 22, 0, alpha(rgb(0x14181E), 44)),
                        dialog: shadow([0, 10], 28, 0, alpha(rgb(0x14181E), 52)),
                        toast: shadow([0, 8], 20, 0, alpha(rgb(0x14181E), 44)),
                    },
                }
            }
        }
    }
}

const fn shadow(offset: [i8; 2], blur: u8, spread: u8, color: Color32) -> Shadow {
    Shadow {
        offset,
        blur,
        spread,
        color,
    }
}

// ---------------------------------------------------------------------------
// Tier 3: component tokens
// ---------------------------------------------------------------------------

/// Rest, hover, active fill and the text colour on top of those fills.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateColors {
    pub rest: Color32,
    pub hover: Color32,
    pub active: Color32,
    pub ink: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonTokens {
    pub height: f32,
    pub pad_x: f32,
    pub gap: f32,
    pub radius: u8,
    pub primary: StateColors,
    pub secondary: StateColors,
    pub ghost: StateColors,
    pub destructive: StateColors,
    pub border: Color32,
    pub border_strong: Color32,
    pub disabled_fill: Color32,
    pub disabled_ink: Color32,
    pub focus_ring: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputTokens {
    pub height: f32,
    pub pad_x: f32,
    pub radius: u8,
    pub fill: Color32,
    pub fill_hover: Color32,
    pub fill_disabled: Color32,
    pub border: Color32,
    pub border_hover: Color32,
    pub border_focus: Color32,
    pub border_error: Color32,
    pub ink: Color32,
    pub placeholder: Color32,
    pub disabled_ink: Color32,
    pub selection: Color32,
    pub error_ink: Color32,
    pub error_wash: Color32,
    pub focus_ring: Color32,
    pub message_gap: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectTokens {
    pub height: f32,
    pub pad_x: f32,
    pub radius: u8,
    pub fill: Color32,
    pub fill_hover: Color32,
    pub fill_disabled: Color32,
    pub border: Color32,
    pub border_hover: Color32,
    pub border_open: Color32,
    pub ink: Color32,
    pub placeholder: Color32,
    pub menu_fill: Color32,
    pub menu_border: Color32,
    pub menu_shadow: Shadow,
    pub row: f32,
    pub option_hover: Color32,
    pub option_selected: Color32,
    pub option_ink: Color32,
    pub option_selected_ink: Color32,
    pub option_disabled_ink: Color32,
    pub max_height: f32,
    pub focus_ring: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToggleTokens {
    pub hit: f32,
    pub box_size: f32,
    pub radius: u8,
    pub fill: Color32,
    pub fill_hover: Color32,
    pub fill_checked: Color32,
    pub fill_checked_hover: Color32,
    pub border: Color32,
    pub border_hover: Color32,
    pub border_checked: Color32,
    pub check: Color32,
    pub label_gap: f32,
    pub focus_ring: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadioTokens {
    pub hit: f32,
    pub size: f32,
    pub dot: f32,
    pub fill: Color32,
    pub fill_hover: Color32,
    pub border: Color32,
    pub border_hover: Color32,
    pub border_checked: Color32,
    pub dot_fill: Color32,
    pub label_gap: f32,
    pub focus_ring: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwitchTokens {
    pub hit_w: f32,
    pub hit_h: f32,
    pub width: f32,
    pub height: f32,
    pub thumb: f32,
    pub radius: u8,
    pub track: Color32,
    pub track_hover: Color32,
    pub track_on: Color32,
    pub track_on_hover: Color32,
    pub thumb_ink: Color32,
    pub label_gap: f32,
    pub focus_ring: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderTokens {
    pub height: f32,
    pub track: f32,
    pub track_fill: Color32,
    pub track_rest: Color32,
    pub track_hover: Color32,
    pub thumb: Color32,
    pub thumb_border: Color32,
    pub thumb_size: f32,
    pub gap: f32,
    pub value_width: f32,
    pub disabled_fill: Color32,
    pub disabled_ink: Color32,
    pub focus_ring: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepperTokens {
    pub button: f32,
    pub gap: f32,
    pub radius: u8,
    pub ink: Color32,
    pub fill_hover: Color32,
    pub fill_pressed: Color32,
    pub disabled_ink: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentedTokens {
    pub height: f32,
    pub pad: f32,
    pub radius: u8,
    pub track: Color32,
    pub border: Color32,
    pub segment_ink: Color32,
    pub segment_hover: Color32,
    pub selected_fill: Color32,
    pub selected_ink: Color32,
    pub selected_border: Color32,
    pub disabled_ink: Color32,
    pub focus_ring: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabsTokens {
    pub height: f32,
    pub pad_x: f32,
    pub radius: u8,
    pub gap: f32,
    pub ink: Color32,
    pub ink_hover: Color32,
    pub ink_active: Color32,
    pub fill_hover: Color32,
    pub fill_active: Color32,
    pub indicator: Color32,
    pub border: Color32,
    pub focus_ring: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableTokens {
    pub header_height: f32,
    pub row: f32,
    pub pad_x: f32,
    pub cell_gap: f32,
    pub header_ink: Color32,
    pub cell_ink: Color32,
    pub cell_muted: Color32,
    pub zebra: Color32,
    pub row_hover: Color32,
    pub row_selected: Color32,
    pub selected_ink: Color32,
    pub selection_bar: Color32,
    pub grid: Color32,
    pub sort_ink: Color32,
    pub empty_pad: f32,
    pub focus_ring: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropertyTokens {
    pub label_col: f32,
    pub row: f32,
    pub gap: f32,
    pub label_ink: Color32,
    pub label_disabled: Color32,
    pub help_ink: Color32,
    pub error_ink: Color32,
    pub control_min: f32,
    pub indent: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitTokens {
    pub handle: f32,
    pub hit: f32,
    pub handle_rest: Color32,
    pub handle_hover: Color32,
    pub handle_active: Color32,
    pub hairline: Color32,
    pub grip: Color32,
    pub grip_size: f32,
    pub min_pane: f32,
    pub focus_ring: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawerTokens {
    pub width: f32,
    pub header_height: f32,
    pub pad: f32,
    pub fill: Color32,
    pub border: Color32,
    pub shadow: Shadow,
    pub scrim: Color32,
    pub title_ink: Color32,
    pub radius: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlyoutTokens {
    pub width: f32,
    pub pad: f32,
    pub radius: u8,
    pub fill: Color32,
    pub border: Color32,
    pub shadow: Shadow,
    pub row_height: f32,
    pub gap: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BadgeTokens {
    pub height: f32,
    pub pad_x: f32,
    pub radius: u8,
    pub gap: f32,
    pub dot: f32,
    pub neutral: Status,
    pub accent: Status,
    pub success: Status,
    pub warning: Status,
    pub danger: Status,
    pub info: Status,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PillTokens {
    pub height: f32,
    pub pad_x: f32,
    pub radius: u8,
    pub gap: f32,
    pub dot: f32,
    pub neutral: Status,
    pub accent: Status,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TooltipTokens {
    pub pad_x: f32,
    pub pad_y: f32,
    pub radius: u8,
    pub fill: Color32,
    pub border: Color32,
    pub ink: Color32,
    pub muted_ink: Color32,
    pub shadow: Shadow,
    pub max_width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToastTokens {
    pub width: f32,
    pub pad: f32,
    pub gap: f32,
    pub radius: u8,
    pub fill: Color32,
    pub border: Color32,
    pub shadow: Shadow,
    pub title_ink: Color32,
    pub ink: Color32,
    pub action_ink: Color32,
    pub min_height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DialogTokens {
    pub width: f32,
    pub pad: f32,
    pub gap: f32,
    pub radius: u8,
    pub fill: Color32,
    pub border: Color32,
    pub shadow: Shadow,
    pub scrim: Color32,
    pub title_ink: Color32,
    pub ink: Color32,
    pub error_fill: Color32,
    pub error_ink: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorTokens {
    pub swatch: f32,
    pub radius: u8,
    pub checker_light: Color32,
    pub checker_dark: Color32,
    pub popup_width: f32,
    pub track_height: f32,
    pub hex_width: f32,
    pub gap: f32,
    pub label_ink: Color32,
    pub stop_border: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientTokens {
    pub bar_height: f32,
    pub stop_size: f32,
    pub radius: u8,
    pub stop_border: Color32,
    pub track_border: Color32,
    pub add_ink: Color32,
    pub max_stops: usize,
    pub min_stops: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProgressTokens {
    pub height: f32,
    pub track: Color32,
    pub fill: Color32,
    pub ink: Color32,
    pub radius: u8,
    pub gap: f32,
}

/// Corner radii the shared kit paints with. The kit has one radius for its
/// controls and one for its overlays; both derive from the base corner radius
/// and every kit widget reads them from the installed theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KitTokens {
    /// Buttons, inputs, selects, checkboxes, segmented bars, tabs and menus.
    pub control: u8,
    /// Modals, popup frames and egui windows: control plus 2 px.
    pub overlay: u8,
}

/// Slim panel header: fill and bottom rule. `Bar` fills with `sunken` and
/// draws the rule; `Rule` only draws the rule; `Plain` has neither.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeaderTokens {
    pub fill: Color32,
    pub rule: Color32,
}

/// Spacing shared by the workspace chrome and the workbench screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolbarTokens {
    /// Gap between icon buttons and controls in a toolbar or button row.
    pub gap: f32,
    /// Equal padding on all sides of a pane, its header and a control group.
    pub pad: f32,
    /// Height of one list row; the table row uses the same density height.
    pub row: f32,
}

/// Fixed workstation chrome bar heights, derived from the density control
/// height and the font scale. `shelf_cell` and `shelf_icon` size the shelf
/// tool cells; `timeline_top` is the transport row above the ruler.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarTokens {
    /// Top menu bar.
    pub menu: f32,
    /// Shelf tab strip and dock tab bar.
    pub shelf_tabs: f32,
    /// Shelf tools row.
    pub shelf: f32,
    /// Pane toolbar row.
    pub toolbar: f32,
    /// Status bar.
    pub status: f32,
    /// Global timeline bar.
    pub timeline: f32,
    /// One shelf tool cell (icon above caption).
    pub shelf_cell: f32,
    /// Shelf tool icon square.
    pub shelf_icon: f32,
    /// Timeline transport row above the ruler.
    pub timeline_top: f32,
}

/// Dense chrome bar heights before any override or font scale.
pub const BAR_DENSE: BarTokens = BarTokens {
    menu: 24.0,
    shelf_tabs: 26.0,
    shelf: 44.0,
    toolbar: 28.0,
    status: 24.0,
    timeline: 84.0,
    shelf_cell: 40.0,
    shelf_icon: 20.0,
    timeline_top: 32.0,
};

/// Tier 3: one token group per primitive. Every field comes from [`Semantic`]
/// and its density scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Components {
    pub button: ButtonTokens,
    pub input: InputTokens,
    pub select: SelectTokens,
    pub checkbox: ToggleTokens,
    pub radio: RadioTokens,
    pub switch: SwitchTokens,
    pub slider: SliderTokens,
    pub stepper: StepperTokens,
    pub segmented: SegmentedTokens,
    pub tabs: TabsTokens,
    pub table: TableTokens,
    pub property: PropertyTokens,
    pub split: SplitTokens,
    pub drawer: DrawerTokens,
    pub flyout: FlyoutTokens,
    pub badge: BadgeTokens,
    pub pill: PillTokens,
    pub tooltip: TooltipTokens,
    pub toast: ToastTokens,
    pub dialog: DialogTokens,
    pub color: ColorTokens,
    pub gradient: GradientTokens,
    pub progress: ProgressTokens,
    pub toolbar: ToolbarTokens,
    pub bars: BarTokens,
    pub kit: KitTokens,
    pub header: HeaderTokens,
}

/// Resolve every Tier 3 component token from Tier 2 and the density scale.
pub fn components(sem: &Semantic) -> Components {
    let s = sem.scale;
    let control = s.control;
    let pad = s.pad_x;
    let radius = radius::SM;

    let button = ButtonTokens {
        height: control,
        pad_x: pad,
        gap: space::S3,
        radius,
        primary: StateColors {
            rest: sem.accent,
            hover: sem.accent_hover,
            active: sem.accent_pressed,
            ink: sem.on_accent,
        },
        secondary: StateColors {
            rest: sem.raised,
            hover: sem.hover,
            active: sem.pressed,
            ink: sem.ink,
        },
        ghost: StateColors {
            rest: Color32::TRANSPARENT,
            hover: sem.hover,
            active: sem.pressed,
            ink: sem.ink_secondary,
        },
        destructive: StateColors {
            rest: sem.danger.ink,
            hover: sem.danger.line,
            active: sem.danger.line,
            ink: sem.on_accent,
        },
        border: sem.border_subtle,
        border_strong: sem.border_strong,
        disabled_fill: sem.raised,
        disabled_ink: sem.ink_disabled,
        focus_ring: sem.focus_ring,
    };

    let input = InputTokens {
        height: control,
        pad_x: pad,
        radius,
        fill: sem.sunken,
        fill_hover: sem.canvas,
        fill_disabled: sem.raised,
        border: sem.border_strong,
        border_hover: sem.ink_muted,
        border_focus: sem.focus_ring,
        border_error: sem.danger.line,
        ink: sem.ink,
        placeholder: sem.ink_muted,
        disabled_ink: sem.ink_disabled,
        selection: sem.selection,
        error_ink: sem.danger.ink,
        error_wash: sem.danger.wash,
        focus_ring: sem.focus_ring,
        message_gap: space::S1,
    };

    let select = SelectTokens {
        height: control,
        pad_x: pad,
        radius,
        fill: sem.sunken,
        fill_hover: sem.canvas,
        fill_disabled: sem.raised,
        border: sem.border_strong,
        border_hover: sem.ink_muted,
        border_open: sem.focus_ring,
        ink: sem.ink,
        placeholder: sem.ink_muted,
        menu_fill: sem.overlay,
        menu_border: sem.border_strong,
        menu_shadow: sem.elevations.flyout,
        row: s.menu_row,
        option_hover: sem.hover,
        option_selected: sem.selection,
        option_ink: sem.ink,
        option_selected_ink: sem.accent_text,
        option_disabled_ink: sem.ink_disabled,
        max_height: 240.0,
        focus_ring: sem.focus_ring,
    };

    let checkbox = ToggleTokens {
        hit: control,
        box_size: s.box_size,
        radius: radius::XS + 1,
        fill: sem.sunken,
        fill_hover: sem.canvas,
        fill_checked: sem.accent,
        fill_checked_hover: sem.accent_hover,
        border: sem.border_strong,
        border_hover: sem.ink_muted,
        border_checked: sem.accent,
        check: sem.on_accent,
        label_gap: space::S3,
        focus_ring: sem.focus_ring,
    };

    let radio = RadioTokens {
        hit: control,
        size: s.radio_size,
        dot: 6.0,
        fill: sem.sunken,
        fill_hover: sem.canvas,
        border: sem.border_strong,
        border_hover: sem.ink_muted,
        border_checked: sem.accent_text,
        dot_fill: sem.accent,
        label_gap: space::S3,
        focus_ring: sem.focus_ring,
    };

    let switch = SwitchTokens {
        hit_w: s.toggle_w + 8.0,
        hit_h: control,
        width: s.toggle_w,
        height: s.toggle_h,
        thumb: s.thumb,
        radius: radius::FULL,
        track: sem.border_strong,
        track_hover: sem.ink_muted,
        track_on: sem.accent,
        track_on_hover: sem.accent_hover,
        thumb_ink: sem.on_accent,
        label_gap: space::S3,
        focus_ring: sem.focus_ring,
    };

    let slider = SliderTokens {
        height: control,
        track: s.slider_track,
        track_fill: sem.accent,
        track_rest: sem.border_strong,
        track_hover: sem.ink_muted,
        thumb: sem.on_accent,
        thumb_border: sem.accent,
        thumb_size: s.slider_thumb,
        gap: space::S3,
        value_width: 58.0,
        disabled_fill: sem.ink_disabled,
        disabled_ink: sem.ink_disabled,
        focus_ring: sem.focus_ring,
    };

    let stepper = StepperTokens {
        button: (control - 2.0).min(20.0),
        gap: space::S1,
        radius,
        ink: sem.ink_secondary,
        fill_hover: sem.hover,
        fill_pressed: sem.pressed,
        disabled_ink: sem.ink_disabled,
    };

    let segmented = SegmentedTokens {
        height: control,
        pad: 2.0,
        radius,
        track: sem.sunken,
        border: sem.border_subtle,
        segment_ink: sem.ink_secondary,
        segment_hover: sem.hover,
        selected_fill: sem.raised,
        selected_ink: sem.accent_text,
        selected_border: sem.border_strong,
        disabled_ink: sem.ink_disabled,
        focus_ring: sem.focus_ring,
    };

    let tabs = TabsTokens {
        height: s.tab,
        pad_x: space::S4,
        radius: radius::SM,
        gap: 2.0,
        ink: sem.ink_muted,
        ink_hover: sem.ink,
        ink_active: sem.ink,
        fill_hover: sem.hover,
        fill_active: sem.raised,
        indicator: sem.accent,
        border: sem.border_subtle,
        focus_ring: sem.focus_ring,
    };

    let table = TableTokens {
        header_height: s.table_header,
        row: s.table_row,
        pad_x: space::S4,
        cell_gap: space::S5,
        header_ink: sem.ink_muted,
        cell_ink: sem.ink,
        cell_muted: sem.ink_muted,
        zebra: sem.canvas,
        row_hover: sem.hover,
        row_selected: sem.selection,
        selected_ink: sem.ink,
        selection_bar: sem.accent_text,
        grid: sem.border_subtle,
        sort_ink: sem.accent_text,
        empty_pad: space::S7,
        focus_ring: sem.focus_ring,
    };

    let property = PropertyTokens {
        label_col: s.label_col,
        row: s.row,
        gap: space::S5,
        label_ink: sem.ink_secondary,
        label_disabled: sem.ink_disabled,
        help_ink: sem.ink_muted,
        error_ink: sem.danger.ink,
        control_min: 120.0,
        indent: space::S5,
    };

    let split = SplitTokens {
        handle: 5.0,
        hit: 9.0,
        handle_rest: sem.border_subtle,
        handle_hover: sem.border_strong,
        handle_active: sem.accent,
        hairline: sem.border_subtle,
        grip: sem.ink_muted,
        grip_size: 14.0,
        min_pane: 96.0,
        focus_ring: sem.focus_ring,
    };

    let drawer = DrawerTokens {
        width: 340.0,
        header_height: s.section + space::S4,
        pad: space::S5,
        fill: sem.overlay,
        border: sem.border_strong,
        shadow: sem.elevations.drawer,
        scrim: sem.scrim,
        title_ink: sem.ink,
        radius: radius::LG,
    };

    let flyout = FlyoutTokens {
        width: 260.0,
        pad: space::S4,
        radius: radius::MD,
        fill: sem.overlay,
        border: sem.border_strong,
        shadow: sem.elevations.flyout,
        row_height: s.menu_row,
        gap: space::S2,
    };

    let badge = BadgeTokens {
        height: 18.0,
        pad_x: space::S3 + 1.0,
        radius: radius::SM,
        gap: space::S2,
        dot: 6.0,
        neutral: sem.neutral,
        accent: Status {
            ink: sem.accent_text,
            wash: sem.accent_wash,
            line: sem.accent_text,
        },
        success: sem.success,
        warning: sem.warning,
        danger: sem.danger,
        info: sem.info,
    };

    let pill = PillTokens {
        height: 20.0,
        pad_x: space::S4,
        radius: radius::FULL,
        gap: space::S3,
        dot: 6.0,
        neutral: sem.neutral,
        accent: Status {
            ink: sem.accent_text,
            wash: sem.accent_wash,
            line: sem.accent_text,
        },
    };

    let tooltip = TooltipTokens {
        pad_x: space::S4,
        pad_y: space::S3,
        radius: radius::MD,
        fill: sem.overlay,
        border: sem.border_strong,
        ink: sem.ink,
        muted_ink: sem.ink_muted,
        shadow: sem.elevations.flyout,
        max_width: 320.0,
    };

    let toast = ToastTokens {
        width: 360.0,
        pad: space::S5,
        gap: space::S4,
        radius: radius::MD,
        fill: sem.overlay,
        border: sem.border_strong,
        shadow: sem.elevations.toast,
        title_ink: sem.ink,
        ink: sem.ink_secondary,
        action_ink: sem.accent_text,
        min_height: 44.0,
    };

    let dialog = DialogTokens {
        width: 420.0,
        pad: space::S6,
        gap: space::S5,
        radius: radius::LG,
        fill: sem.overlay,
        border: sem.border_strong,
        shadow: sem.elevations.dialog,
        scrim: sem.scrim,
        title_ink: sem.ink,
        ink: sem.ink_secondary,
        error_fill: sem.danger.wash,
        error_ink: sem.danger.ink,
    };

    let color = ColorTokens {
        swatch: control,
        radius,
        checker_light: NEUTRAL[11],
        checker_dark: NEUTRAL[9],
        popup_width: 232.0,
        track_height: 14.0,
        hex_width: 76.0,
        gap: space::S4,
        label_ink: sem.ink_secondary,
        stop_border: sem.border_strong,
    };

    let gradient = GradientTokens {
        bar_height: 18.0,
        stop_size: 12.0,
        radius,
        stop_border: sem.border_strong,
        track_border: sem.border_strong,
        add_ink: sem.accent_text,
        max_stops: 8,
        min_stops: 2,
    };

    let progress = ProgressTokens {
        height: 6.0,
        track: sem.sunken,
        fill: sem.accent,
        ink: sem.ink_muted,
        radius: radius::FULL,
        gap: space::S3,
    };

    let toolbar = ToolbarTokens {
        gap: s.gap,
        pad: s.panel_pad,
        row: s.row,
    };

    let extra = (control - DENSE.control).max(0.0);
    let segmented_h = control + 2.0 * (pad * 0.6).round();
    let bars = BarTokens {
        // The menu bar holds the kit segmented workspace switch and icon
        // buttons; the tab strip and toolbar keep a small inset around the
        // control-height buttons; the shelf holds one tool cell.
        menu: (BAR_DENSE.menu + extra).max(segmented_h + 2.0),
        shelf_tabs: (BAR_DENSE.shelf_tabs + extra).max(control + 4.0),
        shelf: (BAR_DENSE.shelf + extra).max(BAR_DENSE.shelf_cell + extra + 4.0),
        toolbar: BAR_DENSE.toolbar + extra,
        status: BAR_DENSE.status + extra,
        timeline: BAR_DENSE.timeline,
        shelf_cell: BAR_DENSE.shelf_cell + extra,
        shelf_icon: BAR_DENSE.shelf_icon,
        timeline_top: BAR_DENSE.timeline_top,
    };

    let kit = KitTokens {
        control: radius,
        overlay: radius::MD,
    };

    let header = HeaderTokens {
        fill: sem.sunken,
        rule: sem.border_subtle,
    };

    Components {
        button,
        input,
        select,
        checkbox,
        radio,
        switch,
        slider,
        stepper,
        segmented,
        tabs,
        table,
        property,
        split,
        drawer,
        flyout,
        badge,
        pill,
        tooltip,
        toast,
        dialog,
        color,
        gradient,
        progress,
        toolbar,
        bars,
        kit,
        header,
    }
}

/// The complete token set for one mode and density.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub semantic: Semantic,
    pub components: Components,
    pub type_scale: TypeScale,
    /// Active font-scale factor (1.0 by default, clamped 0.75 to 1.5).
    pub font_scale: f32,
    /// Active hairline width in pixels (1.0 by default, clamped 1 to 3).
    pub border: f32,
    /// Resolved component styles from the Settings screen.
    pub button_style: ButtonStyle,
    pub toggle_style: ToggleStyle,
    pub tag_style: TagStyle,
    pub panel_header_style: PanelHeaderStyle,
}

/// Resolve all three tiers for `mode` and `density`.
pub fn tokens(mode: Mode, density: Density) -> Tokens {
    tokens_with(mode, density, &Overrides::default())
}

/// Style of the primary action button. `Solid` is the filled accent button,
/// `Outline` is a raised button with accent text, `Soft` is an accent-wash
/// button with accent text. All three read Tier 2/3 tokens only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ButtonStyle {
    #[default]
    Solid,
    Outline,
    Soft,
}

impl ButtonStyle {
    pub const ALL: [ButtonStyle; 3] = [ButtonStyle::Solid, ButtonStyle::Outline, ButtonStyle::Soft];

    pub fn label(self) -> &'static str {
        match self {
            ButtonStyle::Solid => "Solid",
            ButtonStyle::Outline => "Outline",
            ButtonStyle::Soft => "Soft",
        }
    }

    pub fn index(self) -> usize {
        match self {
            ButtonStyle::Solid => 0,
            ButtonStyle::Outline => 1,
            ButtonStyle::Soft => 2,
        }
    }

    pub fn from_index(index: usize) -> Self {
        match index {
            1 => ButtonStyle::Outline,
            2 => ButtonStyle::Soft,
            _ => ButtonStyle::Solid,
        }
    }

    pub fn is_default(&self) -> bool {
        *self == ButtonStyle::Solid
    }
}

/// Style of the toggle primitive: a switch (`Toggle`) or a checkbox.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToggleStyle {
    #[default]
    Switch,
    Checkbox,
}

impl ToggleStyle {
    pub const ALL: [ToggleStyle; 2] = [ToggleStyle::Switch, ToggleStyle::Checkbox];

    pub fn label(self) -> &'static str {
        match self {
            ToggleStyle::Switch => "Switch",
            ToggleStyle::Checkbox => "Checkbox",
        }
    }

    pub fn index(self) -> usize {
        match self {
            ToggleStyle::Switch => 0,
            ToggleStyle::Checkbox => 1,
        }
    }

    pub fn from_index(index: usize) -> Self {
        match index {
            1 => ToggleStyle::Checkbox,
            _ => ToggleStyle::Switch,
        }
    }

    pub fn is_default(&self) -> bool {
        *self == ToggleStyle::Switch
    }
}

/// Style of badges and pills: `Soft` uses the tone wash and line, `Solid`
/// fills with the tone ink and prints `canvas` ink on it, `Outline` keeps the
/// tone ink and line on the plain surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TagStyle {
    #[default]
    Soft,
    Solid,
    Outline,
}

impl TagStyle {
    pub const ALL: [TagStyle; 3] = [TagStyle::Soft, TagStyle::Solid, TagStyle::Outline];

    pub fn label(self) -> &'static str {
        match self {
            TagStyle::Soft => "Soft",
            TagStyle::Solid => "Solid",
            TagStyle::Outline => "Outline",
        }
    }

    pub fn index(self) -> usize {
        match self {
            TagStyle::Soft => 0,
            TagStyle::Solid => 1,
            TagStyle::Outline => 2,
        }
    }

    pub fn from_index(index: usize) -> Self {
        match index {
            1 => TagStyle::Solid,
            2 => TagStyle::Outline,
            _ => TagStyle::Soft,
        }
    }

    pub fn is_default(&self) -> bool {
        *self == TagStyle::Soft
    }
}

/// Style of the slim panel header (Settings and Workbench): a filled bar
/// with a bottom rule (`Bar`, the default), a flat header with a rule
/// (`Rule`), or a flat header with no rule (`Plain`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelHeaderStyle {
    #[default]
    Bar,
    Rule,
    Plain,
}

impl PanelHeaderStyle {
    pub const ALL: [PanelHeaderStyle; 3] = [
        PanelHeaderStyle::Bar,
        PanelHeaderStyle::Rule,
        PanelHeaderStyle::Plain,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PanelHeaderStyle::Bar => "Bar",
            PanelHeaderStyle::Rule => "Rule",
            PanelHeaderStyle::Plain => "Plain",
        }
    }

    pub fn index(self) -> usize {
        match self {
            PanelHeaderStyle::Bar => 0,
            PanelHeaderStyle::Rule => 1,
            PanelHeaderStyle::Plain => 2,
        }
    }

    pub fn from_index(index: usize) -> Self {
        match index {
            1 => PanelHeaderStyle::Rule,
            2 => PanelHeaderStyle::Plain,
            _ => PanelHeaderStyle::Bar,
        }
    }

    pub fn is_default(&self) -> bool {
        *self == PanelHeaderStyle::Bar
    }
}

/// Live overrides written by the Settings screen. `None` (and a default
/// style) keeps the token default for the active mode and density. Overrides
/// change Tier 2 values (the density scale, the accent and status families)
/// and Tier 3 component tokens; widgets still read only tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Overrides {
    /// Gap between controls in toolbars and button rows (`toolbar.gap`).
    pub toolbar_gap: Option<f32>,
    /// Equal inset around panes and their headers (`toolbar.pad`).
    pub toolbar_pad: Option<f32>,
    /// List and table row height (`toolbar.row`, `table.row`, `property.row`).
    pub row_height: Option<f32>,
    /// Height of buttons, inputs, selects, checks, radios, switches and sliders.
    pub control_height: Option<f32>,
    /// Base corner radius: controls, tabs, colour fields and badges; overlays
    /// add 2 px, dialogs and drawers add 4 px.
    pub corner_radius: Option<u8>,
    /// Accent fill as sRGB bytes (`#5C5CE0` is the default).
    pub accent: Option<[u8; 3]>,
    /// Multiplier for all twelve typography roles (1.0 is the default).
    pub font_scale: Option<f32>,
    /// Status colours as sRGB bytes; `None` keeps the built-in status ramp.
    pub success: Option<[u8; 3]>,
    pub warning: Option<[u8; 3]>,
    pub danger: Option<[u8; 3]>,
    pub info: Option<[u8; 3]>,
    /// Width of hairlines, rules and token-drawn control outlines (1..3 px).
    pub border_weight: Option<f32>,
    /// Primary button, toggle, tag and panel header styles.
    pub button_style: ButtonStyle,
    pub toggle_style: ToggleStyle,
    pub tag_style: TagStyle,
    pub panel_header_style: PanelHeaderStyle,
}

/// Resolve all three tiers for `mode` and `density`, then apply live
/// overrides on top. With `Overrides::default()` this equals [`tokens`].
///
/// The defaults still come from the tables above: the Settings screen writes
/// Tier 2 sizes and the accent family, and the Tier 3 values are rebuilt from
/// them, so every widget that reads a token follows with no one-off numbers.
pub fn tokens_with(mode: Mode, density: Density, overrides: &Overrides) -> Tokens {
    let mut semantic = Semantic::new(mode, density);
    if let Some(control) = overrides.control_height {
        semantic.scale.control = control.clamp(18.0, 40.0);
    }
    if let Some(gap) = overrides.toolbar_gap {
        semantic.scale.gap = gap.clamp(1.0, 12.0);
    }
    if let Some(pad) = overrides.toolbar_pad {
        semantic.scale.panel_pad = pad.clamp(2.0, 16.0);
    }
    if let Some(row) = overrides.row_height {
        let row = row.clamp(18.0, 40.0);
        semantic.scale.row = row;
        semantic.scale.table_row = row;
    }
    let mut custom_accent = false;
    if let Some(rgb) = overrides.accent
        && rgb != [ACCENT_FILL.r(), ACCENT_FILL.g(), ACCENT_FILL.b()]
    {
        apply_accent(&mut semantic, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
        custom_accent = true;
    }
    for (slot, rgb) in [
        (0u8, overrides.success),
        (1, overrides.warning),
        (2, overrides.danger),
        (3, overrides.info),
    ] {
        if let Some(rgb) = rgb {
            let status = derived_status(&semantic, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
            match slot {
                0 => semantic.success = status,
                1 => semantic.warning = status,
                2 => semantic.danger = status,
                _ => semantic.info = status,
            }
        }
    }
    let mut components = components(&semantic);
    if custom_accent {
        // The destructive fill is a fixed dark red, so its label stays white
        // even when a light accent switches `on_accent` to black.
        components.button.destructive.ink = Color32::WHITE;
    }
    if let Some(base) = overrides.corner_radius {
        apply_radius(&mut components, base.min(16));
    }
    apply_button_style(&mut components.button, &semantic, overrides.button_style);
    apply_tag_style(&mut components, &semantic, overrides.tag_style);
    match overrides.panel_header_style {
        PanelHeaderStyle::Bar => {}
        PanelHeaderStyle::Rule => components.header.fill = Color32::TRANSPARENT,
        PanelHeaderStyle::Plain => {
            components.header.fill = Color32::TRANSPARENT;
            components.header.rule = Color32::TRANSPARENT;
        }
    }
    let mut type_scale = type_scale(density);
    let font_scale = overrides
        .font_scale
        .map(|scale| scale.clamp(0.75, 1.5))
        .unwrap_or(1.0);
    if (font_scale - 1.0).abs() > 0.001 {
        scale_type(&mut type_scale, font_scale);
        scale_metrics(&mut semantic, &mut components, &type_scale, font_scale);
    }
    let border = overrides
        .border_weight
        .map(|weight| weight.clamp(1.0, 3.0))
        .unwrap_or(stroke::HAIRLINE);
    Tokens {
        semantic,
        components,
        type_scale,
        font_scale,
        border,
        button_style: overrides.button_style,
        toggle_style: overrides.toggle_style,
        tag_style: overrides.tag_style,
        panel_header_style: overrides.panel_header_style,
    }
}

/// Derive a custom status ramp from one picked colour: the wash mixes the
/// colour into the surface, the line is the colour itself, and the ink steps
/// the colour towards white (dark mode) or black (light mode) until it reads
/// at WCAG AA on every surface and on its own wash.
fn derived_status(sem: &Semantic, base: Color32) -> Status {
    let target = match sem.mode {
        Mode::Dark => Color32::WHITE,
        Mode::Light => Color32::BLACK,
    };
    let wash = match sem.mode {
        Mode::Dark => mix(base, sem.surface, 0.78),
        Mode::Light => mix(base, sem.raised, 0.86),
    };
    let surfaces = [
        sem.canvas,
        sem.sunken,
        sem.surface,
        sem.raised,
        sem.overlay,
        sem.hover,
        sem.pressed,
        wash,
    ];
    let legible = |color: Color32| surfaces.iter().all(|bg| contrast(color, *bg) >= 4.5);
    let ink = if legible(base) {
        base
    } else {
        let mut found = target;
        for step in 1..=200 {
            let candidate = mix(base, target, step as f32 / 200.0);
            if legible(candidate) {
                found = candidate;
                break;
            }
        }
        found
    };
    Status {
        ink,
        wash,
        line: base,
    }
}

/// Restyle the primary action button: `Solid` keeps the accent fill;
/// `Outline` uses the secondary surfaces with accent text (the outline is
/// drawn by `ui::action_button`); `Soft` uses the accent wash with accent
/// text. Accent text is AA on each of these surfaces by construction.
fn apply_button_style(button: &mut ButtonTokens, sem: &Semantic, style: ButtonStyle) {
    match style {
        ButtonStyle::Solid => {}
        ButtonStyle::Outline => {
            button.primary = StateColors {
                rest: sem.raised,
                hover: sem.hover,
                active: sem.pressed,
                ink: sem.accent_text,
            };
        }
        ButtonStyle::Soft => {
            button.primary = StateColors {
                rest: sem.accent_wash,
                hover: mix(sem.accent_wash, sem.accent, 0.12),
                active: mix(sem.accent_wash, sem.accent, 0.22),
                ink: sem.accent_text,
            };
        }
    }
}

/// Restyle one tag tone (badge or pill) for the selected tag style.
fn styled_tag(status: Status, sem: &Semantic, style: TagStyle) -> Status {
    match style {
        TagStyle::Soft => status,
        TagStyle::Solid => Status {
            ink: sem.canvas,
            wash: status.ink,
            line: status.ink,
        },
        TagStyle::Outline => Status {
            ink: status.ink,
            wash: sem.surface,
            line: status.line,
        },
    }
}

/// Restyle every badge and pill tone together.
fn apply_tag_style(components: &mut Components, sem: &Semantic, style: TagStyle) {
    if style == TagStyle::Soft {
        return;
    }
    let b = &mut components.badge;
    for tone in [
        &mut b.neutral,
        &mut b.accent,
        &mut b.success,
        &mut b.warning,
        &mut b.danger,
        &mut b.info,
    ] {
        *tone = styled_tag(*tone, sem, style);
    }
    let p = &mut components.pill;
    p.neutral = styled_tag(p.neutral, sem, style);
    p.accent = styled_tag(p.accent, sem, style);
}

/// Scale the non-text metrics with the font factor: icons, badges, pills and
/// the chrome bar heights. Every value is clamped against the content it must
/// hold (control height, icon, lines) so nothing clips at 75 % or 150 %.
fn scale_metrics(
    semantic: &mut Semantic,
    components: &mut Components,
    type_scale: &TypeScale,
    factor: f32,
) {
    let round = |v: f32| (v * factor).round();
    let control = semantic.scale.control;
    semantic.scale.icon = (semantic.scale.icon * factor)
        .round()
        .clamp(8.0, (control - 6.0).max(8.0));
    let icon = semantic.scale.icon;
    let micro = &type_scale.micro;
    let cap = &type_scale.caption;

    let badge = &mut components.badge;
    badge.height = round(badge.height).max(micro.size + 6.0).min(40.0);
    badge.pad_x = round(badge.pad_x).max(3.0);
    badge.gap = round(badge.gap).max(2.0);
    badge.dot = round(badge.dot).max(4.0);

    let pill = &mut components.pill;
    pill.height = round(pill.height).max(micro.size + 6.0).min(44.0);
    pill.pad_x = round(pill.pad_x).max(4.0);
    pill.gap = round(pill.gap).max(2.0);
    pill.dot = round(pill.dot).max(4.0);

    let base = components.bars;
    let bars = &mut components.bars;
    let segmented = control + 2.0 * (semantic.scale.pad_x * 0.6).round();
    bars.menu = round(base.menu).max(segmented + 2.0);
    bars.shelf_tabs = round(base.shelf_tabs).max(control + 4.0);
    bars.shelf_icon = round(base.shelf_icon).clamp(10.0, 40.0);
    let cell_floor = space::S1 * 2.0 + bars.shelf_icon + (cap.line_height - 1.0);
    bars.shelf_cell = round(base.shelf_cell).max(cell_floor).min(96.0);
    bars.shelf = round(base.shelf).max(bars.shelf_cell + space::S1 * 2.0);
    bars.toolbar = round(base.toolbar).max(control + 6.0);
    bars.status = round(base.status).max(control.max(cap.line_height).max(icon + 4.0) + 2.0);
    bars.timeline_top = round(base.timeline_top).max(control + 4.0);
    let ruler_floor = (micro.line_height + 12.0).max(24.0);
    bars.timeline = round(base.timeline).max(bars.timeline_top + 5.0 + ruler_floor);
}

/// Rebuild the accent family around a custom fill. Hover and pressed shade the
/// fill; text on the filled accent picks black or white, whichever reads
/// better; the accent text steps towards white (dark mode) or black (light
/// mode) until it reaches WCAG AA on every surface and on its own wash.
fn apply_accent(sem: &mut Semantic, accent: Color32) {
    sem.accent = accent;
    sem.accent_hover = shade(accent, 0.12);
    sem.accent_pressed = shade(accent, 0.24);
    sem.on_accent = if contrast(Color32::WHITE, accent) >= contrast(Color32::BLACK, accent) {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    sem.accent_wash = match sem.mode {
        Mode::Dark => mix(accent, sem.surface, 0.78),
        Mode::Light => mix(accent, sem.raised, 0.86),
    };
    let target = match sem.mode {
        Mode::Dark => Color32::WHITE,
        Mode::Light => Color32::BLACK,
    };
    let surfaces = [
        sem.canvas,
        sem.sunken,
        sem.surface,
        sem.raised,
        sem.overlay,
        sem.hover,
        sem.pressed,
        sem.accent_wash,
    ];
    let legible = |color: Color32| surfaces.iter().all(|bg| contrast(color, *bg) >= 4.5);
    sem.accent_text = if legible(accent) {
        accent
    } else {
        let mut found = target;
        for step in 1..=200 {
            let candidate = mix(accent, target, step as f32 / 200.0);
            if legible(candidate) {
                found = candidate;
                break;
            }
        }
        found
    };
    sem.selection = sem.accent_wash;
    sem.focus_ring = sem.accent_text;
}

/// Apply a base corner radius to the Tier 3 radius fields: controls, tabs,
/// colour fields, gradients, badges, checkboxes and kit controls take the
/// base; kit overlays, flyouts, tooltips and toasts add 2 px; dialogs and
/// drawers add 4 px. Pills, switches and progress bars stay fully rounded.
fn apply_radius(components: &mut Components, base: u8) {
    let overlay = base.saturating_add(2);
    let dialog = base.saturating_add(4);
    components.button.radius = base;
    components.input.radius = base;
    components.select.radius = base;
    components.stepper.radius = base;
    components.segmented.radius = base;
    components.tabs.radius = base;
    components.color.radius = base;
    components.gradient.radius = base;
    components.badge.radius = base;
    components.checkbox.radius = base;
    components.kit.control = base;
    components.kit.overlay = overlay;
    components.tooltip.radius = overlay;
    components.toast.radius = overlay;
    components.flyout.radius = overlay;
    components.drawer.radius = dialog;
    components.dialog.radius = dialog;
}

/// Scale every typography role by `factor`: sizes snap to half a point and
/// line heights to whole pixels, never closer than 2 px above the size.
fn scale_type(scale: &mut TypeScale, factor: f32) {
    let role = |r: &mut TypeRoleTokens| {
        let size = (r.size * factor * 2.0).round() / 2.0;
        let line = (r.line_height * factor).round().max(size + 2.0);
        r.size = size;
        r.line_height = line;
    };
    role(&mut scale.display);
    role(&mut scale.title);
    role(&mut scale.heading);
    role(&mut scale.section);
    role(&mut scale.overline);
    role(&mut scale.label);
    role(&mut scale.body);
    role(&mut scale.caption);
    role(&mut scale.micro);
    role(&mut scale.data);
    role(&mut scale.data_strong);
    role(&mut scale.code);
}

/// Corner radius helper for icon buttons and other square controls.
pub fn corner(step: u8) -> CornerRadius {
    CornerRadius::same(step)
}

// ---------------------------------------------------------------------------
// Tests: contrast pairs in both themes, tier integrity and the colour guard.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    fn pairs(mode: Mode, density: Density) -> Vec<(String, Color32, Color32, f32)> {
        let t = tokens(mode, density);
        let s = &t.semantic;
        let c = &t.components;
        let mut out: Vec<(String, Color32, Color32, f32)> = Vec::new();
        fn push(
            out: &mut Vec<(String, Color32, Color32, f32)>,
            name: &str,
            fg: Color32,
            bg: Color32,
            minimum: f32,
        ) {
            out.push((name.to_string(), fg, bg, minimum));
        }
        let surfaces = [
            ("canvas", s.canvas),
            ("sunken", s.sunken),
            ("surface", s.surface),
            ("raised", s.raised),
            ("overlay", s.overlay),
            ("hover", s.hover),
            ("pressed", s.pressed),
            ("selection", s.selection),
        ];
        for (name, bg) in surfaces {
            push(&mut out, &format!("ink/{name}"), s.ink, bg, 4.5);
            push(
                &mut out,
                &format!("secondary/{name}"),
                s.ink_secondary,
                bg,
                4.5,
            );
            push(&mut out, &format!("muted/{name}"), s.ink_muted, bg, 4.5);
            push(
                &mut out,
                &format!("accent_text/{name}"),
                s.accent_text,
                bg,
                4.5,
            );
        }
        for (name, bg) in [
            ("canvas", s.canvas),
            ("sunken", s.sunken),
            ("surface", s.surface),
            ("raised", s.raised),
        ] {
            // Disabled text is exempt from WCAG AA; it still keeps 3:1 so it
            // reads as unavailable rather than invisible.
            push(
                &mut out,
                &format!("disabled/{name}"),
                s.ink_disabled,
                bg,
                3.0,
            );
        }
        // Control outlines, focus ring and tracks carry non-text meaning: 3:1.
        for (name, bg) in surfaces {
            push(
                &mut out,
                &format!("border_strong/{name}"),
                s.border_strong,
                bg,
                3.0,
            );
            push(
                &mut out,
                &format!("focus_ring/{name}"),
                s.focus_ring,
                bg,
                3.0,
            );
        }
        push(&mut out, "on_accent/accent", s.on_accent, s.accent, 4.5);
        push(
            &mut out,
            "on_accent/accent_hover",
            s.on_accent,
            s.accent_hover,
            4.5,
        );
        push(
            &mut out,
            "on_accent/accent_pressed",
            s.on_accent,
            s.accent_pressed,
            4.5,
        );
        push(
            &mut out,
            "ink/on_accent_fill",
            c.button.primary.ink,
            c.button.primary.rest,
            4.5,
        );
        push(
            &mut out,
            "ink/on_accent_hover",
            c.button.primary.ink,
            c.button.primary.hover,
            4.5,
        );

        for (label, status) in [
            ("success", s.success),
            ("warning", s.warning),
            ("danger", s.danger),
            ("info", s.info),
        ] {
            push(
                &mut out,
                &format!("{label}/wash"),
                status.ink,
                status.wash,
                4.5,
            );
            push(
                &mut out,
                &format!("{label}/surface"),
                status.ink,
                s.surface,
                4.5,
            );
            push(
                &mut out,
                &format!("{label}/raised"),
                status.ink,
                s.raised,
                4.5,
            );
            push(
                &mut out,
                &format!("{label}/canvas"),
                status.ink,
                s.canvas,
                4.5,
            );
            push(
                &mut out,
                &format!("{label}_line/surface"),
                status.line,
                s.surface,
                3.0,
            );
            push(
                &mut out,
                &format!("{label}_line/wash"),
                status.line,
                status.wash,
                3.0,
            );
        }
        push(
            &mut out,
            "neutral_badge/ink",
            s.neutral.ink,
            s.neutral.wash,
            4.5,
        );
        push(
            &mut out,
            "neutral_badge/line",
            s.neutral.ink,
            s.neutral.line,
            4.5,
        );

        for hue in s.spectrum {
            push(
                &mut out,
                &format!("{}_ink/wash", hue.name),
                hue.ink,
                hue.wash,
                4.5,
            );
            push(
                &mut out,
                &format!("{}_ink/surface", hue.name),
                hue.ink,
                s.surface,
                4.5,
            );
            push(
                &mut out,
                &format!("{}_ink/raised", hue.name),
                hue.ink,
                s.raised,
                4.5,
            );
            push(
                &mut out,
                &format!("{}_line/surface", hue.name),
                hue.line,
                s.surface,
                3.0,
            );
            push(
                &mut out,
                &format!("{}_line/wash", hue.name),
                hue.line,
                hue.wash,
                3.0,
            );
        }

        // Tier 3 component pairs, so a token typo is caught at the primitive.
        push(&mut out, "input/ink", c.input.ink, c.input.fill, 4.5);
        push(
            &mut out,
            "input/placeholder",
            c.input.placeholder,
            c.input.fill,
            4.5,
        );
        push(
            &mut out,
            "input/disabled",
            c.input.disabled_ink,
            c.input.fill_disabled,
            3.0,
        );
        push(
            &mut out,
            "input/error",
            c.input.error_ink,
            c.input.error_wash,
            4.5,
        );
        push(&mut out, "input/border", c.input.border, c.input.fill, 3.0);
        push(&mut out, "select/ink", c.select.ink, c.select.fill, 4.5);
        push(
            &mut out,
            "select/placeholder",
            c.select.placeholder,
            c.select.fill,
            4.5,
        );
        push(
            &mut out,
            "select/menu option",
            c.select.option_ink,
            c.select.menu_fill,
            4.5,
        );
        push(
            &mut out,
            "select/selected option",
            c.select.option_selected_ink,
            c.select.option_selected,
            4.5,
        );
        push(
            &mut out,
            "select/option hover",
            c.select.option_ink,
            c.select.option_hover,
            4.5,
        );
        for (name, ink, bg) in [
            ("checkbox/check", c.checkbox.check, c.checkbox.fill_checked),
            ("switch/thumb on", c.switch.thumb_ink, c.switch.track_on),
            ("segmented/ink", c.segmented.segment_ink, c.segmented.track),
            (
                "segmented/selected",
                c.segmented.selected_ink,
                c.segmented.selected_fill,
            ),
            ("tabs/active", c.tabs.ink_active, c.tabs.fill_active),
            ("tabs/ink", c.tabs.ink, s.surface),
        ] {
            push(&mut out, name, ink, bg, 4.5);
        }
        // Table cells sit on zebra rows, hover and selection.
        for (name, bg) in [
            ("surface", s.surface),
            ("zebra", c.table.zebra),
            ("hover", c.table.row_hover),
        ] {
            push(
                &mut out,
                &format!("table/cell/{name}"),
                c.table.cell_ink,
                bg,
                4.5,
            );
            push(
                &mut out,
                &format!("table/muted/{name}"),
                c.table.cell_muted,
                bg,
                4.5,
            );
            push(
                &mut out,
                &format!("table/header/{name}"),
                c.table.header_ink,
                bg,
                4.5,
            );
        }
        push(
            &mut out,
            "table/selected",
            c.table.selected_ink,
            c.table.row_selected,
            4.5,
        );
        push(
            &mut out,
            "table/selection_bar",
            c.table.selection_bar,
            c.table.row_selected,
            3.0,
        );
        push(
            &mut out,
            "table/selection_bar/surface",
            c.table.selection_bar,
            s.surface,
            3.0,
        );
        push(
            &mut out,
            "badge/accent",
            c.badge.accent.ink,
            c.badge.accent.wash,
            4.5,
        );
        push(
            &mut out,
            "badge/neutral",
            c.badge.neutral.ink,
            c.badge.neutral.wash,
            4.5,
        );
        push(
            &mut out,
            "badge/success",
            c.badge.success.ink,
            c.badge.success.wash,
            4.5,
        );
        push(
            &mut out,
            "badge/warning",
            c.badge.warning.ink,
            c.badge.warning.wash,
            4.5,
        );
        push(
            &mut out,
            "badge/danger",
            c.badge.danger.ink,
            c.badge.danger.wash,
            4.5,
        );
        push(
            &mut out,
            "badge/info",
            c.badge.info.ink,
            c.badge.info.wash,
            4.5,
        );
        push(
            &mut out,
            "pill/accent",
            c.pill.accent.ink,
            c.pill.accent.wash,
            4.5,
        );
        push(
            &mut out,
            "pill/neutral",
            c.pill.neutral.ink,
            c.pill.neutral.wash,
            4.5,
        );
        push(&mut out, "tooltip/ink", c.tooltip.ink, c.tooltip.fill, 4.5);
        push(
            &mut out,
            "tooltip/muted",
            c.tooltip.muted_ink,
            c.tooltip.fill,
            4.5,
        );
        push(
            &mut out,
            "toast/title",
            c.toast.title_ink,
            c.toast.fill,
            4.5,
        );
        push(&mut out, "toast/ink", c.toast.ink, c.toast.fill, 4.5);
        push(
            &mut out,
            "dialog/title",
            c.dialog.title_ink,
            c.dialog.fill,
            4.5,
        );
        push(&mut out, "dialog/ink", c.dialog.ink, c.dialog.fill, 4.5);
        push(
            &mut out,
            "dialog/error",
            c.dialog.error_ink,
            c.dialog.error_fill,
            4.5,
        );
        push(
            &mut out,
            "drawer/title",
            c.drawer.title_ink,
            c.drawer.fill,
            4.5,
        );
        push(
            &mut out,
            "property/label",
            c.property.label_ink,
            s.surface,
            4.5,
        );
        push(
            &mut out,
            "property/help",
            c.property.help_ink,
            s.surface,
            4.5,
        );
        push(
            &mut out,
            "property/error",
            c.property.error_ink,
            s.surface,
            4.5,
        );
        push(&mut out, "progress/ink", c.progress.ink, s.surface, 4.5);
        push(
            &mut out,
            "progress/fill",
            c.progress.fill,
            c.progress.track,
            3.0,
        );
        push(
            &mut out,
            "slider/thumb",
            c.slider.thumb,
            c.slider.track_fill,
            4.5,
        );
        push(&mut out, "stepper/ink", c.stepper.ink, s.raised, 4.5);
        push(
            &mut out,
            "focus ring on raised",
            s.focus_ring,
            s.raised,
            3.0,
        );
        out
    }

    #[test]
    fn contrast_pairs_meet_wcag_aa_in_both_themes() {
        for mode in Mode::ALL {
            for density in Density::ALL {
                for (name, fg, bg, minimum) in pairs(mode, density) {
                    let ratio = contrast(fg, bg);
                    assert!(
                        ratio + 0.005 >= minimum,
                        "{mode:?}/{density:?} {name}: {ratio:.2}:1 is below {minimum:.1}:1"
                    );
                }
            }
        }
    }

    #[test]
    fn every_pair_is_checked_in_both_themes_and_densities() {
        assert!(
            pairs(Mode::Dark, Density::Dense).len() > 150,
            "the contrast table must cover the full token set"
        );
        for mode in Mode::ALL {
            for density in Density::ALL {
                assert!(pairs(mode, density).iter().all(|(_, _, _, m)| *m >= 3.0));
            }
        }
    }

    #[test]
    fn dark_and_light_flip_surfaces_but_share_geometry() {
        let dark = tokens(Mode::Dark, Density::Dense);
        let light = tokens(Mode::Light, Density::Dense);
        let luma = |c: Color32| c.r() as f32 + c.g() as f32 + c.b() as f32;
        assert!(luma(dark.semantic.surface) < luma(dark.semantic.ink));
        assert!(luma(light.semantic.surface) > luma(light.semantic.ink));
        assert!(luma(light.semantic.canvas) < luma(light.semantic.surface));
        assert!(luma(dark.semantic.canvas) < luma(dark.semantic.surface));
        // Spacing, radii, focus ring and motion never change with the theme or
        // the app accent: only semantic colours do.
        assert_eq!(dark.semantic.scale, light.semantic.scale);
        assert_eq!(
            dark.components.button.height,
            light.components.button.height
        );
        assert_eq!(
            dark.components.button.radius,
            light.components.button.radius
        );
        assert_eq!(dark.components.table.row, light.components.table.row);
        assert_eq!(dark.components.input.focus_ring, dark.semantic.focus_ring);
        assert_eq!(light.semantic.accent, dark.semantic.accent);
        assert_eq!(motion::STANDARD, [0.2, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn density_scales_get_smaller_without_crowding() {
        let dense = Density::Dense.scale();
        let comfy = Density::Comfortable.scale();
        for (name, d, c) in [
            ("control", dense.control, comfy.control),
            ("row", dense.row, comfy.row),
            ("pad_x", dense.pad_x, comfy.pad_x),
            ("gap", dense.gap, comfy.gap),
            ("tab", dense.tab, comfy.tab),
            ("table_row", dense.table_row, comfy.table_row),
            ("menu_row", dense.menu_row, comfy.menu_row),
        ] {
            assert!(
                d < c,
                "{name}: dense {d} must be tighter than comfortable {c}"
            );
        }
        // A dense control still leaves room for a 14 px box and 11 px icon,
        // and a comfortable row is never tighter than dense.
        assert!(dense.control >= dense.box_size + 8.0);
        assert!(dense.control >= dense.icon + 6.0);
        assert!(Density::Dense.scale().row >= Density::Dense.scale().table_row);
        // The scale is an integer pixel grid so rows stack without half pixels.
        for value in [
            dense.control,
            dense.row,
            dense.gap,
            dense.pad_x,
            dense.tab,
            dense.table_header,
            dense.table_row,
            dense.menu_row,
            dense.slider_track,
            dense.slider_thumb,
        ] {
            assert_eq!(value.fract(), 0.0, "{value} is not on the pixel grid");
        }
        assert_eq!(
            space::SCALE,
            [0.0, 2.0, 4.0, 6.0, 8.0, 12.0, 16.0, 20.0, 24.0, 32.0]
        );
        assert!(radius::SCALE.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn spectrum_has_eight_distinct_usable_hues() {
        let sem = Semantic::new(Mode::Dark, Density::Dense);
        let names: std::collections::HashSet<&str> =
            sem.spectrum.iter().map(|hue| hue.name).collect();
        assert_eq!(names.len(), 8);
        for (i, hue) in sem.spectrum.iter().enumerate() {
            for other in &sem.spectrum[i + 1..] {
                assert_ne!(
                    hue.ink, other.ink,
                    "{} and {} share an ink",
                    hue.name, other.name
                );
            }
        }
        assert_eq!(SPECTRUM_RAMPS.len(), SPECTRUM_NAMES.len());
    }

    /// Every primitive in the owner's list has a Tier 3 group whose geometry
    /// follows the density scale and whose colours come from Tier 2.
    #[test]
    fn tier_three_covers_every_primitive() {
        for density in Density::ALL {
            let t = tokens(Mode::Dark, density);
            let s = &t.semantic;
            let c = &t.components;
            let scale = density.scale();
            for height in [
                c.button.height,
                c.input.height,
                c.select.height,
                c.slider.height,
                c.segmented.height,
                c.checkbox.hit,
                c.radio.hit,
                c.switch.hit_h,
            ] {
                assert_eq!(
                    height, scale.control,
                    "controls share one height per density"
                );
            }
            assert!(c.stepper.button <= scale.control);
            assert_eq!(c.tabs.height, scale.tab);
            assert_eq!(c.table.row, scale.table_row);
            assert_eq!(c.table.header_height, scale.table_header);
            assert_eq!(c.property.label_col, scale.label_col);
            assert_eq!(c.input.focus_ring, s.focus_ring);
            assert_eq!(c.select.menu_fill, s.overlay);
            assert_eq!(c.flyout.fill, s.overlay);
            assert_eq!(c.drawer.fill, s.overlay);
            assert_eq!(c.dialog.fill, s.overlay);
            assert_eq!(c.toast.fill, s.overlay);
            assert_eq!(c.tooltip.fill, s.overlay);
            assert_eq!(c.badge.success, s.success);
            assert_eq!(c.table.row_selected, s.selection);
            assert_eq!(c.color.checker_light, NEUTRAL[11]);
            assert_eq!(c.toolbar.gap, scale.gap);
            assert_eq!(c.toolbar.pad, scale.panel_pad);
            assert_eq!(c.toolbar.row, scale.row);
        }
        let dense = tokens(Mode::Dark, Density::Dense);
        let comfy = tokens(Mode::Dark, Density::Comfortable);
        assert!(dense.components.table.row < comfy.components.table.row);
        assert!(dense.components.tabs.height < comfy.components.tabs.height);
        assert_eq!(dense.components.drawer.width, comfy.components.drawer.width);
    }

    /// The workbench screen and the workspace chrome keep one gap token for
    /// every toolbar and button row, equal padding on all sides of a pane and
    /// one list row height that matches the table rows.
    #[test]
    fn toolbar_spacing_matches_the_density_and_the_theme_does_not_change_it() {
        for density in Density::ALL {
            let dark = tokens(Mode::Dark, density).components.toolbar;
            let light = tokens(Mode::Light, density).components.toolbar;
            let scale = density.scale();
            assert_eq!(dark, light, "spacing never differs by theme");
            assert_eq!(dark.gap, scale.gap);
            assert_eq!(dark.pad, scale.panel_pad);
            assert_eq!(dark.row, scale.row);
            assert!(
                space::SCALE.contains(&dark.gap),
                "the toolbar gap is a spacing token"
            );
            // The pad is large enough to hold the gap on both sides.
            assert!(dark.pad >= dark.gap);
        }
        let dense = tokens(Mode::Dark, Density::Dense).components.toolbar;
        let comfortable = tokens(Mode::Dark, Density::Comfortable).components.toolbar;
        assert!(dense.gap < comfortable.gap);
        assert!(dense.pad < comfortable.pad);
        assert!(dense.row < comfortable.row);
    }

    /// The guard: widget modules must not hard-code colours. Only this token
    /// file builds a colour from numbers; everything else reads a token.
    #[test]
    fn widget_modules_hard_code_no_colours() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let widget_modules = [
            "src/theme.rs",
            "src/type_scale.rs",
            "src/ui.rs",
            "src/panes.rs",
            "src/app.rs",
            "src/nodes.rs",
            "src/network.rs",
            "src/panels.rs",
            "src/icons.rs",
            "src/uishot.rs",
            "src/workbench.rs",
            "src/addons/ui.rs",
        ];
        let forbidden = [
            "Color32::from_rgb(",
            "Color32::from_rgba(",
            "Color32::from_rgba_unmultiplied(",
            "Color32::from_rgba_premultiplied(",
            "Color32::from_gray(",
            "Color32::from_hex(",
            "Color32::from_black_alpha(",
            "Color32::from_white_alpha(",
            "Color32::from_additive(",
            "Color32::from_luminance_alpha(",
            "Color32::from(0x",
            "Color32::WHITE",
            "Color32::BLACK",
            "Color32::GRAY",
            "Color32::DARK_GRAY",
            "Color32::LIGHT_GRAY",
            "Color32::RED",
            "Color32::GREEN",
            "Color32::BLUE",
            "Color32::YELLOW",
            "Rgba::from_rgb(",
            "Rgba::from_rgba(",
            "Rgba::from_black_alpha(",
            "Rgba::from_white_alpha(",
            "Rgba::WHITE",
            "Rgba::BLACK",
        ];
        let mut scanned = 0;
        let mut defects = Vec::new();
        for module in widget_modules {
            let path = root.join(module);
            if !path.exists() {
                continue;
            }
            scanned += 1;
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
            for (index, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                for needle in forbidden {
                    if code.contains(needle) {
                        defects.push(format!("{module}:{}: {needle}", index + 1));
                    }
                }
                // Hex literals written as strings, e.g. "#5C5CE0", are colours
                // in all but name.
                let bytes = code.as_bytes();
                for start in 0..bytes.len().saturating_sub(6) {
                    if bytes[start] == b'#'
                        && code[start + 1..]
                            .chars()
                            .take(6)
                            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_whitespace())
                    {
                        let tail = &code[start + 1..];
                        if tail.len() >= 6 && tail[..6].chars().all(|c| c.is_ascii_hexdigit()) {
                            defects.push(format!(
                                "{module}:{}: hex string literal {}",
                                index + 1,
                                &tail[..6]
                            ));
                        }
                    }
                }
            }
        }
        assert!(
            scanned >= 8,
            "the guard must scan the real widget modules, only found {scanned}"
        );
        assert!(
            defects.is_empty(),
            "hard-coded colours in widget modules (use tokens.rs):\n{}",
            defects.join("\n")
        );
    }

    #[test]
    fn default_overrides_equal_the_plain_tokens() {
        for mode in Mode::ALL {
            for density in Density::ALL {
                assert_eq!(
                    tokens_with(mode, density, &Overrides::default()),
                    tokens(mode, density)
                );
            }
        }
    }

    #[test]
    fn overrides_write_tier_two_and_tier_three_values() {
        for mode in Mode::ALL {
            for density in Density::ALL {
                let base = tokens(mode, density);
                let overrides = Overrides {
                    toolbar_gap: Some(9.0),
                    toolbar_pad: Some(15.0),
                    row_height: Some(32.0),
                    control_height: Some(34.0),
                    corner_radius: Some(10),
                    accent: Some([0xFF, 0xC8, 0x00]),
                    font_scale: Some(1.25),
                    ..Overrides::default()
                };
                let t = tokens_with(mode, density, &overrides);
                let tb = t.components.toolbar;
                // Toolbar gap and pad.
                assert_eq!(tb.gap, 9.0);
                assert_eq!(tb.pad, 15.0);
                assert_eq!(t.semantic.scale.gap, 9.0);
                assert_eq!(t.semantic.scale.panel_pad, 15.0);
                // Row height reaches every row token.
                assert_eq!(tb.row, 32.0);
                assert_eq!(t.components.table.row, 32.0);
                assert_eq!(t.components.property.row, 32.0);
                // Control height reaches every control height.
                assert_eq!(t.semantic.scale.control, 34.0);
                assert_eq!(t.components.button.height, 34.0);
                assert_eq!(t.components.input.height, 34.0);
                assert_eq!(t.components.select.height, 34.0);
                assert_eq!(t.components.segmented.height, 34.0);
                assert_eq!(t.components.checkbox.hit, 34.0);
                assert_eq!(t.components.radio.hit, 34.0);
                assert_eq!(t.components.switch.hit_h, 34.0);
                assert_eq!(t.components.slider.height, 34.0);
                assert_eq!(t.components.color.swatch, 34.0);
                // Corner radius: base, base + 2 for overlays, base + 4 for dialogs.
                assert_eq!(t.components.button.radius, 10);
                assert_eq!(t.components.input.radius, 10);
                assert_eq!(t.components.select.radius, 10);
                assert_eq!(t.components.segmented.radius, 10);
                assert_eq!(t.components.tabs.radius, 10);
                assert_eq!(t.components.color.radius, 10);
                assert_eq!(t.components.gradient.radius, 10);
                assert_eq!(t.components.badge.radius, 10);
                assert_eq!(t.components.checkbox.radius, 10);
                assert_eq!(t.components.kit.control, 10);
                assert_eq!(t.components.kit.overlay, 12);
                assert_eq!(t.components.flyout.radius, 12);
                assert_eq!(t.components.tooltip.radius, 12);
                assert_eq!(t.components.toast.radius, 12);
                assert_eq!(t.components.dialog.radius, 14);
                assert_eq!(t.components.drawer.radius, 14);
                assert_eq!(t.components.pill.radius, radius::FULL);
                assert_eq!(t.components.switch.radius, radius::FULL);
                assert_eq!(t.components.progress.radius, radius::FULL);
                // Accent family rebuilt from the chosen fill.
                assert_eq!(t.semantic.accent, rgb(0xFFC800));
                assert_eq!(t.semantic.selection, t.semantic.accent_wash);
                assert_eq!(t.semantic.focus_ring, t.semantic.accent_text);
                assert_eq!(t.components.button.primary.rest, rgb(0xFFC800));
                assert_ne!(t.semantic.accent_text, base.semantic.accent_text);
                // Font scale reaches every typography role.
                for role in TypeRole::ALL {
                    let before = base.type_scale.role(role);
                    let after = t.type_scale.role(role);
                    assert!(
                        after.size > before.size,
                        "{mode:?} {density:?} {role:?}: {} -> {}",
                        before.size,
                        after.size
                    );
                    assert!(after.line_height > before.line_height);
                    assert!(after.line_height >= after.size + 2.0);
                    assert_eq!(after.family, before.family);
                    assert_eq!(after.tracking, before.tracking);
                }
                // Untouched tokens are not disturbed.
                assert_eq!(t.semantic.canvas, base.semantic.canvas);
                assert_eq!(t.semantic.ink, base.semantic.ink);
                assert_eq!(
                    t.components.table.header_height,
                    base.components.table.header_height
                );
            }
        }
    }

    #[test]
    fn one_override_leaves_the_other_tokens_alone() {
        let base = tokens(Mode::Dark, Density::Dense);
        let gap = tokens_with(
            Mode::Dark,
            Density::Dense,
            &Overrides {
                toolbar_gap: Some(8.0),
                ..Overrides::default()
            },
        );
        assert_eq!(gap.components.toolbar.gap, 8.0);
        assert_eq!(gap.components.toolbar.pad, base.components.toolbar.pad);
        assert_eq!(gap.components.toolbar.row, base.components.toolbar.row);
        assert_eq!(gap.semantic.accent, base.semantic.accent);
        assert_eq!(gap.components.button.radius, base.components.button.radius);
        assert_eq!(gap.type_scale, base.type_scale);

        // The default accent skips the derivation and keeps the hand-tuned family.
        let same = tokens_with(
            Mode::Light,
            Density::Comfortable,
            &Overrides {
                accent: Some([ACCENT_FILL.r(), ACCENT_FILL.g(), ACCENT_FILL.b()]),
                ..Overrides::default()
            },
        );
        assert_eq!(same, tokens(Mode::Light, Density::Comfortable));
    }

    #[test]
    fn custom_accents_stay_legible_in_both_themes() {
        let accents: [[u8; 3]; 12] = [
            [0xFF, 0xC8, 0x00], // amber
            [0xFF, 0xFF, 0xFF], // white
            [0x00, 0x00, 0x00], // black
            [0x80, 0x80, 0x80], // mid grey
            [0x2E, 0x8B, 0x57], // green
            [0x00, 0x80, 0x80], // teal
            [0x1E, 0x90, 0xFF], // dodger blue
            [0xC9, 0x35, 0x3F], // red
            [0x8E, 0x44, 0xAD], // purple
            [0xFF, 0x69, 0xB4], // pink
            [0x7F, 0x7F, 0x00], // olive
            [0x5C, 0x5C, 0xE0], // the default
        ];
        for mode in Mode::ALL {
            for accent in accents {
                let t = tokens_with(
                    mode,
                    Density::Dense,
                    &Overrides {
                        accent: Some(accent),
                        ..Overrides::default()
                    },
                );
                let s = &t.semantic;
                let tag = format!("{mode:?} {accent:?}");
                assert_eq!(s.accent, Color32::from_rgb(accent[0], accent[1], accent[2]));
                for (name, bg) in [
                    ("canvas", s.canvas),
                    ("sunken", s.sunken),
                    ("surface", s.surface),
                    ("raised", s.raised),
                    ("overlay", s.overlay),
                    ("hover", s.hover),
                    ("pressed", s.pressed),
                    ("wash", s.accent_wash),
                ] {
                    let ratio = contrast(s.accent_text, bg);
                    assert!(ratio >= 4.5, "{tag}: accent_text on {name} is {ratio:.2}:1");
                }
                let on_fill = contrast(s.on_accent, s.accent);
                assert!(
                    on_fill >= 4.5,
                    "{tag}: on_accent on the fill is {on_fill:.2}:1"
                );
                let destructive = contrast(t.components.button.destructive.ink, DANGER_FILL);
                assert!(
                    destructive >= 4.5,
                    "{tag}: destructive ink on DANGER_FILL is {destructive:.2}:1"
                );
            }
        }
    }
}

#[cfg(test)]
mod style_tests {
    use super::*;

    #[test]
    fn border_weight_is_optional_and_clamped() {
        assert_eq!(tokens(Mode::Dark, Density::Dense).border, stroke::HAIRLINE);
        for (weight, expected) in [(0.5, 1.0), (1.0, 1.0), (2.0, 2.0), (3.0, 3.0), (9.0, 3.0)] {
            let t = tokens_with(
                Mode::Dark,
                Density::Dense,
                &Overrides {
                    border_weight: Some(weight),
                    ..Overrides::default()
                },
            );
            assert_eq!(t.border, expected, "weight {weight}");
        }
    }

    #[test]
    fn status_overrides_keep_every_ink_legible_on_every_surface() {
        let picks: [[u8; 3]; 8] = [
            [0xFF, 0xC8, 0x00], // amber
            [0xFF, 0xFF, 0xFF], // white
            [0x00, 0x00, 0x00], // black
            [0x80, 0x80, 0x80], // mid grey
            [0x22, 0xAA, 0x66], // green
            [0xDD, 0x33, 0x44], // red
            [0x33, 0x88, 0xDD], // blue
            [0x7F, 0x7F, 0x00], // olive
        ];
        for mode in Mode::ALL {
            for pick in picks {
                let t = tokens_with(
                    mode,
                    Density::Dense,
                    &Overrides {
                        success: Some(pick),
                        warning: Some(pick),
                        danger: Some(pick),
                        info: Some(pick),
                        ..Overrides::default()
                    },
                );
                let s = &t.semantic;
                let tag = format!("{mode:?} {pick:?}");
                for (name, status) in [
                    ("success", s.success),
                    ("warning", s.warning),
                    ("danger", s.danger),
                    ("info", s.info),
                ] {
                    assert_eq!(
                        status.line,
                        Color32::from_rgb(pick[0], pick[1], pick[2]),
                        "{tag}: {name} keeps the picked hue as its line"
                    );
                    for (surface_name, bg) in [
                        ("canvas", s.canvas),
                        ("sunken", s.sunken),
                        ("surface", s.surface),
                        ("raised", s.raised),
                        ("overlay", s.overlay),
                        ("hover", s.hover),
                        ("pressed", s.pressed),
                        ("wash", status.wash),
                    ] {
                        let ratio = contrast(status.ink, bg);
                        assert!(
                            ratio >= 4.5,
                            "{tag}: {name} ink on {surface_name} is {ratio:.2}:1"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn button_styles_restyle_only_the_primary_button() {
        for mode in Mode::ALL {
            let base = tokens(mode, Density::Dense);
            for style in ButtonStyle::ALL {
                let t = tokens_with(
                    mode,
                    Density::Dense,
                    &Overrides {
                        button_style: style,
                        ..Overrides::default()
                    },
                );
                let s = &t.semantic;
                assert_eq!(t.button_style, style);
                assert_eq!(
                    style.index(),
                    ButtonStyle::from_index(style.index()).index()
                );
                assert_eq!(
                    t.components.button.secondary,
                    base.components.button.secondary
                );
                assert_eq!(
                    t.components.button.destructive,
                    base.components.button.destructive
                );
                let primary = t.components.button.primary;
                match style {
                    ButtonStyle::Solid => {
                        assert_eq!(primary, base.components.button.primary);
                    }
                    ButtonStyle::Outline => {
                        assert_eq!(primary.rest, s.raised);
                        assert_eq!(primary.hover, s.hover);
                        assert_eq!(primary.active, s.pressed);
                        assert_eq!(primary.ink, s.accent_text);
                    }
                    ButtonStyle::Soft => {
                        assert_eq!(primary.rest, s.accent_wash);
                        assert_eq!(primary.ink, s.accent_text);
                        assert_ne!(primary.hover, primary.rest);
                        assert_ne!(primary.active, primary.hover);
                    }
                }
                for (state, fill) in [
                    ("rest", primary.rest),
                    ("hover", primary.hover),
                    ("active", primary.active),
                ] {
                    assert!(
                        contrast(primary.ink, fill) >= 4.5,
                        "{mode:?} {style:?} {state}: primary ink contrast"
                    );
                }
            }
        }
    }

    #[test]
    fn tag_styles_restyle_every_badge_and_pill_tone() {
        for mode in Mode::ALL {
            let base = tokens(mode, Density::Dense);
            let plain = tokens_with(
                mode,
                Density::Dense,
                &Overrides {
                    corner_radius: Some(8),
                    accent: Some([0xE8, 0xB8, 0x4B]),
                    ..Overrides::default()
                },
            );
            let s = &plain.semantic;
            // Soft is the default: the badge and pill tones stay as built.
            assert_eq!(
                plain.components.badge,
                tokens_with(
                    mode,
                    Density::Dense,
                    &Overrides {
                        corner_radius: Some(8),
                        accent: Some([0xE8, 0xB8, 0x4B]),
                        tag_style: TagStyle::Soft,
                        ..Overrides::default()
                    },
                )
                .components
                .badge
            );
            for style in [TagStyle::Solid, TagStyle::Outline] {
                let t = tokens_with(
                    mode,
                    Density::Dense,
                    &Overrides {
                        corner_radius: Some(8),
                        accent: Some([0xE8, 0xB8, 0x4B]),
                        tag_style: style,
                        ..Overrides::default()
                    },
                );
                let b = &t.components.badge;
                let pairs = [
                    ("neutral", b.neutral, base.components.badge.neutral),
                    ("accent", b.accent, plain.components.badge.accent),
                    ("success", b.success, base.components.badge.success),
                    ("warning", b.warning, base.components.badge.warning),
                    ("danger", b.danger, base.components.badge.danger),
                    ("info", b.info, base.components.badge.info),
                    (
                        "pill neutral",
                        t.components.pill.neutral,
                        base.components.pill.neutral,
                    ),
                    (
                        "pill accent",
                        t.components.pill.accent,
                        plain.components.pill.accent,
                    ),
                ];
                for (name, tone, original) in pairs {
                    match style {
                        TagStyle::Solid => {
                            assert_eq!(tone.wash, original.ink, "{mode:?} {name}: solid wash");
                            assert_eq!(tone.line, original.ink, "{mode:?} {name}: solid line");
                            assert_eq!(tone.ink, s.canvas, "{mode:?} {name}: solid ink");
                        }
                        TagStyle::Outline => {
                            assert_eq!(tone.wash, s.surface, "{mode:?} {name}: outline wash");
                            assert_eq!(tone.ink, original.ink, "{mode:?} {name}: outline ink");
                            assert_eq!(tone.line, original.line, "{mode:?} {name}: outline line");
                        }
                        TagStyle::Soft => {}
                    }
                    let ratio = contrast(tone.ink, tone.wash);
                    assert!(
                        ratio >= 4.5,
                        "{mode:?} {style:?} {name}: tag contrast is {ratio:.2}:1"
                    );
                }
            }
        }
    }

    #[test]
    fn panel_header_styles_set_fill_and_rule() {
        let base = tokens(Mode::Dark, Density::Dense);
        assert_eq!(base.components.header.fill, base.semantic.sunken);
        assert_eq!(base.components.header.rule, base.semantic.border_subtle);
        let rule = tokens_with(
            Mode::Light,
            Density::Dense,
            &Overrides {
                panel_header_style: PanelHeaderStyle::Rule,
                ..Overrides::default()
            },
        );
        assert_eq!(rule.components.header.fill, Color32::TRANSPARENT);
        assert_eq!(
            rule.components.header.rule,
            tokens(Mode::Light, Density::Dense).semantic.border_subtle
        );
        let plain = tokens_with(
            Mode::Dark,
            Density::Dense,
            &Overrides {
                panel_header_style: PanelHeaderStyle::Plain,
                ..Overrides::default()
            },
        );
        assert_eq!(plain.components.header.fill, Color32::TRANSPARENT);
        assert_eq!(plain.components.header.rule, Color32::TRANSPARENT);
        for style in PanelHeaderStyle::ALL {
            assert_eq!(
                style.index(),
                PanelHeaderStyle::from_index(style.index()).index()
            );
            assert!(PanelHeaderStyle::from_index(style.index()).is_default() == style.is_default());
        }
    }

    #[test]
    fn style_enums_map_indexes_and_labels() {
        for (index, style) in ButtonStyle::ALL.iter().enumerate() {
            assert_eq!(style.index(), index);
            assert_eq!(ButtonStyle::from_index(index), *style);
            assert!(!style.label().is_empty());
        }
        for (index, style) in ToggleStyle::ALL.iter().enumerate() {
            assert_eq!(style.index(), index);
            assert_eq!(ToggleStyle::from_index(index), *style);
            assert!(!style.label().is_empty());
        }
        for (index, style) in TagStyle::ALL.iter().enumerate() {
            assert_eq!(style.index(), index);
            assert_eq!(TagStyle::from_index(index), *style);
            assert!(!style.label().is_empty());
        }
        assert_eq!(ButtonStyle::from_index(99), ButtonStyle::Solid);
        assert_eq!(TagStyle::from_index(99), TagStyle::Soft);
    }
}
