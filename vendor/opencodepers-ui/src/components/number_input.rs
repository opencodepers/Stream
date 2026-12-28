//! The value field, as in Blender: one control that you drag, type or step.
//!
//! * Drag sideways to change it. Shift is precise, Ctrl/Cmd snaps to 10 steps.
//! * Escape or right-click during a drag puts the old value back.
//! * Click (or Enter) to type. Units and a decimal comma are accepted.
//! * Arrows step, PageUp/PageDown move ten steps, Home/End jump to the ends.
//! * Backspace resets to the default.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, height: &mut f64) {
//! ui.add(opencodepers_ui::NumberInput::new(height).inline("Height").range(0.1..=80.0)
//!     .step(0.1).decimals(2).unit("m").default_value(8.0));
//! # }
//! ```

use super::text_input::inner_edit;
use crate::Icon;
use crate::primitives::{
    Join, accessible_name, focus_ring, hint, key, own_arrows, state_fill, step_scale, subtle_fills,
};
use crate::theme::ThemeExt;
use crate::tokens::{Mode, TextRole, mix};
use egui::{
    CursorIcon, Key, PointerButton, Rect, Response, Sense, Stroke, StrokeKind, Ui, Widget,
    WidgetInfo, pos2, vec2,
};
use std::ops::RangeInclusive;

#[must_use = "add it with `ui.add`"]
pub struct NumberInput<'a> {
    pub(crate) value: &'a mut f64,
    pub(crate) range: RangeInclusive<f64>,
    pub(crate) step: f64,
    pub(crate) decimals: usize,
    pub(crate) unit: &'a str,
    pub(crate) steppers: bool,
    pub(crate) width: Option<f32>,
    pub(crate) label: Option<&'a str>,
    pub(crate) inline: Option<&'a str>,
    pub(crate) default_value: Option<f64>,
    pub(crate) join: Join,
    pub(crate) fill: bool,
}

/// Parse typed text, tolerating the unit suffix and a decimal comma.
pub(crate) fn parse(text: &str, unit: &str) -> Option<f64> {
    let t = text.trim();
    let t = t.strip_suffix(unit).unwrap_or(t).trim().replace(',', ".");
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Clamp to the range and round to the displayed precision.
pub(crate) fn tidy(v: f64, range: &RangeInclusive<f64>, decimals: usize) -> f64 {
    let k = 10f64.powi(decimals as i32);
    ((v * k).round() / k).clamp(*range.start(), *range.end())
}

impl<'a> NumberInput<'a> {
    pub fn new(value: &'a mut f64) -> Self {
        Self {
            value,
            range: f64::MIN..=f64::MAX,
            step: 1.0,
            decimals: 0,
            unit: "",
            steppers: true,
            width: None,
            label: None,
            inline: None,
            default_value: None,
            join: Join::Alone,
            fill: false,
        }
    }
    pub fn range(mut self, r: RangeInclusive<f64>) -> Self {
        self.range = r;
        self
    }
    pub fn step(mut self, s: f64) -> Self {
        self.step = s;
        self
    }
    pub fn decimals(mut self, d: usize) -> Self {
        self.decimals = d;
        self
    }
    pub fn unit(mut self, u: &'a str) -> Self {
        self.unit = u;
        self
    }
    /// Show the step arrows on hover.
    pub fn steppers(mut self, show: bool) -> Self {
        self.steppers = show;
        self
    }
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }
    /// Accessible name. Not needed with `inline` or inside a `property_row`.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }
    /// Show a label inside the field, value on the right.
    pub fn inline(mut self, label: &'a str) -> Self {
        self.inline = Some(label);
        self
    }
    pub fn default_value(mut self, v: f64) -> Self {
        self.default_value = Some(v);
        self
    }
    pub fn join(mut self, join: Join) -> Self {
        self.join = join;
        self
    }
}

impl Widget for NumberInput<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let width = self
            .width
            .unwrap_or_else(|| ui.available_width())
            .max(m.control);
        let id = ui.next_auto_id().with("field");
        let (rect, _) = ui.allocate_exact_size(vec2(width, m.control), Sense::hover());
        let corners = self.join.corners(theme.radius);
        let edit_id = id.with("edit");
        let draft_id = id.with("draft");
        let drag_id = id.with("drag");
        let draft: Option<String> = ui.data(|d| d.get_temp(draft_id));
        let before = *self.value;
        let mut v = before;
        let name = accessible_name(ui, self.label.or(self.inline), "Value");
        let (lo, hi) = (*self.range.start(), *self.range.end());
        let bounded = lo > f64::MIN && hi < f64::MAX && hi > lo;

        ui.painter().rect(
            rect,
            corners,
            p.well,
            Stroke::new(1.0, p.border),
            StrokeKind::Inside,
        );

        let mut response = if let Some(mut text) = draft {
            let escape = ui.input(|i| i.key_pressed(Key::Escape));
            let r = inner_edit(
                ui,
                rect.shrink2(vec2(m.pad, 1.0)),
                edit_id,
                &mut text,
                "",
                false,
            );
            if r.lost_focus() {
                if !escape && let Some(n) = parse(&text, self.unit) {
                    v = tidy(n, &self.range, self.decimals);
                }
                ui.data_mut(|d| d.remove::<String>(draft_id));
                if ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Escape)) {
                    ui.memory_mut(|mem| mem.request_focus(id));
                }
            } else {
                ui.data_mut(|d| d.insert_temp(draft_id, text));
            }
            ui.painter().rect_stroke(
                rect,
                corners,
                Stroke::new(1.0, p.accent_text),
                StrokeKind::Inside,
            );
            r
        } else {
            let arrows = if self.steppers && width > m.control * 3.0 {
                (m.control * 0.7).round()
            } else {
                0.0
            };
            let r = ui
                .interact(rect.shrink2(vec2(arrows, 0.0)), id, Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            own_arrows(ui, &r, false);

            // Drag: (start value, unrounded value, cancelled).
            if r.drag_started_by(PointerButton::Primary) {
                ui.data_mut(|d| d.insert_temp(drag_id, (v, v, false)));
            }
            if let Some((start, raw, mut cancelled)) =
                ui.data(|d| d.get_temp::<(f64, f64, bool)>(drag_id))
            {
                if r.dragged() || r.drag_stopped() {
                    let (shift, snap) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
                    cancelled |=
                        ui.input(|i| i.key_pressed(Key::Escape) || i.pointer.secondary_down());
                    let per_point = if bounded && self.fill {
                        (hi - lo) / f64::from(width)
                    } else {
                        self.step * 0.25
                    };
                    let fine = if shift { 0.1 } else { 1.0 };
                    let next = (raw + f64::from(r.drag_delta().x) * per_point * fine).clamp(lo, hi);
                    ui.data_mut(|d| d.insert_temp(drag_id, (start, next, cancelled)));
                    let shown = if snap {
                        (next / (self.step * 10.0)).round() * self.step * 10.0
                    } else {
                        next
                    };
                    v = if cancelled {
                        start
                    } else {
                        tidy(shown, &self.range, self.decimals)
                    };
                }
                if r.drag_stopped() {
                    ui.data_mut(|d| d.remove::<(f64, f64, bool)>(drag_id));
                }
            }
            if r.has_focus() {
                let s = self.step * step_scale(ui);
                let any = |k: Key| ui.input_mut(|i| i.consume_key(i.modifiers, k));
                if any(Key::ArrowUp) || any(Key::ArrowRight) {
                    v = tidy(v + s, &self.range, self.decimals);
                }
                if any(Key::ArrowDown) || any(Key::ArrowLeft) {
                    v = tidy(v - s, &self.range, self.decimals);
                }
                if key(ui, Key::PageUp) {
                    v = tidy(v + self.step * 10.0, &self.range, self.decimals);
                }
                if key(ui, Key::PageDown) {
                    v = tidy(v - self.step * 10.0, &self.range, self.decimals);
                }
                if key(ui, Key::Home) && lo > f64::MIN {
                    v = lo;
                }
                if key(ui, Key::End) && hi < f64::MAX {
                    v = hi;
                }
            }
            if let Some(d) = self.default_value
                && (r.hovered() || r.has_focus())
                // Never steal Backspace from something else that is focused.
                && ui.memory(|mem| mem.focused().is_none_or(|f| f == id))
                && ui.is_enabled()
                && key(ui, Key::Backspace)
            {
                v = tidy(d, &self.range, self.decimals);
            }
            if r.clicked() {
                let value = format!("{:.*}", self.decimals, v);
                let end = value.chars().count();
                ui.data_mut(|d| d.insert_temp(draft_id, value));
                ui.memory_mut(|mem| mem.request_focus(edit_id));
                // Select everything so typing replaces the value.
                let mut state = egui::text_edit::TextEditState::default();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(end),
                    )));
                state.store(ui.ctx(), edit_id);
                ui.ctx().request_repaint();
            }
            hint(
                ui,
                &r,
                if self.default_value.is_some() {
                    "Drag: change   Shift: precise   Ctrl: snap   Click: type   Backspace: reset"
                } else {
                    "Drag: change   Shift: precise   Ctrl: snap   Click: type"
                },
            );

            let hot = ui.is_enabled() && ui.rect_contains_pointer(rect) || r.dragged();
            if hot {
                ui.painter().rect_stroke(
                    rect,
                    corners,
                    Stroke::new(1.0, p.border_strong),
                    StrokeKind::Inside,
                );
            }
            if self.fill && bounded {
                let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
                let strength = if theme.mode == Mode::Dark { 0.7 } else { 0.28 };
                let bar = mix(
                    p.well,
                    p.accent,
                    if hot { strength + 0.08 } else { strength },
                );
                let inner = rect.shrink(1.0);
                ui.painter()
                    .with_clip_rect(Rect::from_min_max(
                        inner.min,
                        pos2(inner.left() + inner.width() * t, inner.bottom()),
                    ))
                    .rect_filled(inner, corners, bar);
            }

            let value = format!(
                "{:.*}{}{}",
                self.decimals,
                v,
                if self.unit.is_empty() { "" } else { " " },
                self.unit
            );
            let font = theme.font(TextRole::Body);
            let clip = ui
                .painter()
                .with_clip_rect(rect.shrink2(vec2(arrows.max(1.0), 0.0)));
            let side = arrows.max(m.pad);
            if let Some(label) = self.inline {
                clip.text(
                    pos2(rect.left() + side, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    label,
                    font.clone(),
                    p.text,
                );
                clip.text(
                    pos2(rect.right() - side, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    value,
                    font,
                    p.text,
                );
            } else {
                clip.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    value,
                    font,
                    p.text,
                );
            }
            focus_ring(ui, &r, rect);

            if arrows > 0.0 {
                let size = vec2(arrows, rect.height());
                let left = Rect::from_min_size(rect.min, size);
                let right = Rect::from_min_size(pos2(rect.right() - arrows, rect.top()), size);
                for (i, (zone, icon, dir, what)) in [
                    (left, Icon::ChevronLeft, -1.0, "Decrease"),
                    (right, Icon::ChevronRight, 1.0, "Increase"),
                ]
                .into_iter()
                .enumerate()
                {
                    // Pointer only: keyboard users step with the arrows on the field.
                    let b = ui.interact(zone, id.with(("step", i)), Sense::CLICK);
                    b.widget_info(|| {
                        WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), what)
                    });
                    if hot {
                        ui.painter().rect_filled(
                            zone.shrink(1.0),
                            corners,
                            state_fill(ui, &b, subtle_fills(&p)),
                        );
                        icon.paint(ui.painter(), zone.center(), m.icon - 3.0, p.text);
                    }
                    if b.clicked() {
                        v = tidy(
                            v + dir * self.step * step_scale(ui),
                            &self.range,
                            self.decimals,
                        );
                    }
                }
            }
            r
        };

        response.flags.remove(egui::response::Flags::CHANGED);
        if v != before {
            *self.value = v;
            response.mark_changed();
        }
        let fill = self.fill;
        response.widget_info(|| {
            if fill {
                WidgetInfo::slider(ui.is_enabled(), *self.value, &name)
            } else {
                let mut info = WidgetInfo::drag_value(ui.is_enabled(), *self.value);
                info.label = Some(name.clone());
                info
            }
        });
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_units_and_decimal_commas() {
        assert_eq!(parse(" 2,5 m ", "m"), Some(2.5));
        assert_eq!(parse("-4", "deg"), Some(-4.0));
        assert_eq!(parse("abc", ""), None);
        assert_eq!(parse("inf", ""), None);
    }

    #[test]
    fn tidy_rounds_then_clamps() {
        assert_eq!(tidy(1.23456, &(0.0..=10.0), 2), 1.23);
        assert_eq!(tidy(99.0, &(0.0..=10.0), 2), 10.0);
        assert_eq!(tidy(0.1 + 0.2, &(0.0..=1.0), 3), 0.3);
    }
}
