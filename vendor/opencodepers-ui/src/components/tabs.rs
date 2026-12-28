//! A tab strip. The strip is one Tab stop; Left/Right and Home/End move
//! between tabs.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, tab: &mut usize) {
//! use opencodepers_ui::{Icon, Tab, Tabs};
//! ui.add(Tabs::new(tab, &[Tab::new("Shape").icon(Icon::Cube), Tab::new("Leaves")]));
//! # }
//! ```

use crate::primitives::{focus_ring, key, own_arrows, state_fill, subtle_fills};
use crate::theme::ThemeExt;
use crate::tokens::{Mode, mix};
use crate::{Icon, TooltipExt, fonts};
use egui::{Key, Response, Role, Sense, Ui, Widget, WidgetInfo, pos2, vec2};

#[derive(Clone, Copy)]
pub struct Tab<'a> {
    label: &'a str,
    icon: Option<Icon>,
    enabled: bool,
}

impl<'a> Tab<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            icon: None,
            enabled: true,
        }
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn enabled(mut self, e: bool) -> Self {
        self.enabled = e;
        self
    }
}

#[must_use = "add it with `ui.add`"]
pub struct Tabs<'a> {
    selected: &'a mut usize,
    tabs: &'a [Tab<'a>],
    vertical: bool,
}

impl<'a> Tabs<'a> {
    pub fn new(selected: &'a mut usize, tabs: &'a [Tab<'a>]) -> Self {
        Self {
            selected,
            tabs,
            vertical: false,
        }
    }
}

impl Tabs<'_> {
    /// An icon-only column, like Blender's properties editor. Every tab needs
    /// an icon; its label becomes the tooltip. Up/Down move between tabs.
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }
}

/// The next enabled tab from `from`, stepping by `dir` and wrapping.
fn step_tab(tabs: &[Tab<'_>], from: usize, dir: isize) -> usize {
    let n = tabs.len() as isize;
    (1..=n)
        .map(|k| (from as isize + dir * k).rem_euclid(n) as usize)
        .find(|&i| tabs[i].enabled)
        .unwrap_or(from)
}

impl Tabs<'_> {
    fn column(self, ui: &mut Ui, id: egui::Id) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let before = *self.selected;
        let mut focus_to = None;
        let strip = ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (i, tab) in self.tabs.iter().enumerate() {
                let on = i == *self.selected;
                let (rect, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(m.control + 2.0), Sense::hover());
                let sense = if !tab.enabled {
                    Sense::hover()
                } else if on {
                    Sense::click()
                } else {
                    Sense::CLICK
                };
                let r = ui.interact(rect, id.with(i), sense);
                r.widget_info(|| WidgetInfo::selected(Role::Tab, tab.enabled, on, tab.label));
                own_arrows(ui, &r, false);
                if r.has_focus() {
                    if key(ui, Key::ArrowDown) {
                        focus_to = Some(step_tab(self.tabs, i, 1));
                    } else if key(ui, Key::ArrowUp) {
                        focus_to = Some(step_tab(self.tabs, i, -1));
                    }
                }
                if r.clicked() {
                    *self.selected = i;
                }
                let fill = if on {
                    p.surface
                } else if tab.enabled {
                    state_fill(ui, &r, subtle_fills(&p))
                } else {
                    egui::Color32::TRANSPARENT
                };
                ui.painter().rect_filled(rect, theme.radius, fill);
                let color = if on {
                    p.text
                } else if tab.enabled {
                    p.text_muted
                } else {
                    p.text_faint
                };
                if let Some(icon) = tab.icon {
                    icon.paint(ui.painter(), rect.center(), m.icon, color);
                }
                focus_ring(ui, &r, rect);
                r.tooltip(tab.label);
            }
        });
        if let Some(i) = focus_to {
            *self.selected = i;
            ui.memory_mut(|mem| mem.request_focus(id.with(i)));
            ui.ctx().request_repaint();
        }
        let mut response = strip.response;
        if *self.selected != before {
            response.mark_changed();
        }
        response
    }
}

impl Widget for Tabs<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let id = ui.next_auto_id();
        let before = *self.selected;
        let mut focus_to = None;
        if self.vertical {
            return self.column(ui, id);
        }
        let strip = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (i, tab) in self.tabs.iter().enumerate() {
                let on = i == *self.selected;
                let color = if !tab.enabled {
                    p.text_faint
                } else if on {
                    p.text
                } else {
                    p.text_muted
                };
                let text =
                    ui.painter()
                        .layout_no_wrap(tab.label.to_owned(), fonts::medium(m.font), color);
                let icon_w = if tab.icon.is_some() {
                    m.icon + 5.0
                } else {
                    0.0
                };
                let width = text.size().x + icon_w + m.pad * 2.0;
                let (rect, _) = ui.allocate_exact_size(vec2(width, m.tab), Sense::hover());
                // Only the selected tab is in the Tab order.
                let sense = if !tab.enabled {
                    Sense::hover()
                } else if on {
                    Sense::click()
                } else {
                    Sense::CLICK
                };
                let r = ui.interact(rect, id.with(i), sense);
                r.widget_info(|| WidgetInfo::selected(Role::Tab, tab.enabled, on, tab.label));
                own_arrows(ui, &r, false);
                if r.has_focus() {
                    let next = if key(ui, Key::ArrowRight) {
                        Some(step_tab(self.tabs, i, 1))
                    } else if key(ui, Key::ArrowLeft) {
                        Some(step_tab(self.tabs, i, -1))
                    } else if key(ui, Key::Home) {
                        Some(step_tab(self.tabs, self.tabs.len() - 1, 1))
                    } else if key(ui, Key::End) {
                        Some(step_tab(self.tabs, 0, -1))
                    } else {
                        None
                    };
                    focus_to = next;
                }
                if r.clicked() {
                    *self.selected = i;
                }
                let inner = rect.shrink2(vec2(2.0, 4.0));
                // The selected tab is a filled block, as in Blender's workspace bar.
                if on {
                    let fill = match theme.mode {
                        Mode::Dark => mix(p.surface, egui::Color32::WHITE, 0.09),
                        Mode::Light => egui::Color32::WHITE,
                    };
                    ui.painter().rect_filled(inner, theme.radius, fill);
                } else if tab.enabled {
                    ui.painter().rect_filled(
                        inner,
                        theme.radius,
                        state_fill(ui, &r, subtle_fills(&p)),
                    );
                }
                let mut x = rect.left() + m.pad;
                if let Some(icon) = tab.icon {
                    icon.paint(
                        ui.painter(),
                        pos2(x + m.icon / 2.0, rect.center().y),
                        m.icon,
                        color,
                    );
                    x += icon_w;
                }
                ui.painter()
                    .galley(pos2(x, rect.center().y - text.size().y / 2.0), text, color);
                focus_ring(ui, &r, inner);
            }
        });
        if let Some(i) = focus_to {
            *self.selected = i;
            ui.memory_mut(|mem| mem.request_focus(id.with(i)));
            ui.ctx().request_repaint();
        }
        let mut response = strip.response;
        if *self.selected != before {
            response.mark_changed();
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_skip_disabled_tabs_and_wrap() {
        let t = [Tab::new("a"), Tab::new("b").enabled(false), Tab::new("c")];
        assert_eq!(step_tab(&t, 0, 1), 2);
        assert_eq!(step_tab(&t, 2, 1), 0);
        assert_eq!(step_tab(&t, 0, -1), 2);
    }
}
