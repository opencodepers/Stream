//! Radio buttons for one choice out of a small set.
//!
//! Use [`Radio`] for a single row in a custom layout, or [`RadioGroup`] for a
//! ready-made list with arrow-key navigation.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, quality: &mut usize) {
//! use opencodepers_ui::{RadioGroup};
//! ui.add(RadioGroup::new(quality, &["Draft", "Final"]).label("Quality"));
//! # }
//! ```

use crate::fonts;
use crate::primitives::{focus_ring, hint, key, own_arrows, step_enabled};
use crate::theme::ThemeExt;
use egui::{
    Id, Key, Rect, Response, Role, Sense, Stroke, Ui, Vec2, Widget, WidgetInfo, pos2, vec2,
};

#[must_use = "add it with `ui.add`"]
pub struct Radio<'a> {
    value: &'a mut usize,
    index: usize,
    label: &'a str,
}

impl<'a> Radio<'a> {
    pub fn new(value: &'a mut usize, index: usize, label: &'a str) -> Self {
        Self {
            value,
            index,
            label,
        }
    }
}

/// Draw one radio row using `id`; returns the response.
fn radio_row(ui: &mut Ui, id: Id, selected: bool, label: &str, enabled: bool) -> Response {
    let theme = ui.theme();
    let (p, m) = (theme.palette, theme.metrics);
    let d = m.toggle_h + 2.0;
    let color = if enabled { p.text } else { p.text_faint };
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), fonts::regular(m.font), color);
    let text_w = text.size().x + m.gap + 3.0;
    let (rect, _) = ui.allocate_exact_size(vec2(d + text_w, m.control), Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    hint(ui, &response, "Click or Space: choose");
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, selected, label));
    if ui.is_rect_visible(rect) {
        let circle =
            Rect::from_min_size(pos2(rect.left(), rect.center().y - d / 2.0), Vec2::splat(d));
        let c = circle.center();
        let radius = d / 2.0;
        let hover = response.hovered() && enabled;
        let down = response.is_pointer_button_down_on() && enabled;
        let fill = if !enabled {
            p.well
        } else if down {
            p.control_active
        } else if hover {
            p.control_hover
        } else {
            p.well
        };
        let edge = if !enabled {
            p.border
        } else if selected || response.has_focus() || hover {
            p.accent_text
        } else {
            p.border_strong
        };
        ui.painter().circle(c, radius, fill, Stroke::new(1.0, edge));
        if selected {
            let dot = if enabled { p.accent } else { p.text_faint };
            ui.painter().circle_filled(c, radius - 4.0, dot);
        }
        ui.painter().galley(
            pos2(
                circle.right() + m.gap + 3.0,
                rect.center().y - text.size().y / 2.0,
            ),
            text,
            color,
        );
        focus_ring(ui, &response, circle.shrink(1.0));
    }
    response
}

impl Widget for Radio<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let id = ui.next_auto_id();
        let on = *self.value == self.index;
        let mut response = radio_row(ui, id, on, self.label, ui.is_enabled());
        if response.clicked() {
            *self.value = self.index;
            response.mark_changed();
        }
        response
    }
}

#[must_use = "add it with `ui.add`"]
pub struct RadioGroup<'a> {
    selected: &'a mut usize,
    options: &'a [&'a str],
    horizontal: bool,
    label: Option<&'a str>,
}

impl<'a> RadioGroup<'a> {
    pub fn new(selected: &'a mut usize, options: &'a [&'a str]) -> Self {
        Self {
            selected,
            options,
            horizontal: false,
            label: None,
        }
    }
    /// Lay the choices out in a row instead of a column.
    pub fn horizontal(mut self) -> Self {
        self.horizontal = true;
        self
    }
    /// Accessible name for the group.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }
}

impl Widget for RadioGroup<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let m = theme.metrics;
        let id = ui.next_auto_id();
        let enabled = ui.is_enabled();
        let before = *self.selected;
        let options = self.options;
        let selected = &mut *self.selected;
        let mut picked: Option<usize> = None;
        let mut focus_to: Option<usize> = None;
        let mut draw = |ui: &mut Ui| {
            for (i, label) in options.iter().enumerate() {
                ui.push_id(i, |ui| {
                    let on = *selected == i;
                    let r = radio_row(ui, id.with(i), on, label, enabled);
                    own_arrows(ui, &r, false);
                    if r.clicked() {
                        picked = Some(i);
                        focus_to = Some(i);
                    }
                    if r.has_focus() {
                        let next = if key(ui, Key::ArrowDown) || key(ui, Key::ArrowRight) {
                            Some(step_enabled(options.len(), i, 1, |_| true))
                        } else if key(ui, Key::ArrowUp) || key(ui, Key::ArrowLeft) {
                            Some(step_enabled(options.len(), i, -1, |_| true))
                        } else {
                            None
                        };
                        if let Some(n) = next {
                            picked = Some(n);
                            focus_to = Some(n);
                        }
                    }
                });
            }
        };
        let strip = if self.horizontal {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = m.gap * 2.0;
                draw(ui);
            })
        } else {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = if m.gap > 4.0 { 2.0 } else { 0.0 };
                draw(ui);
            })
        };
        let mut response = strip.response;
        if let Some(i) = picked {
            *selected = i;
            response.mark_changed();
        }
        if let Some(i) = focus_to {
            ui.memory_mut(|mem| mem.request_focus(id.with(i)));
            ui.ctx().request_repaint();
        }
        if *selected != before {
            response.mark_changed();
        }
        let name = self.label.unwrap_or("Options");
        response.widget_info(|| WidgetInfo::labeled(Role::RadioGroup, enabled, name));
        focus_ring(ui, &response, response.rect.shrink(2.0));
        response
    }
}

#[cfg(test)]
mod tests {
    use crate::primitives::step_enabled;

    #[test]
    fn arrows_wrap_in_a_group() {
        assert_eq!(step_enabled(3, 2, 1, |_| true), 0);
        assert_eq!(step_enabled(3, 0, -1, |_| true), 2);
        assert_eq!(step_enabled(1, 0, 1, |_| true), 0);
    }
}
