//! Single-choice menu, optionally searchable.
//!
//! Enter, Space or Down opens it; Up/Down move, Enter picks, Escape closes.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, species: &mut usize) {
//! use opencodepers_ui::Dropdown;
//! ui.add(Dropdown::new("species", species, &["Oak", "Birch", "Pine"]).searchable());
//! # }
//! ```

use super::text_input::inner_edit;
use crate::primitives::{accessible_name, focus_ring, key, own_arrows, state_fill};
use crate::theme::ThemeExt;
use crate::{Icon, fonts};
use egui::{
    Id, Key, Popup, PopupCloseBehavior, Response, Role, Sense, Stroke, StrokeKind, Ui, Widget,
    WidgetInfo, pos2, vec2,
};

#[must_use = "add it with `ui.add`"]
pub struct Dropdown<'a, S: AsRef<str>> {
    salt: Id,
    selected: &'a mut usize,
    options: &'a [S],
    searchable: bool,
    width: Option<f32>,
    label: Option<&'a str>,
}

/// Indices of options matching the query, ignoring case.
fn matching<S: AsRef<str>>(options: &[S], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    (0..options.len())
        .filter(|&i| options[i].as_ref().to_lowercase().contains(&q))
        .collect()
}

#[derive(Clone, Default)]
struct State {
    open: bool,
    highlight: usize,
    query: String,
}

impl<'a, S: AsRef<str>> Dropdown<'a, S> {
    pub fn new(
        id_salt: impl std::hash::Hash + std::fmt::Debug,
        selected: &'a mut usize,
        options: &'a [S],
    ) -> Self {
        Self {
            salt: Id::unique(id_salt),
            selected,
            options,
            searchable: false,
            width: None,
            label: None,
        }
    }
    pub fn searchable(mut self) -> Self {
        self.searchable = true;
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
}

impl<S: AsRef<str>> Widget for Dropdown<'_, S> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let width = self
            .width
            .unwrap_or_else(|| ui.available_width())
            .max(m.control * 2.0);
        let (rect, mut response) = ui.allocate_exact_size(vec2(width, m.control), Sense::click());
        let id = response.id.with(self.salt);
        let search_id = id.with("search");
        let mut state: State = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        let current = self.options.get(*self.selected).map_or("", |s| s.as_ref());

        let mut opened = false;
        if response.clicked() {
            state.open = !state.open;
            opened = state.open;
        }
        if !state.open && response.has_focus() && key(ui, Key::ArrowDown) {
            state.open = true;
            opened = true;
        }
        if opened {
            state.highlight = *self.selected;
            state.query.clear();
            if self.searchable {
                ui.memory_mut(|mem| mem.request_focus(search_id));
            } else {
                response.request_focus();
            }
            ui.ctx().request_repaint();
        }

        crate::primitives::hint(
            ui,
            &response,
            "Click: open   Up/Down: move   Enter: choose   Esc: close",
        );
        let fill = state_fill(
            ui,
            &response,
            [p.control, p.control_hover, p.control_active],
        );
        let border = if state.open {
            p.accent_text
        } else {
            p.border_strong
        };
        ui.painter().rect(
            rect,
            theme.radius,
            fill,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        let text_clip = rect.with_max_x(rect.right() - m.icon - m.pad);
        ui.painter().with_clip_rect(text_clip).text(
            pos2(rect.left() + m.pad, rect.center().y),
            egui::Align2::LEFT_CENTER,
            current,
            fonts::regular(m.font),
            p.text,
        );
        Icon::ChevronDown.paint(
            ui.painter(),
            pos2(rect.right() - m.pad - m.icon / 2.0, rect.center().y),
            m.icon - 1.0,
            p.text_muted,
        );
        focus_ring(ui, &response, rect);

        let mut picked = None;
        if state.open {
            own_arrows(ui, &response, true);
            let visible = matching(self.options, &state.query);
            let mut pos = visible
                .iter()
                .position(|&i| i == state.highlight)
                .unwrap_or(0);
            let mut moved = opened;
            if !visible.is_empty() {
                if key(ui, Key::ArrowDown) && !opened {
                    pos = (pos + 1) % visible.len();
                    moved = true;
                }
                if key(ui, Key::ArrowUp) {
                    pos = (pos + visible.len() - 1) % visible.len();
                    moved = true;
                }
                state.highlight = visible[pos];
                if !opened && key(ui, Key::Enter) {
                    picked = Some(state.highlight);
                }
            }
            let mut open = state.open;
            Popup::from_response(&response)
                .id(id.with("popup"))
                .open_bool(&mut open)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .gap(2.0)
                .width(width)
                .show(|ui| {
                    ui.set_width(width - 12.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if self.searchable {
                        let (r, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), m.control),
                            Sense::hover(),
                        );
                        ui.painter().rect(
                            r,
                            theme.radius,
                            p.well,
                            Stroke::new(1.0, p.border_strong),
                            StrokeKind::Inside,
                        );
                        if inner_edit(
                            ui,
                            r.shrink2(vec2(m.pad, 1.0)),
                            search_id,
                            &mut state.query,
                            "Search",
                            false,
                        )
                        .changed()
                        {
                            state.highlight = matching(self.options, &state.query)
                                .first()
                                .copied()
                                .unwrap_or(0);
                        }
                        ui.add_space(3.0);
                    }
                    let shown = matching(self.options, &state.query);
                    if shown.is_empty() {
                        ui.label(
                            egui::RichText::new("No matches")
                                .size(m.font_small)
                                .color(p.text_muted),
                        );
                    }
                    egui::ScrollArea::vertical()
                        .max_height(m.control * 9.0)
                        .show(ui, |ui| {
                            for i in shown {
                                let label = self.options[i].as_ref();
                                let (r, item) = ui.allocate_exact_size(
                                    vec2(ui.available_width(), m.control),
                                    Sense::CLICK,
                                );
                                let on = i == *self.selected;
                                item.widget_info(|| {
                                    WidgetInfo::selected(Role::ListBoxOption, true, on, label)
                                });
                                if item.hovered()
                                    && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO)
                                {
                                    state.highlight = i;
                                }
                                if i == state.highlight {
                                    ui.painter().rect_filled(r, theme.radius, p.accent_soft);
                                    if moved {
                                        ui.scroll_to_rect(r, None);
                                    }
                                }
                                ui.painter().text(
                                    pos2(r.left() + m.pad, r.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    label,
                                    fonts::regular(m.font),
                                    p.text,
                                );
                                if on {
                                    Icon::Check.paint(
                                        ui.painter(),
                                        pos2(r.right() - m.icon, r.center().y),
                                        m.icon - 2.0,
                                        p.accent_text,
                                    );
                                }
                                if item.clicked() {
                                    picked = Some(i);
                                }
                            }
                        });
                });
            state.open = open && picked.is_none() && !ui.input(|i| i.key_pressed(Key::Tab));
            if !state.open {
                response.request_focus();
            }
        }

        if let Some(i) = picked
            && i != *self.selected
        {
            *self.selected = i;
            response.mark_changed();
        }
        let current = self.options.get(*self.selected).map_or("", |s| s.as_ref());
        let name = accessible_name(ui, self.label, "Choice");
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::ComboBox, ui.is_enabled(), &name);
            info.current_text_value = Some(current.to_owned());
            info
        });
        ui.data_mut(|d| d.insert_temp(id, state));
        response
    }
}

#[cfg(test)]
mod tests {
    use super::matching;

    #[test]
    fn search_ignores_case_and_outer_space() {
        let o = ["Silver Birch", "English Oak", "Birch"];
        assert_eq!(matching(&o, " birch "), vec![0, 2]);
        assert_eq!(matching(&o, ""), vec![0, 1, 2]);
        assert!(matching(&o, "elm").is_empty());
    }
}
