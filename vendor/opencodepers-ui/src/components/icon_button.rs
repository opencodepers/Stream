//! Square, icon-only controls. A label is mandatory: it is the accessible name
//! and the tooltip.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, grid: &mut bool) {
//! use opencodepers_ui::{Icon, IconButton};
//! if ui.add(IconButton::new(Icon::Grid, "Grid").selected(*grid).shortcut("G")).clicked() {
//!     *grid = !*grid;
//! }
//! # }
//! ```

use crate::primitives::{focus_ring, state_fill, subtle_fills};
use crate::theme::ThemeExt;
use crate::{ButtonVariant, Icon, TooltipExt};
use egui::{Color32, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, Widget, WidgetInfo};

#[must_use = "add it with `ui.add`"]
pub struct IconButton<'a> {
    icon: Icon,
    label: &'a str,
    variant: ButtonVariant,
    selected: Option<bool>,
    shortcut: Option<&'a str>,
}

impl<'a> IconButton<'a> {
    pub fn new(icon: Icon, label: &'a str) -> Self {
        Self {
            icon,
            label,
            variant: ButtonVariant::Subtle,
            selected: None,
            shortcut: None,
        }
    }
    pub fn variant(mut self, v: ButtonVariant) -> Self {
        self.variant = v;
        self
    }
    /// Make this a two-state button and set whether it is on.
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = Some(on);
        self
    }
    pub fn shortcut(mut self, s: &'a str) -> Self {
        self.shortcut = Some(s);
        self
    }
}

impl Widget for IconButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let (mut fills, mut fg, border) = match self.variant {
            ButtonVariant::Primary => (
                [p.accent, p.accent_hover, p.accent_active],
                p.on_accent,
                Color32::TRANSPARENT,
            ),
            ButtonVariant::Secondary => (
                [p.control, p.control_hover, p.control_active],
                p.text,
                p.border_strong,
            ),
            ButtonVariant::Subtle => (subtle_fills(&p), p.text_muted, Color32::TRANSPARENT),
            ButtonVariant::Destructive => (subtle_fills(&p), p.danger, Color32::TRANSPARENT),
        };
        if self.selected == Some(true) {
            fills = [p.accent_soft, p.accent_soft, p.control_active];
            fg = p.accent_text;
        }
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(m.control), Sense::click());
        response.widget_info(|| match self.selected {
            Some(on) => WidgetInfo::selected(Role::Button, ui.is_enabled(), on, self.label),
            None => WidgetInfo::labeled(Role::Button, ui.is_enabled(), self.label),
        });
        if ui.is_rect_visible(rect) {
            let fill = state_fill(ui, &response, fills);
            ui.painter().rect(
                rect,
                theme.radius,
                fill,
                Stroke::new(1.0, border),
                StrokeKind::Inside,
            );
            if response.hovered()
                && self.variant == ButtonVariant::Subtle
                && self.selected != Some(true)
            {
                fg = p.text;
            }
            self.icon.paint(ui.painter(), rect.center(), m.icon, fg);
            focus_ring(ui, &response, rect);
        }
        match self.shortcut {
            Some(k) => response.tooltip_keys(self.label, k),
            None => response.tooltip(self.label),
        }
    }
}
