//! A checkbox with a label: a square control for on/off properties.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, snap: &mut bool) {
//! ui.add(opencodepers_ui::Checkbox::new(snap).label("Snap to grid"));
//! # }
//! ```

use crate::primitives::{focus_ring, hint};
use crate::theme::ThemeExt;
use crate::tokens::mix;
use crate::{Icon, fonts};
use egui::{
    Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, Widget, WidgetInfo, pos2, vec2,
};

#[must_use = "add it with `ui.add`"]
pub struct Checkbox<'a> {
    checked: &'a mut bool,
    label: Option<&'a str>,
}

impl<'a> Checkbox<'a> {
    pub fn new(checked: &'a mut bool) -> Self {
        Self {
            checked,
            label: None,
        }
    }
    /// Text beside the box. It is also the accessible name.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }
}

impl Widget for Checkbox<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let enabled = ui.is_enabled();
        let box_w = m.toggle_h + 2.0;
        let label = self.label.unwrap_or("");
        let text_color = if enabled { p.text } else { p.text_faint };
        let galley = self.label.map(|l| {
            ui.painter()
                .layout_no_wrap(l.to_owned(), fonts::regular(m.font), text_color)
        });
        let text_w = galley.as_ref().map_or(0.0, |t| t.size().x + m.gap + 3.0);
        let (rect, mut response) =
            ui.allocate_exact_size(vec2(box_w + text_w, m.control), Sense::click());
        if response.clicked() {
            *self.checked = !*self.checked;
            response.mark_changed();
        }
        let on = *self.checked;
        hint(ui, &response, "Click or Space: toggle");
        response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, label));
        if ui.is_rect_visible(rect) {
            let track = Rect::from_min_size(
                pos2(rect.left(), rect.center().y - box_w / 2.0),
                Vec2::splat(box_w),
            );
            let hover = response.hovered() && enabled;
            let down = response.is_pointer_button_down_on() && enabled;
            // Rest, hover, pressed and disabled fills.
            let fill = if !enabled {
                if on {
                    mix(p.accent, p.surface, 0.45)
                } else {
                    p.well
                }
            } else if on {
                if down {
                    p.accent_active
                } else if hover {
                    p.accent_hover
                } else {
                    p.accent
                }
            } else if down {
                p.control_active
            } else if hover {
                p.control_hover
            } else {
                p.well
            };
            let edge = if !enabled {
                p.border
            } else if response.has_focus() || down {
                p.accent_text
            } else if on {
                fill
            } else if hover {
                p.accent_text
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
                Icon::Check.paint(
                    ui.painter(),
                    track.center(),
                    track.width() - 2.0,
                    if enabled { p.on_accent } else { p.text_faint },
                );
            }
            if let Some(g) = galley {
                ui.painter().galley(
                    pos2(
                        track.right() + m.gap + 3.0,
                        rect.center().y - g.size().y / 2.0,
                    ),
                    g,
                    text_color,
                );
            }
            focus_ring(ui, &response, track);
        }
        response
    }
}
