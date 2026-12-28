//! Text buttons.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui) {
//! use opencodepers_ui::{Button, Icon};
//! if ui.add(Button::primary("Generate").icon(Icon::Play).shortcut("Ctrl+G")).clicked() {}
//! ui.add(Button::destructive("Delete"));
//! # }
//! ```

use crate::primitives::{focus_ring, state_fill, subtle_fills};
use crate::theme::ThemeExt;
use crate::{Icon, fonts};
use egui::{
    Color32, Response, Role, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo, pos2, vec2,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    /// The one main action in a view.
    Primary,
    #[default]
    Secondary,
    /// No chrome until hovered; for toolbars and dense lists.
    Subtle,
    Destructive,
}

#[must_use = "add it with `ui.add`"]
pub struct Button<'a> {
    label: &'a str,
    variant: ButtonVariant,
    icon: Option<Icon>,
    shortcut: Option<&'a str>,
    full_width: bool,
}

impl<'a> Button<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            variant: ButtonVariant::default(),
            icon: None,
            shortcut: None,
            full_width: false,
        }
    }
    pub fn primary(label: &'a str) -> Self {
        Self::new(label).variant(ButtonVariant::Primary)
    }
    pub fn subtle(label: &'a str) -> Self {
        Self::new(label).variant(ButtonVariant::Subtle)
    }
    pub fn destructive(label: &'a str) -> Self {
        Self::new(label).variant(ButtonVariant::Destructive)
    }
    pub fn variant(mut self, v: ButtonVariant) -> Self {
        self.variant = v;
        self
    }
    /// Leading icon.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Shortcut hint shown inside the button. Binding the key is the app's job.
    pub fn shortcut(mut self, s: &'a str) -> Self {
        self.shortcut = Some(s);
        self
    }
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }
}

impl Widget for Button<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let (fills, fg, border) = match self.variant {
            ButtonVariant::Primary => (
                [p.accent, p.accent_hover, p.accent_active],
                p.on_accent,
                Color32::TRANSPARENT,
            ),
            ButtonVariant::Secondary => (
                [p.control, p.control_hover, p.control_active],
                p.text,
                p.border,
            ),
            ButtonVariant::Subtle => (subtle_fills(&p), p.text, Color32::TRANSPARENT),
            ButtonVariant::Destructive => (
                [p.danger, p.danger_hover, p.danger_active],
                p.on_danger,
                Color32::TRANSPARENT,
            ),
        };
        let text = ui
            .painter()
            .layout_no_wrap(self.label.to_owned(), fonts::medium(m.font), fg);
        let hint = self.shortcut.map(|s| {
            ui.painter().layout_no_wrap(
                s.to_owned(),
                fonts::mono(m.font_small - 1.0),
                fg.gamma_multiply(0.75),
            )
        });
        let icon_w = if self.icon.is_some() {
            m.icon + m.gap.max(5.0)
        } else {
            0.0
        };
        let hint_w = hint.as_ref().map_or(0.0, |h| h.size().x + m.pad);
        let content = icon_w + text.size().x + hint_w;
        let mut width = content + m.pad * 2.0;
        if self.full_width {
            width = width.max(ui.available_width());
        }
        let (rect, response) = ui.allocate_exact_size(vec2(width, m.control), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), self.label));
        if ui.is_rect_visible(rect) {
            let fill = state_fill(ui, &response, fills);
            ui.painter().rect(
                rect,
                theme.radius,
                fill,
                Stroke::new(1.0, border),
                StrokeKind::Inside,
            );
            let mut x = rect.center().x - content / 2.0;
            if let Some(icon) = self.icon {
                icon.paint(
                    ui.painter(),
                    pos2(x + m.icon / 2.0, rect.center().y),
                    m.icon,
                    fg,
                );
                x += icon_w;
            }
            let text_w = text.size().x;
            ui.painter()
                .galley(pos2(x, rect.center().y - text.size().y / 2.0), text, fg);
            if let Some(h) = hint {
                ui.painter().galley(
                    pos2(x + text_w + m.pad, rect.center().y - h.size().y / 2.0),
                    h,
                    fg,
                );
            }
            focus_ring(ui, &response, rect);
        }
        response
    }
}
