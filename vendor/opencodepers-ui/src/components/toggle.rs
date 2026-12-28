//! An on/off switch. Space or Enter flips it when focused.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, wind: &mut bool) {
//! ui.add(opencodepers_ui::Toggle::new(wind).label("Wind"));
//! ui.add(opencodepers_ui::Toggle::new(wind).label("Wind").checkbox());
//! # }
//! ```

use crate::primitives::focus_ring;
use crate::theme::ThemeExt;
use crate::tokens::{mix, motion};
use egui::{Response, Role, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo, pos2, vec2};

#[must_use = "add it with `ui.add`"]
pub struct Toggle<'a> {
    on: &'a mut bool,
    label: Option<&'a str>,
    checkbox: bool,
}

impl<'a> Toggle<'a> {
    pub fn new(on: &'a mut bool) -> Self {
        Self {
            on,
            label: None,
            checkbox: false,
        }
    }
    /// Draw as a checkbox, the usual form inside dense property panels.
    pub fn checkbox(mut self) -> Self {
        self.checkbox = true;
        self
    }
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }
}

impl Widget for Toggle<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let track_w = if self.checkbox {
            m.toggle_h + 2.0
        } else {
            m.toggle_w
        };
        let text = self.label.map(|l| {
            ui.painter()
                .layout_no_wrap(l.to_owned(), crate::fonts::regular(m.font), p.text)
        });
        let text_w = text.as_ref().map_or(0.0, |t| t.size().x + m.gap + 3.0);
        let (rect, mut response) =
            ui.allocate_exact_size(vec2(track_w + text_w, m.control), Sense::click());
        if response.clicked() {
            *self.on = !*self.on;
            response.mark_changed();
        }
        let on = *self.on;
        crate::primitives::hint(ui, &response, "Click or Space: toggle");
        response.widget_info(|| {
            WidgetInfo::selected(Role::Switch, ui.is_enabled(), on, self.label.unwrap_or(""))
        });
        if ui.is_rect_visible(rect) {
            let t = ui
                .ctx()
                .animate_bool_with_time(response.id, on, theme.anim(motion::BASE));
            let track = egui::Rect::from_min_size(
                pos2(
                    rect.left(),
                    rect.center().y - if self.checkbox { track_w } else { m.toggle_h } / 2.0,
                ),
                vec2(track_w, if self.checkbox { track_w } else { m.toggle_h }),
            );
            if self.checkbox {
                let fill = if on { p.accent } else { p.well };
                let edge = if response.hovered() {
                    p.text_muted
                } else if on {
                    p.accent
                } else {
                    p.border_strong
                };
                ui.painter().rect(
                    track,
                    theme.radius,
                    fill,
                    Stroke::new(1.0, edge),
                    StrokeKind::Inside,
                );
                if on {
                    crate::Icon::Check.paint(
                        ui.painter(),
                        track.center(),
                        track.width() - 2.0,
                        p.on_accent,
                    );
                }
            } else {
                let hover = response.hovered();
                let off_fill = if hover { p.control_hover } else { p.well };
                let on_fill = if response.is_pointer_button_down_on() {
                    p.accent_active
                } else if hover {
                    p.accent_hover
                } else {
                    p.accent
                };
                let round = (m.toggle_h / 2.0) as u8;
                ui.painter().rect(
                    track,
                    round,
                    mix(off_fill, on_fill, t),
                    Stroke::new(1.0, mix(p.border_strong, on_fill, t)),
                    StrokeKind::Inside,
                );
                let r = m.toggle_h / 2.0 - 3.0;
                let x = egui::lerp(track.left() + r + 3.0..=track.right() - r - 3.0, t);
                ui.painter().circle_filled(
                    pos2(x, track.center().y),
                    r,
                    mix(p.text_muted, p.on_accent, t),
                );
            }
            if let Some(text) = text {
                ui.painter().galley(
                    pos2(
                        track.right() + m.gap + 3.0,
                        rect.center().y - text.size().y / 2.0,
                    ),
                    text,
                    p.text,
                );
            }
            focus_ring(ui, &response, track);
        }
        response
    }
}
