//! An accent picker: a row of swatches for the app's accent presets.
//!
//! Left/Right (or Up/Down) move the choice; Home and End jump to the ends.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, index: &mut usize) {
//! use opencodepers_ui::{AccentPicker, CORE, GROVE, MUSLIN, STREAM};
//! ui.add(AccentPicker::new(index, &[CORE, GROVE, STREAM, MUSLIN]).names(true));
//! # }
//! ```

use crate::primitives::{focus_ring, hint, key, own_arrows, step_enabled};
use crate::theme::ThemeExt;
use crate::tokens::Accent;
use crate::{Icon, TooltipExt, fonts};
use egui::{
    Color32, Id, Key, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, Widget,
    WidgetInfo, pos2, vec2,
};

#[must_use = "add it with `ui.add`"]
pub struct AccentPicker<'a> {
    selected: &'a mut usize,
    accents: &'a [Accent],
    label: Option<&'a str>,
    names: bool,
}

impl<'a> AccentPicker<'a> {
    pub fn new(selected: &'a mut usize, accents: &'a [Accent]) -> Self {
        Self {
            selected,
            accents,
            label: None,
            names: false,
        }
    }
    /// Accessible name prefix, for example "App accent".
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }
    /// Show the selected accent's name to the right of the swatches.
    pub fn names(mut self, show: bool) -> Self {
        self.names = show;
        self
    }
}

fn fill_color(accent: &Accent) -> Color32 {
    Color32::from_rgb(
        (accent.fill >> 16) as u8,
        (accent.fill >> 8) as u8,
        accent.fill as u8,
    )
}

impl Widget for AccentPicker<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let enabled = ui.is_enabled();
        let id: Id = ui.next_auto_id();
        let n = self.accents.len();
        let before = *self.selected;
        let sw = (m.control - 2.0).max(16.0);
        let gap = m.gap.max(6.0);
        let name_text = if self.names {
            self.accents.get(*self.selected).map(|a| a.name)
        } else {
            None
        };
        let name_galley = name_text.map(|name| {
            ui.painter()
                .layout_no_wrap(name.to_owned(), fonts::regular(m.font_small), p.text_muted)
        });
        let name_w = name_galley
            .as_ref()
            .map_or(0.0, |g| g.size().x + m.gap * 2.0);
        let (rect, _) = ui.allocate_exact_size(
            vec2(n as f32 * (sw + gap) + name_w, m.control),
            Sense::hover(),
        );
        let mut picked: Option<usize> = None;
        let mut focus_to: Option<usize> = None;
        let mut last: Option<Response> = None;
        for (i, accent) in self.accents.iter().enumerate() {
            let r_rect = Rect::from_min_size(
                pos2(
                    rect.left() + i as f32 * (sw + gap),
                    rect.center().y - sw / 2.0,
                ),
                Vec2::splat(sw),
            );
            let on = i == *self.selected;
            let r = ui.interact(r_rect, id.with(i), Sense::click());
            r.widget_info(|| {
                let name = match self.label {
                    Some(prefix) => format!("{prefix}: {}", accent.name),
                    None => accent.name.to_owned(),
                };
                WidgetInfo::selected(Role::RadioButton, enabled, on, name)
            });
            own_arrows(ui, &r, false);
            if r.clicked() && enabled {
                picked = Some(i);
            }
            if r.has_focus() && enabled {
                let next = if key(ui, Key::ArrowRight) || key(ui, Key::ArrowDown) {
                    Some(step_enabled(n, i, 1, |_| true))
                } else if key(ui, Key::ArrowLeft) || key(ui, Key::ArrowUp) {
                    Some(step_enabled(n, i, -1, |_| true))
                } else if key(ui, Key::Home) {
                    Some(0)
                } else if key(ui, Key::End) {
                    Some(n.saturating_sub(1))
                } else {
                    None
                };
                if let Some(j) = next {
                    picked = Some(j);
                    focus_to = Some(j);
                }
            }
            let fill = fill_color(accent);
            let hover = r.hovered() && enabled;
            let down = r.is_pointer_button_down_on() && enabled;
            hint(ui, &r, "Click or arrows: choose the app accent");
            if ui.is_rect_visible(r_rect) {
                let box_rect = if down { r_rect.shrink(2.0) } else { r_rect };
                let shown = if enabled {
                    fill
                } else {
                    crate::tokens::mix(p.surface, fill, 0.45)
                };
                ui.painter().rect(
                    box_rect,
                    theme.radius,
                    shown,
                    Stroke::new(1.0, p.border_strong),
                    StrokeKind::Inside,
                );
                if on {
                    ui.painter().rect_stroke(
                        r_rect.expand(1.5),
                        theme.radius.saturating_add(2),
                        Stroke::new(2.0, if enabled { p.accent_text } else { p.text_faint }),
                        StrokeKind::Outside,
                    );
                    Icon::Check.paint(
                        ui.painter(),
                        box_rect.center(),
                        box_rect.width() - 5.0,
                        if enabled { p.on_accent } else { p.text_faint },
                    );
                } else if hover {
                    ui.painter().rect_stroke(
                        r_rect.expand(1.0),
                        theme.radius.saturating_add(2),
                        Stroke::new(1.0, p.accent_text),
                        StrokeKind::Outside,
                    );
                }
                focus_ring(ui, &r, r_rect);
            }
            last = Some(r.tooltip(accent.name));
        }
        if let Some(g) = name_galley {
            ui.painter().galley(
                pos2(
                    rect.left() + n as f32 * (sw + gap) + m.gap,
                    rect.center().y - g.size().y / 2.0,
                ),
                g,
                p.text_muted,
            );
        }
        let mut response =
            last.unwrap_or_else(|| ui.interact(rect, id.with("empty"), Sense::hover()));
        if let Some(i) = picked {
            *self.selected = i;
            ui.memory_mut(|mem| mem.request_focus(id.with(i)));
            ui.ctx().request_repaint();
        }
        if let Some(i) = focus_to {
            ui.memory_mut(|mem| mem.request_focus(id.with(i)));
            ui.ctx().request_repaint();
        }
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
    fn fill_color_reads_rgb_channels() {
        assert_eq!(
            fill_color(&crate::CORE),
            Color32::from_rgb(0x14, 0x73, 0xE6)
        );
    }
}
