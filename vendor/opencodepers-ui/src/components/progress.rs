//! A determinate progress bar with an optional label and percentage.
//!
//! The bar always carries the number in text, so state is never shown by
//! colour alone.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, done: f32) {
//! use opencodepers_ui::ProgressBar;
//! ui.add(ProgressBar::new(done).label("Exporting mesh").show_value(true));
//! # }
//! ```

use crate::fonts;
use crate::theme::ThemeExt;
use crate::tokens::TextRole;
use egui::{Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo, pos2, vec2};

/// Clamp to 0..=1 and drop NaN.
pub(crate) fn clamp_fraction(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[must_use = "add it with `ui.add`"]
pub struct ProgressBar<'a> {
    fraction: f32,
    label: Option<&'a str>,
    show_value: bool,
    width: Option<f32>,
}

impl<'a> ProgressBar<'a> {
    /// `fraction` runs from 0.0 (empty) to 1.0 (full); other values are clamped.
    pub fn new(fraction: f32) -> Self {
        Self {
            fraction: clamp_fraction(fraction),
            label: None,
            show_value: false,
            width: None,
        }
    }
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }
    /// Show the percentage beside the label.
    pub fn show_value(mut self, show: bool) -> Self {
        self.show_value = show;
        self
    }
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }
}

impl Widget for ProgressBar<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let enabled = ui.is_enabled();
        let t = clamp_fraction(self.fraction);
        let width = self
            .width
            .unwrap_or_else(|| ui.available_width())
            .max(m.control * 2.0);
        let text_h = if self.label.is_some() || self.show_value {
            theme.font(TextRole::Detail).size + m.gap * 0.6
        } else {
            0.0
        };
        let bar_h = (m.control * 0.28).clamp(4.0, 8.0);
        let (rect, response) = ui.allocate_exact_size(vec2(width, text_h + bar_h), Sense::hover());
        let name = self.label.unwrap_or("Progress");
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::ProgressIndicator, enabled, name);
            info.value = Some(t as f64);
            info
        });
        if ui.is_rect_visible(rect) {
            let detail = theme.font(TextRole::Detail);
            let row_y = rect.top();
            if let Some(label) = self.label {
                ui.painter().text(
                    pos2(rect.left(), row_y),
                    egui::Align2::LEFT_TOP,
                    label,
                    detail.clone(),
                    if enabled { p.text } else { p.text_faint },
                );
            }
            if self.show_value {
                ui.painter().text(
                    pos2(rect.right(), row_y),
                    egui::Align2::RIGHT_TOP,
                    format!("{:.0}%", t * 100.0),
                    fonts::mono(detail.size),
                    if enabled { p.text_muted } else { p.text_faint },
                );
            }
            let track =
                Rect::from_min_size(pos2(rect.left(), rect.bottom() - bar_h), vec2(width, bar_h));
            let round = (bar_h / 2.0) as u8;
            ui.painter().rect(
                track,
                round,
                p.well,
                Stroke::new(1.0, p.border_strong),
                StrokeKind::Inside,
            );
            if t > 0.0 {
                let inner = track.shrink(1.0);
                let fill_w = (inner.width() * t).max(inner.height());
                let fill =
                    Rect::from_min_size(inner.min, vec2(fill_w.min(inner.width()), inner.height()));
                // The fill is quiet when disabled.
                let color = if enabled {
                    p.accent
                } else {
                    crate::tokens::mix(p.well, p.accent, 0.4)
                };
                ui.painter()
                    .rect_filled(fill, (inner.height() / 2.0) as u8, color);
            }
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::clamp_fraction;

    #[test]
    fn fraction_clamps_and_ignores_nan() {
        assert_eq!(clamp_fraction(-0.5), 0.0);
        assert_eq!(clamp_fraction(0.42), 0.42);
        assert_eq!(clamp_fraction(2.0), 1.0);
        assert_eq!(clamp_fraction(f32::NAN), 0.0);
        assert_eq!(clamp_fraction(f32::INFINITY), 0.0);
    }
}
