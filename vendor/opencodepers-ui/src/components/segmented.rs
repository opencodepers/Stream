//! A segmented control: two to five exclusive choices in one joined bar.
//!
//! The bar is one Tab stop. Left/Right and Home/End move between enabled
//! segments; the selected segment carries the accent wash.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, view: &mut usize) {
//! use opencodepers_ui::{Segment, Segmented};
//! ui.add(Segmented::new(view, &[Segment::new("List"), Segment::new("Grid")]).label("View"));
//! # }
//! ```

use crate::primitives::{focus_ring, key, own_arrows, state_fill, step_enabled, subtle_fills};
use crate::theme::ThemeExt;
use crate::{Icon, fonts};
use egui::{Key, Response, Role, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo, pos2, vec2};

#[derive(Clone, Copy)]
pub struct Segment<'a> {
    label: &'a str,
    icon: Option<Icon>,
    enabled: bool,
}

impl<'a> Segment<'a> {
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
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

#[must_use = "add it with `ui.add`"]
pub struct Segmented<'a> {
    selected: &'a mut usize,
    segments: &'a [Segment<'a>],
    label: Option<&'a str>,
    full_width: bool,
}

impl<'a> Segmented<'a> {
    pub fn new(selected: &'a mut usize, segments: &'a [Segment<'a>]) -> Self {
        Self {
            selected,
            segments,
            label: None,
            full_width: false,
        }
    }
    /// Accessible name for the control.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }
    /// Stretch the bar to the available width.
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }
}

impl Widget for Segmented<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let enabled = ui.is_enabled();
        let id = ui.next_auto_id();
        let before = *self.selected;
        let n = self.segments.len();
        let pad = (m.pad * 0.6).round();
        // Measure every label first, so the bar has one width.
        let widths: Vec<f32> = self
            .segments
            .iter()
            .map(|s| {
                let text =
                    ui.painter()
                        .layout_no_wrap(s.label.to_owned(), fonts::medium(m.font), p.text);
                let icon_w = if s.icon.is_some() {
                    m.icon + m.gap.max(4.0)
                } else {
                    0.0
                };
                text.size().x + icon_w + m.pad * 2.0
            })
            .collect();
        let inner_w: f32 = widths.iter().sum::<f32>().max(m.control * 2.0);
        let width = if self.full_width {
            ui.available_width().max(inner_w + pad * 2.0)
        } else {
            inner_w + pad * 2.0
        };
        let (bar, _) = ui.allocate_exact_size(vec2(width, m.control + pad * 2.0), Sense::hover());
        ui.painter().rect(
            bar,
            theme.radius,
            p.well,
            Stroke::new(1.0, p.border_strong),
            StrokeKind::Inside,
        );
        let mut x = bar.left() + pad;
        let mut picked: Option<usize> = None;
        let mut focus_to: Option<usize> = None;
        let grow = if self.full_width && n > 0 {
            (bar.width() - pad * 2.0 - inner_w) / n as f32
        } else {
            0.0
        };
        let mut hit: Option<Response> = None;
        for (i, seg) in self.segments.iter().enumerate() {
            let w = widths[i] + grow;
            let rect = egui::Rect::from_min_size(pos2(x, bar.top() + pad), vec2(w, m.control));
            x += w;
            let on = i == *self.selected;
            let seg_enabled = enabled && seg.enabled;
            let mut r = ui.interact(rect, id.with(i), Sense::click());
            r.widget_info(|| WidgetInfo::selected(Role::RadioButton, seg_enabled, on, seg.label));
            own_arrows(ui, &r, false);
            if !seg_enabled {
                r.flags.remove(egui::response::Flags::CLICKED);
            }
            if r.clicked() {
                picked = Some(i);
            }
            if r.has_focus() && seg_enabled {
                let next = if key(ui, Key::ArrowRight) {
                    Some(step_enabled(n, i, 1, |j| self.segments[j].enabled))
                } else if key(ui, Key::ArrowLeft) {
                    Some(step_enabled(n, i, -1, |j| self.segments[j].enabled))
                } else if key(ui, Key::Home) {
                    Some(step_enabled(n, n - 1, 1, |j| self.segments[j].enabled))
                } else if key(ui, Key::End) {
                    Some(step_enabled(n, 0, -1, |j| self.segments[j].enabled))
                } else {
                    None
                };
                if let Some(j) = next {
                    picked = Some(j);
                    focus_to = Some(j);
                }
            }
            let fill = if on && seg_enabled {
                p.accent_soft
            } else if seg_enabled {
                state_fill(ui, &r, subtle_fills(&p))
            } else {
                egui::Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, theme.radius, fill);
            let color = if !seg_enabled {
                p.text_faint
            } else if on {
                p.accent_text
            } else {
                p.text_muted
            };
            let text =
                ui.painter()
                    .layout_no_wrap(seg.label.to_owned(), fonts::medium(m.font), color);
            let icon_w = if seg.icon.is_some() {
                m.icon + m.gap.max(4.0)
            } else {
                0.0
            };
            let mut tx = rect.center().x - (text.size().x + icon_w) / 2.0;
            if let Some(icon) = seg.icon {
                icon.paint(
                    ui.painter(),
                    pos2(tx + m.icon / 2.0, rect.center().y),
                    m.icon,
                    color,
                );
                tx += icon_w;
            }
            ui.painter()
                .galley(pos2(tx, rect.center().y - text.size().y / 2.0), text, color);
            focus_ring(ui, &r, rect.shrink(1.0));
            hit = Some(r);
        }
        let mut response =
            hit.unwrap_or_else(|| ui.interact(bar, id.with("empty"), Sense::hover()));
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
        response.flags.remove(egui::response::Flags::CLICKED);
        if picked.is_some() {
            response.mark_changed();
        }
        let name = self.label.unwrap_or("View");
        response.widget_info(|| WidgetInfo::labeled(Role::RadioGroup, enabled, name));
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_skip_disabled_segments() {
        let segs = [
            Segment::new("List"),
            Segment::new("Grid").enabled(false),
            Segment::new("Tree"),
        ];
        let on = |j: usize| segs[j].enabled;
        assert_eq!(step_enabled(segs.len(), 0, 1, on), 2);
        assert_eq!(step_enabled(segs.len(), 2, 1, on), 0);
    }
}
