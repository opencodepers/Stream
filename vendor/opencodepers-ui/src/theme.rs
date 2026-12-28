//! The active theme: stored on the egui context, read by every component.

use crate::tokens::{Accent, Density, Metrics, Mode, Palette, TextRole, motion, radius};
use egui::{Color32, CornerRadius, Id, Stroke, TextStyle, Ui};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub accent: Accent,
    pub mode: Mode,
    pub density: Density,
    pub palette: Palette,
    pub metrics: Metrics,
    pub reduced_motion: bool,
    /// Corner radius of controls (buttons, inputs, selects, checks, segments).
    /// The host app sets this from its Tier 3 control radius token.
    pub radius: u8,
    /// Corner radius of overlays (modals, popup frames and egui windows).
    /// The host app sets this from its own overlay radius token.
    pub overlay_radius: u8,
}

impl Theme {
    pub fn new(accent: Accent, mode: Mode, density: Density) -> Self {
        Self {
            accent,
            mode,
            density,
            palette: Palette::new(accent, mode),
            metrics: Metrics::new(density),
            reduced_motion: false,
            radius: radius::CONTROL,
            overlay_radius: radius::OVERLAY,
        }
    }

    /// The same theme with explicit control and overlay corner radii.
    pub fn with_radius(mut self, control: u8, overlay: u8) -> Self {
        self.radius = control;
        self.overlay_radius = overlay;
        self
    }

    /// The same theme at another density (for a dense sidebar, say).
    pub fn with_density(mut self, density: Density) -> Self {
        self.density = density;
        self.metrics = Metrics::new(density);
        self
    }

    /// The font for a role of the type scale at this density.
    pub fn font(&self, role: TextRole) -> egui::FontId {
        use crate::fonts;
        let m = &self.metrics;
        match role {
            TextRole::Heading => fonts::semibold(m.font + 6.0),
            TextRole::Title => fonts::semibold(m.font),
            TextRole::Body => fonts::regular(m.font),
            TextRole::Label => fonts::medium(m.font),
            TextRole::Detail => fonts::regular(m.font_small),
            TextRole::Code => fonts::mono(m.font_small - 1.0),
        }
    }

    pub fn anim(&self, secs: f32) -> f32 {
        if self.reduced_motion { 0.0 } else { secs }
    }

    /// Style egui's own widgets (scroll bars, menus, plain labels) to match.
    pub fn apply(&self, style: &mut egui::Style) {
        let p = &self.palette;
        let m = &self.metrics;
        let font = crate::fonts::regular(m.font);
        style.text_styles.insert(TextStyle::Body, font.clone());
        style.text_styles.insert(TextStyle::Button, font.clone());
        style
            .text_styles
            .insert(TextStyle::Small, crate::fonts::regular(m.font_small));
        style
            .text_styles
            .insert(TextStyle::Heading, crate::fonts::semibold(m.font + 2.0));
        style
            .text_styles
            .insert(TextStyle::Monospace, crate::fonts::mono(m.font_small));
        style.spacing.item_spacing = egui::vec2(m.gap, m.gap);
        style.spacing.button_padding = egui::vec2(m.pad, 2.0);
        style.spacing.interact_size = egui::vec2(m.control, m.control);
        style.spacing.icon_width = m.icon;
        style.animation_time = self.anim(motion::BASE);
        style.interaction.selectable_labels = false;
        // Solid, slim scroll bars in the palette's own colours.
        style.spacing.scroll.floating = false;
        // egui paints solid handles in the text colour, which glares on dark.
        style.spacing.scroll.foreground_color = false;
        style.spacing.scroll.bar_width = (m.icon * 0.55).clamp(6.0, 10.0);
        style.spacing.scroll.handle_min_length = 24.0;
        style.spacing.scroll.bar_inner_margin = 2.0;
        style.spacing.scroll.bar_outer_margin = 2.0;

        let v = &mut style.visuals;
        v.dark_mode = self.mode == Mode::Dark;
        // Clean text: vertical hinting (see `fonts`) and sub-pixel glyph
        // positions, so letter spacing stays even.
        v.text_options.font_hinting = true;
        v.text_options.subpixel_binning = true;
        v.panel_fill = p.surface;
        v.window_fill = p.overlay;
        v.window_stroke = Stroke::new(1.0, p.border_strong);
        v.window_corner_radius = CornerRadius::same(self.overlay_radius);
        v.menu_corner_radius = CornerRadius::same(self.overlay_radius);
        v.extreme_bg_color = p.well;
        v.faint_bg_color = p.control;
        v.selection.bg_fill = p.accent_soft;
        v.selection.stroke = Stroke::new(1.0, p.accent_text);
        v.text_cursor.stroke = Stroke::new(1.5, p.accent_text);
        v.popup_shadow = egui::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(if v.dark_mode { 110 } else { 40 }),
        };
        v.window_shadow = v.popup_shadow;
        let w = &mut v.widgets;
        for (state, fill, stroke, text) in [
            (&mut w.noninteractive, p.surface, p.border, p.text),
            (&mut w.inactive, p.control, p.border, p.text),
            (&mut w.hovered, p.control_hover, p.border_strong, p.text),
            (&mut w.active, p.control_active, p.border_strong, p.text),
            (&mut w.open, p.control_active, p.border_strong, p.text),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, stroke);
            state.fg_stroke = Stroke::new(1.0, text);
            state.corner_radius = CornerRadius::same(self.radius);
            state.expansion = 0.0;
        }
    }
}

fn key() -> Id {
    Id::unique("opencodepers-ui/theme")
}

/// Install fonts (once) and make `theme` the application theme.
/// Cheap to call again when the theme changes.
pub fn install(ctx: &egui::Context, theme: &Theme) {
    crate::fonts::install(ctx);
    let t = *theme;
    ctx.data_mut(|d| d.insert_temp(key(), t));
    ctx.set_theme(match t.mode {
        Mode::Dark => egui::Theme::Dark,
        Mode::Light => egui::Theme::Light,
    });
    ctx.all_styles_mut(|s| t.apply(s));
}

/// Use a different theme for everything drawn inside the closure.
pub fn scope<R>(ui: &mut Ui, theme: Theme, add: impl FnOnce(&mut Ui) -> R) -> R {
    let previous = ui.theme();
    ui.data_mut(|d| d.insert_temp(key(), theme));
    let out = ui
        .scope(|ui| {
            theme.apply(ui.style_mut());
            add(ui)
        })
        .inner;
    ui.data_mut(|d| d.insert_temp(key(), previous));
    out
}

pub trait ThemeExt {
    /// The installed theme, or Core dark compact if none was installed.
    fn theme(&self) -> Theme;
}

impl ThemeExt for egui::Context {
    fn theme(&self) -> Theme {
        self.data(|d| d.get_temp(key()))
            .unwrap_or_else(|| Theme::new(crate::CORE, Mode::Dark, Density::Compact))
    }
}

impl ThemeExt for Ui {
    fn theme(&self) -> Theme {
        ThemeExt::theme(self.ctx())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::{CORE, GROVE, MUSLIN, STREAM, contrast};

    #[test]
    fn text_contrast_meets_wcag_aa_in_every_theme() {
        for accent in [CORE, GROVE, STREAM, MUSLIN] {
            for mode in [Mode::Dark, Mode::Light] {
                let p = Theme::new(accent, mode, Density::Compact).palette;
                let danger_text = p.danger_text();
                // Body and placeholder text: 4.5:1 on every surface it can sit on.
                let body: &[(&str, Color32, Color32)] = &[
                    ("text/canvas", p.text, p.canvas),
                    ("text/surface", p.text, p.surface),
                    ("text/control", p.text, p.control),
                    ("text/control hover", p.text, p.control_hover),
                    ("text/control active", p.text, p.control_active),
                    ("text/well", p.text, p.well),
                    ("text/overlay", p.text, p.overlay),
                    ("text/selection", p.text, p.accent_soft),
                    ("muted/canvas", p.text_muted, p.canvas),
                    ("muted/surface", p.text_muted, p.surface),
                    ("muted/well", p.text_muted, p.well),
                    ("muted/overlay", p.text_muted, p.overlay),
                    ("muted/selection", p.text_muted, p.accent_soft),
                    ("faint/surface", p.text_faint, p.surface),
                    ("faint/well", p.text_faint, p.well),
                    ("faint/overlay", p.text_faint, p.overlay),
                    ("accent text/canvas", p.accent_text, p.canvas),
                    ("accent text/surface", p.accent_text, p.surface),
                    ("accent text/well", p.accent_text, p.well),
                    ("accent text/overlay", p.accent_text, p.overlay),
                    ("accent text/selection", p.accent_text, p.accent_soft),
                    ("on accent", p.on_accent, p.accent),
                    ("on accent hover", p.on_accent, p.accent_hover),
                    ("on accent active", p.on_accent, p.accent_active),
                    ("on danger", p.on_danger, p.danger),
                    ("on danger hover", p.on_danger, p.danger_hover),
                    ("on danger active", p.on_danger, p.danger_active),
                    ("danger text/surface", danger_text, p.surface),
                    ("danger text/well", danger_text, p.well),
                    ("danger text/overlay", danger_text, p.overlay),
                    ("accent hover text", p.on_accent, p.accent_hover),
                    ("badge neutral", p.text_muted, p.control),
                    ("badge accent", p.accent_text, p.accent_soft),
                    ("banner neutral", p.text, p.control),
                    ("banner accent", p.text, p.accent_soft),
                    ("banner danger", p.on_danger, p.danger),
                ];
                for &(name, fg, bg) in body {
                    let c = contrast(fg, bg);
                    assert!(c >= 4.5, "{} {:?} body {name}: {c:.2}", accent.name, mode);
                }
                // Large text, icons, focus rings and control outlines: 3:1.
                let controls: &[(&str, Color32, Color32)] = &[
                    ("outline/canvas", p.border_strong, p.canvas),
                    ("outline/surface", p.border_strong, p.surface),
                    ("outline/well", p.border_strong, p.well),
                    ("outline/overlay", p.border_strong, p.overlay),
                    ("focus/canvas", p.accent_text, p.canvas),
                    ("focus/surface", p.accent_text, p.surface),
                    ("focus/well", p.accent_text, p.well),
                    ("focus/overlay", p.accent_text, p.overlay),
                    ("focus/control", p.accent_text, p.control),
                    ("focus/control hover", p.accent_text, p.control_hover),
                    ("focus/control active", p.accent_text, p.control_active),
                    ("focus/selection", p.accent_text, p.accent_soft),
                    ("danger text/control", danger_text, p.control),
                    ("track/well", p.border_strong, p.well),
                    ("ring on hovered control", p.accent_text, p.control_hover),
                ];
                for &(name, fg, bg) in controls {
                    let c = contrast(fg, bg);
                    assert!(
                        c >= 3.0,
                        "{} {:?} control {name}: {c:.2}",
                        accent.name,
                        mode
                    );
                }
                // Accent fill carries white text; that text is the 4.5:1 test.
                assert!(contrast(p.on_accent, p.accent) >= 4.5);
            }
        }
    }

    #[test]
    fn denser_modes_shrink_every_dimension() {
        let [a, b, c] = Density::ALL.map(Metrics::new);
        for (x, y) in [(a, b), (b, c)] {
            assert!(x.control > y.control && x.pad > y.pad && x.gap > y.gap);
            assert!(x.tab > y.tab && x.section > y.section && x.label_col > y.label_col);
        }
        // Density is not just a font change, and text stays readable.
        assert!(c.font >= 12.0 && c.font_small >= 11.0);
    }
}
