//! Selectable list and table rows: an optional icon, a label, a muted detail
//! on the right and a selected state. Works for outliners, file lists and
//! simple tables.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, selected: &mut usize) {
//! use opencodepers_ui::{Icon, ListRow};
//! if ui.add(ListRow::new("Trunk").icon(Icon::Cube).detail("12 branches").selected(*selected == 1)).clicked() {
//!     *selected = 1;
//! }
//! # }
//! ```

use crate::primitives::{focus_ring, hint, state_fill};
use crate::theme::ThemeExt;
use crate::tokens::mix;
use crate::{Icon, fonts};
use egui::{Color32, Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};

#[must_use = "call `show`"]
pub struct ListRow<'a> {
    label: &'a str,
    icon: Option<Icon>,
    detail: Option<&'a str>,
    selected: bool,
    indent: f32,
}

impl<'a> ListRow<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            icon: None,
            detail: None,
            selected: false,
            indent: 0.0,
        }
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Right-aligned secondary value, for example a count or a type.
    pub fn detail(mut self, detail: &'a str) -> Self {
        self.detail = Some(detail);
        self
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// Left indent in points, for tree rows.
    pub fn indent(mut self, indent: f32) -> Self {
        self.indent = indent;
        self
    }

    /// Draw the row. A click on an enabled row returns `clicked()`.
    pub fn show(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let enabled = ui.is_enabled();
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), m.control), Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(Role::ListBoxOption, enabled, self.selected, self.label)
        });
        hint(ui, &response, "Click: select");
        if ui.is_rect_visible(rect) {
            let fills = if self.selected {
                [
                    p.accent_soft,
                    mix(p.accent_soft, p.accent, 0.14),
                    mix(p.accent_soft, p.accent, 0.28),
                ]
            } else {
                [Color32::TRANSPARENT, p.control_hover, p.control_active]
            };
            let fill = if enabled {
                state_fill(ui, &response, fills)
            } else {
                fills[0]
            };
            ui.painter().rect_filled(rect, theme.radius, fill);
            let fg = if enabled { p.text } else { p.text_faint };
            let mut x = rect.left() + self.indent + m.pad * 0.7;
            if let Some(icon) = self.icon {
                let tint = if !enabled {
                    p.text_faint
                } else if self.selected {
                    p.accent_text
                } else {
                    p.text_muted
                };
                icon.paint(
                    ui.painter(),
                    pos2(x + m.icon / 2.0, rect.center().y),
                    m.icon - 1.0,
                    tint,
                );
                x += m.icon + m.gap.max(4.0);
            }
            let detail_w = self.detail.map_or(0.0, |d| {
                let g = ui.painter().layout_no_wrap(
                    d.to_owned(),
                    fonts::regular(m.font_small),
                    if enabled { p.text_muted } else { p.text_faint },
                );
                let w = g.size().x + m.gap;
                ui.painter().galley(
                    pos2(
                        rect.right() - m.pad * 0.7 - g.size().x,
                        rect.center().y - g.size().y / 2.0,
                    ),
                    g,
                    p.text_muted,
                );
                w
            });
            let label =
                ui.painter()
                    .layout_no_wrap(self.label.to_owned(), fonts::regular(m.font), fg);
            let clip = rect
                .with_max_x(rect.right() - m.pad * 0.7 - detail_w)
                .with_min_x(x);
            ui.painter().with_clip_rect(clip).galley(
                pos2(x, rect.center().y - label.size().y / 2.0),
                label,
                fg,
            );
            focus_ring(ui, &response, rect.shrink(1.0));
        }
        response
    }
}

impl egui::Widget for ListRow<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        self.show(ui)
    }
}
