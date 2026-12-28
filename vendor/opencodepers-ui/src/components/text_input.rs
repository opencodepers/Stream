//! Single-line text fields.
//!
//! * standard — a plain field
//! * search — magnifier, clear button, Escape clears
//! * editable — reads as text until double-clicked (or F2 / Enter), then
//!   Enter commits and Escape cancels; for renaming things in place
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, q: &mut String, name: &mut String) {
//! use opencodepers_ui::TextInput;
//! ui.add(TextInput::search(q).hint("Filter nodes"));
//! if ui.add(TextInput::editable(name)).changed() { /* committed */ }
//! # }
//! ```

use crate::primitives::{accessible_name, focus_ring, state_fill, subtle_fills};
use crate::theme::ThemeExt;
use crate::{Icon, fonts};
use egui::{
    Key, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, Widget, WidgetInfo, pos2,
    vec2,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputKind {
    Standard,
    Search,
    Editable,
}

#[must_use = "add it with `ui.add`"]
pub struct TextInput<'a> {
    text: &'a mut String,
    kind: TextInputKind,
    hint: &'a str,
    width: Option<f32>,
    error: bool,
    label: Option<&'a str>,
}

impl<'a> TextInput<'a> {
    pub fn new(text: &'a mut String) -> Self {
        Self {
            text,
            kind: TextInputKind::Standard,
            hint: "",
            width: None,
            error: false,
            label: None,
        }
    }
    pub fn search(text: &'a mut String) -> Self {
        Self {
            kind: TextInputKind::Search,
            ..Self::new(text)
        }
    }
    pub fn editable(text: &'a mut String) -> Self {
        Self {
            kind: TextInputKind::Editable,
            ..Self::new(text)
        }
    }
    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }
    /// Accessible name. Not needed inside a `property_row`.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }
    /// Mark the current value as invalid.
    pub fn error(mut self, e: bool) -> Self {
        self.error = e;
        self
    }
}

/// A frameless egui text edit placed inside a component's own frame.
pub(crate) fn inner_edit(
    ui: &mut Ui,
    rect: Rect,
    id: egui::Id,
    text: &mut String,
    hint: &str,
    mono: bool,
) -> Response {
    let theme = ui.theme();
    let m = theme.metrics;
    let font = if mono {
        fonts::mono(m.font_small)
    } else {
        fonts::regular(m.font)
    };
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    child.add_sized(
        rect.size(),
        egui::TextEdit::singleline(text)
            .id(id)
            .font(font)
            .hint_text(egui::RichText::new(hint).color(theme.palette.text_faint))
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(rect.width()),
    )
}

impl Widget for TextInput<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let width = self
            .width
            .unwrap_or_else(|| ui.available_width())
            .max(m.control * 2.0);
        let id = ui.next_auto_id().with("field");
        let edit_id = id.with("edit");
        let (rect, frame) = ui.allocate_exact_size(vec2(width, m.control), Sense::hover());
        let editable = self.kind == TextInputKind::Editable;
        let editing_id = id.with("editing");
        let mut editing: bool = editable && ui.data(|d| d.get_temp(editing_id)).unwrap_or(false);

        // Editable, at rest: a focusable label.
        if editable && !editing {
            let mut r = ui.interact(rect, id, Sense::click());
            let fill = state_fill(ui, &r, subtle_fills(&p));
            ui.painter().rect_filled(rect, theme.radius, fill);
            let shown = if self.text.is_empty() {
                self.hint
            } else {
                self.text.as_str()
            };
            let color = if self.text.is_empty() {
                p.text_faint
            } else {
                p.text
            };
            ui.painter().with_clip_rect(rect).text(
                pos2(rect.left() + m.pad, rect.center().y),
                egui::Align2::LEFT_CENTER,
                shown,
                fonts::regular(m.font),
                color,
            );
            focus_ring(ui, &r, rect);
            r.widget_info(|| {
                WidgetInfo::labeled(Role::Button, ui.is_enabled(), self.text.as_str())
            });
            let start = r.double_clicked()
                || (r.has_focus()
                    && ui.input(|i| i.key_pressed(Key::F2) || i.key_pressed(Key::Enter)));
            if start && ui.is_enabled() {
                ui.data_mut(|d| {
                    d.insert_temp(editing_id, true);
                    d.insert_temp(id.with("draft"), self.text.clone());
                });
                ui.memory_mut(|mem| mem.request_focus(edit_id));
                ui.ctx().request_repaint();
            }
            r.flags.remove(egui::response::Flags::CHANGED);
            return r;
        }

        let focused = ui.memory(|mem| mem.has_focus(edit_id));
        let hovered = frame.hovered() && ui.is_enabled();
        let border = if self.error {
            p.danger_text()
        } else if focused || hovered {
            p.accent_text
        } else {
            // The outline carries 3:1 against the panel and the well.
            p.border_strong
        };
        ui.painter().rect(
            rect,
            theme.radius,
            p.well,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );

        let mut text_rect = rect.shrink2(vec2(m.pad, 1.0));
        let mut cleared = false;
        if self.kind == TextInputKind::Search {
            Icon::Search.paint(
                ui.painter(),
                pos2(rect.left() + m.pad + m.icon / 2.0, rect.center().y),
                m.icon,
                p.text_muted,
            );
            text_rect.min.x += m.icon + m.gap.max(5.0);
            if !self.text.is_empty() {
                let c = Rect::from_min_max(pos2(rect.right() - m.control, rect.top()), rect.max)
                    .shrink(2.0);
                let r = ui.interact(c, id.with("clear"), Sense::click());
                r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), "Clear"));
                ui.painter()
                    .rect_filled(c, theme.radius, state_fill(ui, &r, subtle_fills(&p)));
                Icon::Close.paint(ui.painter(), c.center(), m.icon - 2.0, p.text_muted);
                focus_ring(ui, &r, c);
                if r.clicked() {
                    self.text.clear();
                    cleared = true;
                    ui.memory_mut(|mem| mem.request_focus(edit_id));
                }
                text_rect.max.x = c.left();
            }
        }

        // egui has already dropped focus when Escape arrives, so pair this with
        // the edit's own focus state below.
        let escape = ui.input(|i| i.key_pressed(Key::Escape));
        let mut response = if editable {
            let draft_id = id.with("draft");
            let mut draft: String = ui
                .data(|d| d.get_temp(draft_id))
                .unwrap_or_else(|| self.text.clone());
            let mut r = inner_edit(ui, text_rect, edit_id, &mut draft, self.hint, false);
            r.flags.remove(egui::response::Flags::CHANGED);
            if r.lost_focus() {
                editing = false;
                if !escape && draft != *self.text {
                    *self.text = draft.clone();
                    r.mark_changed();
                }
            }
            ui.data_mut(|d| {
                d.insert_temp(draft_id, draft);
                d.insert_temp(editing_id, editing);
            });
            r
        } else {
            inner_edit(ui, text_rect, edit_id, self.text, self.hint, false)
        };
        let had_focus = response.has_focus() || response.lost_focus();
        if escape && had_focus && self.kind == TextInputKind::Search && !self.text.is_empty() {
            self.text.clear();
            cleared = true;
        }
        if cleared {
            response.mark_changed();
        }
        let fallback = if self.hint.is_empty() {
            "Text"
        } else {
            self.hint
        };
        let name = accessible_name(ui, self.label, fallback);
        ui.ctx()
            .accesskit_node_builder(edit_id, |node| node.set_label(name));
        response
    }
}
