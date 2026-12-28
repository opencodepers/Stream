//! An indeterminate activity indicator: a turning arc, with an optional label.
//!
//! Set `Theme::reduced_motion` to keep the arc still.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui) {
//! use opencodepers_ui::Spinner;
//! ui.add(Spinner::new().label("Loading assets"));
//! # }
//! ```

use crate::theme::ThemeExt;
use crate::tokens::TextRole;
use egui::{Color32, Response, Role, Sense, Shape, Stroke, Ui, Widget, WidgetInfo, pos2, vec2};

#[must_use = "add it with `ui.add`"]
pub struct Spinner<'a> {
    size: Option<f32>,
    label: Option<&'a str>,
}

impl<'a> Spinner<'a> {
    pub fn new() -> Self {
        Self {
            size: None,
            label: None,
        }
    }
    /// Diameter in points. Defaults to the density's icon size plus a little.
    pub fn size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }
    /// Text beside the arc. It is also the accessible name.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }
}

impl Default for Spinner<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for Spinner<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let enabled = ui.is_enabled();
        let size = self.size.unwrap_or(m.icon + 6.0).clamp(10.0, 96.0);
        let label = self.label.unwrap_or("Loading");
        let text = ui.painter().layout_no_wrap(
            self.label.unwrap_or("").to_owned(),
            theme.font(TextRole::Detail),
            if enabled { p.text_muted } else { p.text_faint },
        );
        let text_w = if self.label.is_some() {
            text.size().x + m.gap + 2.0
        } else {
            0.0
        };
        let (rect, response) =
            ui.allocate_exact_size(vec2(size + text_w, size.max(m.control)), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, enabled, label));
        if ui.is_rect_visible(rect) {
            let center = pos2(rect.left() + size / 2.0, rect.center().y);
            let radius = size / 2.0 - 1.0;
            let width = (size * 0.1).clamp(1.5, 3.0);
            let color = if enabled { p.accent_text } else { p.text_faint };
            let start = if theme.reduced_motion {
                0.0
            } else {
                ui.input(|i| i.time) as f32 * 4.0
            };
            let sweep = std::f32::consts::TAU * 0.72;
            let steps = (size * 1.5).round().max(12.0) as usize;
            let points: Vec<egui::Pos2> = (0..=steps)
                .map(|k| {
                    let a = start + sweep * k as f32 / steps as f32;
                    pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
                })
                .collect();
            ui.painter()
                .add(Shape::line(points, Stroke::new(width, color)));
            // A faint full ring gives the eye the missing quarter.
            let track: Vec<egui::Pos2> = (0..=steps)
                .map(|k| {
                    let a = start + std::f32::consts::TAU * k as f32 / steps as f32;
                    pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
                })
                .collect();
            ui.painter().add(Shape::line(
                track,
                Stroke::new(
                    width,
                    Color32::from_rgba_unmultiplied(p.border.r(), p.border.g(), p.border.b(), 90),
                ),
            ));
            if self.label.is_some() {
                ui.painter().galley(
                    pos2(
                        rect.left() + size + m.gap + 2.0,
                        rect.center().y - text.size().y / 2.0,
                    ),
                    text,
                    p.text_muted,
                );
            }
            if enabled && !theme.reduced_motion {
                ui.ctx().request_repaint();
            }
        }
        response
    }
}
