//! Stream's theme: a thin adapter from the three-tier token engine
//! (`src/tokens.rs`) to egui and the shared OpenCodePers UI kit.
//!
//! The kit still supplies the composable widgets and sets the egui style. Its
//! palette is replaced with Stream's Tier 2 semantic roles and its density
//! follows Stream's own density scale, so kit widgets and Stream primitives
//! share one set of colours, spacing, radii and control heights. Widget code
//! reads helpers from this module; no widget builds a colour itself.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Rect, Stroke, TextStyle, Vec2};
use opencodepers_ui::{
    Density as KitDensity, MenuItem, Mode as KitMode, NumberInput, Palette, STREAM, Slider, Theme,
    tokens::mix as kit_mix,
};

use crate::tokens::{self, TypeFamily, TypeRole};
pub use crate::tokens::{Density, Mode};
use crate::type_scale;
pub use egui::epaint::Shadow;

// ---- theme switch -----------------------------------------------------------

/// The editor starts in the dark theme.
static DARK: AtomicBool = AtomicBool::new(true);

/// Stream's workstation density: dense by default.
const DENSITY: Density = Density::Dense;

/// Whole-app density override. The workbench density switch and the
/// `--density` CLI flag use it; normal panels stay dense.
static COMFORTABLE: AtomicBool = AtomicBool::new(false);

pub fn density() -> Density {
    if COMFORTABLE.load(Ordering::Relaxed) {
        Density::Comfortable
    } else {
        DENSITY
    }
}

pub fn set_density(density: Density) {
    COMFORTABLE.store(density == Density::Comfortable, Ordering::Relaxed);
}

pub fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

pub fn set_dark(on: bool) {
    DARK.store(on, Ordering::Relaxed);
}

pub fn toggle() {
    DARK.store(!dark(), Ordering::Relaxed);
}

pub fn mode() -> Mode {
    if dark() { Mode::Dark } else { Mode::Light }
}

/// The kit density that matches a Stream density step. Stream's dense step is
/// the kit's Compact metrics (22 px controls); comfortable matches directly.
pub fn kit_density(density: Density) -> KitDensity {
    match density {
        Density::Dense => KitDensity::Compact,
        Density::Comfortable => KitDensity::Comfortable,
    }
}

pub fn stream_density(density: KitDensity) -> Density {
    match density {
        KitDensity::Comfortable => Density::Comfortable,
        KitDensity::Dense | KitDensity::Compact => Density::Dense,
    }
}

/// All three token tiers for the active mode, density and live settings.
pub fn tokens() -> tokens::Tokens {
    tokens::tokens_with(mode(), density(), &crate::settings::overrides())
}

/// Height of the kit segmented bar at a density: the kit pads its control
/// height by 0.6 of the horizontal pad on the top and the bottom.
pub fn segmented_height(scale: tokens::DensityScale) -> f32 {
    scale.control + 2.0 * (scale.pad_x * 0.6).round()
}

/// True when the mode installed on the spot's egui context is dark. A kit
/// theme scope can differ from the process-wide switch.
pub fn dark_for(ui: &egui::Ui) -> bool {
    let theme = <egui::Context as opencodepers_ui::ThemeExt>::theme(ui.ctx());
    matches!(theme.mode, KitMode::Dark)
}

/// The density installed on the spot's egui context.
pub fn density_for(ui: &egui::Ui) -> Density {
    let theme = <egui::Context as opencodepers_ui::ThemeExt>::theme(ui.ctx());
    stream_density(theme.density)
}

/// Tokens for the mode and density installed on the spot's egui context. A
/// density scope from the kit changes both for our primitives as well. Live
/// settings overrides apply on top.
pub fn tokens_for(ui: &egui::Ui) -> tokens::Tokens {
    let theme = <egui::Context as opencodepers_ui::ThemeExt>::theme(ui.ctx());
    let mode = match theme.mode {
        KitMode::Dark => Mode::Dark,
        KitMode::Light => Mode::Light,
    };
    // `apply_with_overrides` stores the overrides it installed on the context;
    // a context painted with explicit tokens keeps them even when the saved
    // settings differ (tests and shots).
    let overrides = ui
        .ctx()
        .data(|data| data.get_temp::<tokens::Overrides>(egui::Id::new("stream.theme-overrides")))
        .unwrap_or_else(crate::settings::overrides);
    tokens::tokens_with(mode, stream_density(theme.density), &overrides)
}

/// The kit palette built from Stream's Tier 2 semantic roles.
pub fn kit_palette(semantic: &tokens::Semantic) -> Palette {
    let s = semantic;
    Palette {
        canvas: s.canvas,
        surface: s.surface,
        control: s.raised,
        control_hover: s.hover,
        control_active: s.pressed,
        well: s.sunken,
        overlay: s.overlay,
        border: s.border_subtle,
        border_strong: s.border_strong,
        text: s.ink,
        text_muted: s.ink_secondary,
        text_faint: s.ink_muted,
        accent: s.accent,
        accent_hover: s.accent_hover,
        accent_active: s.accent_pressed,
        // The destructive fill is a fixed dark red, so its label stays white
        // for every accent choice (a light accent turns `on_accent` black).
        on_danger: tokens::rgb(0xFFFFFF),
        on_accent: s.on_accent,
        accent_soft: s.accent_wash,
        accent_text: s.accent_text,
        danger: tokens::DANGER_FILL,
        danger_hover: tokens::shade(tokens::DANGER_FILL, 0.12),
        danger_active: tokens::shade(tokens::DANGER_FILL, 0.24),
    }
}

/// The kit theme for a mode and Stream density, carrying Stream's palette
/// and the live settings: control height, pad, gap, panel pad and font scale
/// move the kit metrics; the accent and radius family come from the tokens.
pub fn kit_theme_for(mode: Mode, density: Density) -> Theme {
    let overrides = crate::settings::overrides();
    let resolved = tokens::tokens_with(mode, density, &overrides);
    kit_theme_from(mode, density, &resolved, &overrides)
}

/// Build the kit theme from already resolved tokens and overrides. Every kit
/// widget reads its control and overlay corner radius from this theme, so the
/// installed theme and the resolved tokens cannot drift apart.
fn kit_theme_from(
    mode: Mode,
    density: Density,
    resolved: &tokens::Tokens,
    overrides: &tokens::Overrides,
) -> Theme {
    let kit_mode = match mode {
        Mode::Dark => KitMode::Dark,
        Mode::Light => KitMode::Light,
    };
    let mut theme = Theme::new(STREAM, kit_mode, kit_density(density));
    theme.palette = kit_palette(&resolved.semantic);
    let scale = resolved.semantic.scale;
    let font_scale = overrides.font_scale.unwrap_or(1.0).clamp(0.75, 1.5);
    theme.metrics.control = scale.control;
    theme.metrics.pad = scale.pad_x;
    theme.metrics.gap = scale.gap;
    theme.metrics.panel_pad = scale.panel_pad;
    // Icons follow the font scale (clamped inside the control height) so kit
    // icon buttons, list rows, steppers and banners match Stream's own icons.
    theme.metrics.icon = scale.icon;
    theme.metrics.font *= font_scale;
    theme.metrics.font_small *= font_scale;
    let kit = resolved.components.kit;
    theme.with_radius(kit.control, kit.overlay)
}

/// The kit theme Stream installs for the active mode and density.
pub fn kit_theme() -> Theme {
    kit_theme_for(mode(), density())
}

/// The active palette from the installed kit theme.
pub fn palette() -> Palette {
    kit_theme().palette
}

// ---- Tier 2 colour helpers ---------------------------------------------------

fn sem() -> tokens::Semantic {
    tokens().semantic
}

pub fn bg_canvas() -> Color32 {
    sem().canvas
}
pub fn bg_surface() -> Color32 {
    sem().surface
}
pub fn bg_raised() -> Color32 {
    sem().raised
}
pub fn bg_overlay() -> Color32 {
    sem().overlay
}
pub fn bg_sunken() -> Color32 {
    sem().sunken
}
pub fn bg_hover() -> Color32 {
    sem().hover
}
pub fn bg_pressed() -> Color32 {
    sem().pressed
}
pub fn border_subtle() -> Color32 {
    sem().border_subtle
}
pub fn border_strong() -> Color32 {
    sem().border_strong
}
pub fn text_primary() -> Color32 {
    sem().ink
}
pub fn text_secondary() -> Color32 {
    sem().ink_secondary
}
pub fn text_muted() -> Color32 {
    sem().ink_muted
}
pub fn text_disabled() -> Color32 {
    sem().ink_disabled
}

/// The one accent: focus, selection, active mode, playhead and primary action.
pub fn accent() -> Color32 {
    sem().accent
}
/// Accent used as text or a thin line on a panel surface.
pub fn accent_text() -> Color32 {
    sem().accent_text
}
/// Text and icons painted on top of a filled accent control.
pub fn on_accent() -> Color32 {
    sem().on_accent
}
pub fn accent_faint() -> Color32 {
    sem().accent_wash
}
pub fn focus() -> Color32 {
    sem().focus_ring
}
pub fn selection() -> Color32 {
    sem().selection
}
/// Hover shade of a filled accent control.
pub fn accent_hover() -> Color32 {
    sem().accent_hover
}
/// Pressed shade of a filled accent control.
pub fn accent_pressed() -> Color32 {
    sem().accent_pressed
}

// ---- semantic status pairs (text on matching wash) --------------------------

pub fn up() -> Color32 {
    sem().success.ink
}
pub fn up_faint() -> Color32 {
    sem().success.wash
}
pub fn down() -> Color32 {
    sem().danger.ink
}
pub fn down_faint() -> Color32 {
    sem().danger.wash
}
pub fn warning() -> Color32 {
    sem().warning.ink
}
pub fn warning_faint() -> Color32 {
    sem().warning.wash
}
pub fn info() -> Color32 {
    sem().info.ink
}
pub fn info_faint() -> Color32 {
    sem().info.wash
}

/// One Full Spectrum category/data hue: `ink` for text and lines, `wash` for
/// a chip or pill background. Out-of-range indices wrap.
pub fn spectrum(index: usize) -> tokens::Spectrum {
    let spectrum = sem().spectrum;
    spectrum[index % spectrum.len()]
}

/// A computed alpha of a semantic colour (overlays, focus washes, guides).
pub fn alpha(color: Color32, alpha: u8) -> Color32 {
    tokens::alpha(color, alpha)
}

/// Scene-data colour (0..1 linear RGB) to a palette-independent 8-bit colour.
pub fn srgb(color: [f32; 3]) -> Color32 {
    tokens::srgb(color)
}

/// The identity tint for `Painter::image`: the texture draws unchanged.
pub fn tint() -> Color32 {
    tokens::TINT
}

// ---- shape and size tokens ---------------------------------------------------

/// Radii: xs 2 (bars, keyframes), sm 4 (controls, tabs), md 6 (menus, nodes),
/// lg 8 (panels, dialogs).
pub const SHAPE_XS: u8 = tokens::radius::XS;
pub const SHAPE_S: u8 = tokens::radius::SM;
pub const SHAPE_M: u8 = tokens::radius::MD;
pub const SHAPE_L: u8 = tokens::radius::LG;
pub const SHAPE_XL: u8 = tokens::radius::LG;

/// Below this inspector width, parameter captions stack above their controls.
pub const COMPACT_INSPECTOR_WIDTH: f32 = 220.0;

/// Width of the Parameters pane in the dock.
pub const PARAMS_WIDTH: f32 = 300.0;

/// Width of the docs detail pane (DOP, COP, VOP, ...) in the dock.
pub const DETAIL_WIDTH: f32 = 380.0;

/// Rows of workstation chrome at dense density, before the font scale. The
/// installed heights are `components.bars` (density delta plus font scale,
/// clamped against content).
#[allow(dead_code)]
pub const MENU_HEIGHT: f32 = tokens::BAR_DENSE.menu;
#[allow(dead_code)]
pub const SHELF_TABS_HEIGHT: f32 = tokens::BAR_DENSE.shelf_tabs;
#[allow(dead_code)]
pub const SHELF_HEIGHT: f32 = tokens::BAR_DENSE.shelf;
#[allow(dead_code)]
pub const TOOLBAR_HEIGHT: f32 = tokens::BAR_DENSE.toolbar;
#[allow(dead_code)]
pub const STATUS_HEIGHT: f32 = tokens::BAR_DENSE.status;
#[allow(dead_code)]
pub const TIMELINE_HEIGHT: f32 = tokens::BAR_DENSE.timeline;

/// Dense and comfortable control heights from the token scale.
pub const ROW_DENSE: f32 = tokens::DENSE.control;
pub const ROW_COMFORTABLE: f32 = tokens::COMFORTABLE.control;

// ---- type scale -------------------------------------------------------------

/// Dense type sizes, for callers that build a scaled size by hand. Role
/// fonts come from `type_scale.rs` and follow the active density.
pub const FONT_DISPLAY: f32 = tokens::TYPE_DENSE.display.size;
pub const FONT_TITLE: f32 = tokens::TYPE_DENSE.title.size;
pub const FONT_HEADING: f32 = tokens::TYPE_DENSE.heading.size;
pub const FONT_BODY: f32 = tokens::TYPE_DENSE.body.size;
pub const FONT_SMALL: f32 = tokens::TYPE_DENSE.caption.size;
pub const FONT_CAPTION: f32 = tokens::TYPE_DENSE.section.size;
pub const FONT_MONO: f32 = tokens::TYPE_DENSE.code.size;

fn family(family: TypeFamily) -> FontFamily {
    FontFamily::Name(type_scale::family_name(family).into())
}

/// Font scale installed by the last `apply_with_overrides` call, as f32 bits.
/// The raw `regular`/`medium`/`semibold`/`mono` helpers read it so text that
/// does not use a type role (menu labels, shelf tabs, tool captions, canvas
/// code) follows the same font-scale setting as the roles.
static RAW_FONT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000);

fn raw_size(size: f32) -> f32 {
    let factor = f32::from_bits(RAW_FONT.load(Ordering::Relaxed)).clamp(0.75, 1.5);
    if (factor - 1.0).abs() < 0.001 {
        size
    } else {
        ((size * factor) * 2.0).round() / 2.0
    }
}

/// Source Sans 3 Regular at a caller-chosen size (scaled scene text, icons).
pub fn regular(size: f32) -> FontId {
    FontId::new(raw_size(size), family(TypeFamily::Sans))
}

/// Source Sans 3 Medium at a caller-chosen size.
pub fn medium(size: f32) -> FontId {
    FontId::new(raw_size(size), family(TypeFamily::SansMedium))
}

/// Source Sans 3 Semibold at a caller-chosen size.
pub fn semibold(size: f32) -> FontId {
    FontId::new(raw_size(size), family(TypeFamily::SansSemibold))
}

/// Stream bundles Regular, Medium and Semibold Source Sans 3 faces; bold maps
/// to Semibold.
pub fn bold(size: f32) -> FontId {
    semibold(size)
}

/// Code and path face: JetBrains Mono at a caller-chosen size. For numbers
/// use `data()`; for prose use `regular()`.
pub fn mono(size: f32) -> FontId {
    FontId::new(raw_size(size), family(TypeFamily::Mono))
}

/// Role font from the type scale at the active density.
fn role(role: TypeRole) -> FontId {
    type_scale::font(role)
}

pub fn display() -> FontId {
    role(TypeRole::Display)
}

/// Window, dialog and specimen titles: Source Sans 3 Semibold, title role.
pub fn headline_small() -> FontId {
    role(TypeRole::Title)
}

pub fn title_medium() -> FontId {
    role(TypeRole::Title)
}

/// Section and card headings: Source Sans 3 Semibold, heading role.
pub fn title_small() -> FontId {
    role(TypeRole::Heading)
}

pub fn body_medium() -> FontId {
    role(TypeRole::Body)
}

pub fn body_small() -> FontId {
    role(TypeRole::Caption)
}

pub fn label_large() -> FontId {
    role(TypeRole::Label)
}

pub fn label_medium() -> FontId {
    role(TypeRole::Label)
}

/// Compact section labels: Source Sans 3 Semibold, section role.
pub fn label_small() -> FontId {
    role(TypeRole::Section)
}

/// Small micro-UI readouts (counts, keys, badges): Inter Medium, tabular.
pub fn micro() -> FontId {
    role(TypeRole::Micro)
}

/// Numbers, table cells and data values: Inter Regular with tabular digits.
pub fn data() -> FontId {
    role(TypeRole::Data)
}

/// Emphasised numbers and totals: Inter SemiBold with tabular digits.
pub fn data_strong() -> FontId {
    role(TypeRole::DataStrong)
}

/// Code, paths and expressions: JetBrains Mono.
pub fn code() -> FontId {
    role(TypeRole::Code)
}

/// Alias for the numeric data face kept for existing call sites.
pub fn readout() -> FontId {
    data()
}

// ---- helpers ----------------------------------------------------------------

/// Linear (gamma space) mix of two colours, from the token engine.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    kit_mix(a, b, t)
}

pub fn elevation2() -> Shadow {
    sem().elevations.flyout
}

pub fn elevation3() -> Shadow {
    sem().elevations.dialog
}

/// Installs the kit theme with Stream's palette and fonts, then applies the
/// editor-only style geometry the kit does not own.
pub fn apply(ctx: &egui::Context) {
    apply_for(ctx, mode(), density());
}

/// Installs the Stream theme for an explicit mode and density, without
/// touching the process-wide switch. Offscreen tests and shots use it to
/// render every combination side by side.
pub fn apply_for(ctx: &egui::Context, mode: Mode, density: Density) {
    let overrides = crate::settings::overrides();
    apply_with_overrides(ctx, mode, density, &overrides);
}

/// Installs the Stream theme for explicit overrides without reading or
/// changing the saved settings. Offscreen tests paint one token set per
/// context with it (radius 0..16, font scale 75..150 %).
pub fn apply_with_overrides(
    ctx: &egui::Context,
    mode: Mode,
    density: Density,
    overrides: &tokens::Overrides,
) {
    let resolved = tokens::tokens_with(mode, density, overrides);
    let theme = kit_theme_from(mode, density, &resolved, overrides);
    RAW_FONT.store(resolved.font_scale.to_bits(), Ordering::Relaxed);
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::new("stream.theme-overrides"), *overrides);
    });
    opencodepers_ui::install(ctx, &theme);
    // The kit installs its own faces once; install Stream's bundled Source
    // Sans 3, tabular Inter and JetBrains Mono after it so they take over.
    type_scale::install(ctx);
    let semantic = theme.palette;
    let elevated = resolved.semantic;
    let control_radius = resolved.components.kit.control;
    let overlay_radius = resolved.components.kit.overlay;
    let role_font = |r: TypeRole| type_scale::font_for(&resolved.type_scale.role(r));
    // Raw egui text (labels, tooltips, popups, plots) follows the role scale.
    ctx.all_styles_mut(|style| {
        style
            .text_styles
            .insert(TextStyle::Body, role_font(TypeRole::Body));
        style
            .text_styles
            .insert(TextStyle::Button, role_font(TypeRole::Label));
        style
            .text_styles
            .insert(TextStyle::Small, role_font(TypeRole::Caption));
        style
            .text_styles
            .insert(TextStyle::Heading, role_font(TypeRole::Title));
        style
            .text_styles
            .insert(TextStyle::Monospace, role_font(TypeRole::Code));
        style.spacing.combo_width = 130.0;
        style.spacing.slider_width = 120.0;
        style.spacing.indent = tokens::space::S5;
        style.spacing.menu_margin = Margin::same(tokens::space::S2.round() as i8);
        // Keep egui's own visuals on the same semantic roles as the kit so no
        // popup, tooltip or menu falls back to an unstyled default.
        let visuals = &mut style.visuals;
        visuals.panel_fill = semantic.surface;
        visuals.window_fill = semantic.overlay;
        visuals.window_stroke = Stroke::new(tokens::stroke::HAIRLINE, semantic.border_strong);
        visuals.window_corner_radius = CornerRadius::same(overlay_radius);
        visuals.menu_corner_radius = CornerRadius::same(overlay_radius);
        for widget in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.corner_radius = CornerRadius::same(control_radius);
        }
        visuals.extreme_bg_color = elevated.sunken;
        visuals.faint_bg_color = elevated.surface;
        visuals.warn_fg_color = elevated.warning.ink;
        visuals.error_fg_color = elevated.danger.ink;
        visuals.hyperlink_color = semantic.accent_text;
        visuals.selection.bg_fill = elevated.accent_wash;
        visuals.selection.stroke = Stroke::new(tokens::stroke::HAIRLINE, semantic.accent_text);
        visuals.popup_shadow = elevated.elevations.flyout;
        visuals.window_shadow = elevated.elevations.dialog;
    });
}

// ---- local helpers the kit does not provide ---------------------------------

/// Selectable chip used for node-family filters and mode toggles. It reads
/// the segmented and badge component tokens.
pub fn chip(ui: &mut egui::Ui, text: &str, selected: bool) -> bool {
    let t = tokens_for(ui);
    let s = &t.components.segmented;
    let fg = if selected {
        s.selected_ink
    } else {
        theme_text_muted(&t)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), label_medium(), fg);
    let size = egui::vec2((galley.size().x + 16.0).max(36.0), ROW_DENSE);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if selected {
        t.semantic.selection
    } else if response.is_pointer_button_down_on() {
        t.semantic.pressed
    } else if response.hovered() {
        t.semantic.hover
    } else {
        Color32::TRANSPARENT
    };
    let outline = if response.has_focus() {
        Stroke::new(t.semantic.scale.focus_ring, s.focus_ring)
    } else if selected {
        Stroke::new(tokens::stroke::HAIRLINE, t.semantic.accent_text)
    } else {
        Stroke::NONE
    };
    let painter = ui.painter().clone();
    painter.rect(
        rect,
        CornerRadius::same(s.radius),
        fill,
        outline,
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.center() - galley.size() * 0.5, galley, fg);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn theme_text_muted(t: &tokens::Tokens) -> Color32 {
    t.semantic.ink_muted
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

/// Section header: Inter Medium, upper case, with letter spacing (the
/// `overline` role).
pub fn overline(ui: &mut egui::Ui, text: &str) {
    ui.add_space(tokens::space::S1);
    let color = ui
        .scope(|ui| {
            let t = tokens_for(ui);
            t.semantic.ink_muted
        })
        .inner;
    ui.label(crate::type_scale::rich(TypeRole::Overline, text).color(color));
}

pub fn divider(ui: &mut egui::Ui) {
    ui.add_space(tokens::space::S2);
    let color = tokens_for(ui).semantic.border_subtle;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(width, tokens::stroke::HAIRLINE),
        egui::Sense::hover(),
    );
    let snapped = Rect::from_min_max(
        egui::pos2(rect.min.x.round(), (rect.min.y + 0.5).floor()),
        egui::pos2(
            rect.max.x.round(),
            (rect.min.y + 0.5).floor() + tokens::stroke::HAIRLINE,
        ),
    );
    ui.painter()
        .rect_filled(snapped, CornerRadius::same(0), color);
    ui.add_space(tokens::space::S3);
}

/// Raised menu surface for Stream's own floating popups. Menu rows themselves
/// use the kit's `MenuItem`.
pub fn menu_surface<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let t = tokens_for(ui);
    let f = &t.components.flyout;
    egui::Frame::new()
        .fill(f.fill)
        .stroke(Stroke::new(tokens::stroke::HAIRLINE, f.border))
        .corner_radius(CornerRadius::same(f.radius))
        .inner_margin(Margin::same(tokens::space::S2.round() as i8))
        .shadow(f.shadow)
        .show(ui, add)
        .inner
}

/// Kit menu row with an optional trailing shortcut.
/// A compact segmented switch sized for the menu bar. The kit segmented
/// control carries the full control height plus its well padding; inside a
/// 24 px menu bar that would push the bar 10 px taller than its token. This
/// two-or-more segment switch draws at the bar's inner height with the same
/// palette and radius so the menu bar keeps its 24 px dense height.
pub fn compact_segmented(
    ui: &mut egui::Ui,
    value: &mut usize,
    options: &[&str],
    height: f32,
) -> bool {
    let t = tokens_for(ui);
    let s = &t.components.segmented;
    let height = height.clamp(16.0, 64.0);
    let font = label_medium();
    let pad = 2.0_f32;
    let inner_h = (height - pad * 2.0).max(10.0);
    let text_pad = 10.0_f32;
    let widths: Vec<f32> = options
        .iter()
        .map(|label| {
            let galley =
                ui.painter()
                    .layout_no_wrap((*label).to_owned(), font.clone(), s.segment_ink);
            (galley.size().x + text_pad * 2.0).max(38.0)
        })
        .collect();
    let width: f32 = widths.iter().sum::<f32>() + pad * 2.0;
    let (bar, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let radius = egui::CornerRadius::same(s.radius);
    ui.painter().rect(
        bar,
        radius,
        s.track,
        egui::Stroke::new(1.0, s.border),
        egui::StrokeKind::Inside,
    );
    let mut x = bar.left() + pad;
    let mut before = *value;
    for (index, label) in options.iter().enumerate() {
        let w = widths[index];
        let rect =
            egui::Rect::from_min_size(egui::pos2(x, bar.top() + pad), egui::vec2(w, inner_h));
        x += w;
        let response = ui.interact(
            rect,
            ui.id().with(("compact-segmented", label, index)),
            egui::Sense::click(),
        );
        if response.clicked() {
            *value = index;
        }
        let selected = *value == index;
        let fill = if selected {
            s.selected_fill
        } else if response.hovered() || response.is_pointer_button_down_on() {
            s.segment_hover
        } else {
            egui::Color32::TRANSPARENT
        };
        if fill != egui::Color32::TRANSPARENT {
            ui.painter().rect_filled(
                rect,
                egui::CornerRadius::same(s.radius.saturating_sub(1)),
                fill,
            );
        }
        if selected && s.selected_border != egui::Color32::TRANSPARENT {
            ui.painter().rect_stroke(
                rect,
                egui::CornerRadius::same(s.radius.saturating_sub(1)),
                egui::Stroke::new(tokens::stroke::HAIRLINE, s.selected_border),
                egui::StrokeKind::Inside,
            );
        }
        let ink = if selected {
            s.selected_ink
        } else {
            s.segment_ink
        };
        let galley = ui
            .painter()
            .layout_no_wrap((*label).to_owned(), font.clone(), ink);
        ui.painter().galley(
            egui::pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            ink,
        );
    }
    *value != before
}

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
    let t = tokens_for(ui);
    let c = &t.components.button;
    let size = c.height;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let painter = ui.painter().clone();

    if filled {
        let fill = if pressed {
            c.primary.active
        } else if hovered {
            c.primary.hover
        } else {
            c.primary.rest
        };
        painter.rect_filled(rect, CornerRadius::same(c.radius), fill);
    } else {
        let fill = if pressed {
            c.ghost.active
        } else if hovered {
            c.ghost.hover
        } else {
            c.ghost.rest
        };
        if fill != Color32::TRANSPARENT {
            painter.rect_filled(rect, CornerRadius::same(c.radius), fill);
        }
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            CornerRadius::same(c.radius),
            Stroke::new(t.semantic.scale.focus_ring, c.focus_ring),
            egui::StrokeKind::Inside,
        );
    }

    let glyph = (size * 0.6 * t.font_scale)
        .round()
        .clamp(8.0, (size - 6.0).max(8.0));
    crate::icons::paint(
        &painter,
        Rect::from_center_size(rect.center(), Vec2::splat(glyph)),
        icon.icon(),
        if filled {
            c.primary.ink
        } else if hovered {
            t.semantic.ink
        } else {
            c.ghost.ink
        },
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Node-family signal built from the Full Spectrum category hues.
pub fn category_accent(category: crate::nodes::Category) -> Color32 {
    let index = match category {
        crate::nodes::Category::Generator => 1,
        crate::nodes::Category::Modifier => 4,
        crate::nodes::Category::Combiner => 3,
    };
    spectrum(index).ink
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use egui::epaint::Primitive;
    use opencodepers_ui::{Button, ThemeExt};

    use super::*;

    static THEME_LOCK: Mutex<()> = Mutex::new(());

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
        let stream_fill = tokens::ACCENT_FILL;
        assert_eq!(STREAM.fill, 0x5C5CE0);
        assert_eq!(STREAM.name, "Stream");

        set_dark(true);
        let ctx = egui::Context::default();
        apply(&ctx);
        let installed = ThemeExt::theme(&ctx);
        let sem = tokens::tokens(Mode::Dark, Density::Dense).semantic;
        assert_eq!(
            installed.accent, STREAM,
            "Stream installs the kit's STREAM accent"
        );
        assert_eq!(installed.mode, KitMode::Dark);
        assert_eq!(
            installed.density,
            KitDensity::Compact,
            "dense maps to the kit's 22 px step"
        );
        assert_eq!(installed.palette.accent, stream_fill);
        assert_eq!(accent(), stream_fill);
        assert_eq!(installed.palette.accent_text, sem.accent_text);
        assert_eq!(installed.palette.on_accent, sem.on_accent);
        assert_eq!(installed.palette.surface, sem.surface);
        assert_eq!(installed.palette.text, sem.ink);
        assert_eq!(installed.palette.text_muted, sem.ink_secondary);
        assert_eq!(installed.palette.text_faint, sem.ink_muted);
        assert_eq!(installed.palette.border_strong, sem.border_strong);
        assert_eq!(
            ctx.style_of(egui::Theme::Dark).visuals.selection.bg_fill,
            sem.accent_wash,
            "the kit theme setter writes its style into the egui context"
        );
        assert_eq!(
            ctx.style_of(egui::Theme::Dark).spacing.item_spacing,
            egui::vec2(installed.metrics.gap, installed.metrics.gap),
            "spacing comes from the density scale"
        );
        assert!(
            paints_primary_button(&ctx, stream_fill),
            "the kit primary button paints the STREAM accent fill"
        );

        set_dark(false);
        apply(&ctx);
        let installed = ThemeExt::theme(&ctx);
        let sem = tokens::tokens(Mode::Light, Density::Dense).semantic;
        assert_eq!(installed.accent, STREAM);
        assert_eq!(installed.mode, KitMode::Light);
        assert_eq!(installed.palette.accent, stream_fill);
        assert_eq!(installed.palette.surface, sem.surface);
        assert_eq!(installed.palette.text, sem.ink);
        assert_eq!(accent(), stream_fill);
        assert_eq!(
            ctx.style_of(egui::Theme::Light).visuals.selection.bg_fill,
            sem.accent_wash
        );
        assert!(
            paints_primary_button(&ctx, stream_fill),
            "the STREAM accent is painted in the light theme too"
        );

        set_dark(true);
        apply(&ctx);
    }

    #[test]
    fn kit_metrics_follow_stream_density_scale() {
        for density in Density::ALL {
            let kit = kit_theme_for(Mode::Dark, density);
            let scale = density.scale();
            let m = kit.metrics;
            for (name, a, b) in [
                ("control", m.control, scale.control),
                ("pad", m.pad, scale.pad_x),
                ("gap", m.gap, scale.gap),
                ("panel_pad", m.panel_pad, scale.panel_pad),
                ("icon", m.icon, scale.icon),
                ("tab", m.tab, scale.tab),
                ("section", m.section, scale.section),
                ("label_col", m.label_col, scale.label_col),
                ("toggle_w", m.toggle_w, scale.toggle_w),
                ("toggle_h", m.toggle_h, scale.toggle_h),
                ("thumb", m.thumb, scale.thumb),
            ] {
                assert_eq!(a, b, "{density:?} {name}: kit {a} vs token {b}");
            }
        }
    }

    #[test]
    fn helper_colours_come_from_the_tokens() {
        let _guard = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for on in [true, false] {
            set_dark(on);
            let sem = tokens().semantic;
            assert_eq!(bg_surface(), sem.surface);
            assert_eq!(text_primary(), sem.ink);
            assert_eq!(text_muted(), sem.ink_muted);
            assert_eq!(border_strong(), sem.border_strong);
            assert_eq!(focus(), sem.focus_ring);
            assert_eq!(up(), sem.success.ink);
            assert_eq!(down(), sem.danger.ink);
            assert_eq!(warning(), sem.warning.ink);
            assert_eq!(info(), sem.info.ink);
            assert_eq!(
                category_accent(crate::nodes::Category::Generator),
                sem.spectrum[1].ink
            );
        }
        set_dark(true);
        apply(&egui::Context::default());
    }
}
