//! A resizable split between two panes, with a grip handle you can drag or
//! move with the arrow keys.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, width: &mut f32) {
//! use opencodepers_ui::Splitter;
//! let out = Splitter::horizontal(width, 120.0..=420.0).default_size(220.0).show(
//!     ui,
//!     |ui| { ui.label("Outliner"); },
//!     |ui| { ui.label("Viewport"); },
//! );
//! if out.response.changed() { /* layout moved */ }
//! # }
//! ```

use crate::primitives::{focus_ring, key, own_arrows, state_fill, subtle_fills};
use crate::theme::ThemeExt;
use egui::{
    Align, CursorIcon, Key, Layout, Rect, Response, Role, Sense, Stroke, Ui, UiBuilder, Vec2,
    WidgetInfo, pos2, vec2,
};
use std::ops::RangeInclusive;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitterAxis {
    /// Panes side by side; the size is the width of the first (left) pane.
    Horizontal,
    /// Panes stacked; the size is the height of the first (top) pane.
    Vertical,
}

/// What a splitter produced this frame.
pub struct SplitterResponse<R1, R2> {
    pub first: R1,
    pub second: R2,
    /// Response of the drag handle.
    pub response: Response,
}

#[must_use = "call `show`"]
pub struct Splitter<'a> {
    size: &'a mut f32,
    range: RangeInclusive<f32>,
    axis: SplitterAxis,
    default: Option<f32>,
    label: &'a str,
}

impl<'a> Splitter<'a> {
    /// First pane on the left; `size` is its width in points.
    pub fn horizontal(size: &'a mut f32, range: RangeInclusive<f32>) -> Self {
        Self::new(size, range, SplitterAxis::Horizontal)
    }
    /// First pane on top; `size` is its height in points.
    pub fn vertical(size: &'a mut f32, range: RangeInclusive<f32>) -> Self {
        Self::new(size, range, SplitterAxis::Vertical)
    }
    fn new(size: &'a mut f32, range: RangeInclusive<f32>, axis: SplitterAxis) -> Self {
        Self {
            size,
            range,
            axis,
            default: None,
            label: "Splitter",
        }
    }
    /// The size a double-click on the handle (or Home) restores.
    pub fn default_size(mut self, size: f32) -> Self {
        self.default = Some(size);
        self
    }
    /// Accessible name for the handle.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = label;
        self
    }

    /// Split the available rect into two panes and a handle between them.
    pub fn show<R1, R2>(
        self,
        ui: &mut Ui,
        add_first: impl FnOnce(&mut Ui) -> R1,
        add_second: impl FnOnce(&mut Ui) -> R2,
    ) -> SplitterResponse<R1, R2> {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let area = ui.available_rect_before_wrap();
        let handle_id = ui.next_auto_id().with("handle");
        let (rect, _) = ui.allocate_exact_size(area.size().max(Vec2::splat(1.0)), Sense::hover());
        let gap = m.gap.clamp(4.0, 8.0);
        let total = match self.axis {
            SplitterAxis::Horizontal => rect.width(),
            SplitterAxis::Vertical => rect.height(),
        };
        let min_first = m.control * 2.0;
        let max_first = (total - gap - m.control * 2.0).max(min_first);
        let lo = (*self.range.start()).clamp(min_first, max_first);
        let hi = (*self.range.end()).clamp(lo, max_first);
        let before = (*self.size).clamp(lo, hi);
        let mut size = before;

        let (first_rect, handle_rect, second_rect) = match self.axis {
            SplitterAxis::Horizontal => {
                let a = Rect::from_min_size(rect.min, vec2(size, rect.height()));
                let h = Rect::from_min_size(
                    pos2(rect.left() + size, rect.top()),
                    vec2(gap, rect.height()),
                );
                let b = Rect::from_min_max(pos2(h.right(), rect.top()), rect.max);
                (a, h, b)
            }
            SplitterAxis::Vertical => {
                let a = Rect::from_min_size(rect.min, vec2(rect.width(), size));
                let h = Rect::from_min_size(
                    pos2(rect.left(), rect.top() + size),
                    vec2(rect.width(), gap),
                );
                let b = Rect::from_min_max(pos2(rect.left(), h.bottom()), rect.max);
                (a, h, b)
            }
        };

        let mut response = ui.interact(handle_rect, handle_id, Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Splitter, ui.is_enabled(), self.label));
        own_arrows(ui, &response, false);
        if response.dragged() {
            let delta = match self.axis {
                SplitterAxis::Horizontal => response.drag_delta().x,
                SplitterAxis::Vertical => response.drag_delta().y,
            };
            size = (size + delta).clamp(lo, hi);
        }
        if response.double_clicked()
            && let Some(d) = self.default
        {
            size = d.clamp(lo, hi);
        }
        if response.has_focus() {
            let step = if ui.input(|i| i.modifiers.shift) {
                2.0
            } else {
                8.0
            };
            let (dec, inc) = match self.axis {
                SplitterAxis::Horizontal => (key(ui, Key::ArrowLeft), key(ui, Key::ArrowRight)),
                SplitterAxis::Vertical => (key(ui, Key::ArrowUp), key(ui, Key::ArrowDown)),
            };
            if dec {
                size = (size - step).clamp(lo, hi);
            }
            if inc {
                size = (size + step).clamp(lo, hi);
            }
            if key(ui, Key::Home)
                && let Some(d) = self.default
            {
                size = d.clamp(lo, hi);
            }
        }
        *self.size = size;
        if size != before {
            response.mark_changed();
        }
        response = response.on_hover_cursor(match self.axis {
            SplitterAxis::Horizontal => CursorIcon::ResizeHorizontal,
            SplitterAxis::Vertical => CursorIcon::ResizeVertical,
        });
        crate::primitives::hint(
            ui,
            &response,
            "Drag or arrows: resize   Double-click: reset",
        );

        if ui.is_rect_visible(rect) {
            let fill = state_fill(ui, &response, subtle_fills(&p));
            ui.painter().rect_filled(handle_rect, theme.radius, fill);
            let active = response.dragged() || response.has_focus();
            let color = if active {
                p.accent_text
            } else if response.hovered() {
                p.text
            } else {
                p.text_faint
            };
            // A hairline, so the split reads as a divider at rest and as a
            // 3:1 control outline when hovered or focused.
            let line_color = if active || response.hovered() {
                p.accent_text
            } else {
                p.border_strong
            };
            let c = handle_rect.center();
            let (a, b) = match self.axis {
                SplitterAxis::Horizontal => (
                    pos2(c.x, handle_rect.top() + 2.0),
                    pos2(c.x, handle_rect.bottom() - 2.0),
                ),
                SplitterAxis::Vertical => (
                    pos2(handle_rect.left() + 2.0, c.y),
                    pos2(handle_rect.right() - 2.0, c.y),
                ),
            };
            ui.painter()
                .line_segment([a, b], Stroke::new(1.0, line_color));
            for k in -1..=1 {
                let k = k as f32 * 4.0;
                let (a, b) = match self.axis {
                    SplitterAxis::Horizontal => {
                        (pos2(c.x - 1.0, c.y + k), pos2(c.x + 1.0, c.y + k))
                    }
                    SplitterAxis::Vertical => (pos2(c.x + k, c.y - 1.0), pos2(c.x + k, c.y + 1.0)),
                };
                ui.painter().line_segment([a, b], Stroke::new(1.0, color));
            }
            focus_ring(ui, &response, handle_rect.shrink(1.0));
        }

        let mut first_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(first_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        let first = add_first(&mut first_ui);
        let mut second_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(second_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        let second = add_second(&mut second_ui);
        SplitterResponse {
            first,
            second,
            response,
        }
    }
}
