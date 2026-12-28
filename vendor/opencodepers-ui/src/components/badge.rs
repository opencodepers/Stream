//! Short status labels: counts, versions, states. Read-only, never clickable.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui) {
//! use opencodepers_ui::{Badge, BadgeTone};
//! ui.add(Badge::new("v0.2.0"));
//! ui.add(Badge::new("Saved").tone(BadgeTone::Accent));
//! ui.add(Badge::new("2 errors").tone(BadgeTone::Danger));
//! # }
//! ```

use crate::theme::ThemeExt;
use crate::tokens::mix;
use crate::{Icon, fonts};
use egui::{Response, Role, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo, vec2};

/// Badge colour role. Every role meets AA contrast in both modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BadgeTone {
    /// Quiet count or version, on a control fill.
    #[default]
    Neutral,
    /// Positive or active state, in the accent wash.
    Accent,
    /// Error or destructive state, on the danger fill.
    Danger,
}

#[must_use = "add it with `ui.add`"]
pub struct Badge<'a> {
    label: &'a str,
    tone: BadgeTone,
    icon: Option<Icon>,
}

impl<'a> Badge<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            tone: BadgeTone::Neutral,
            icon: None,
        }
    }
    pub fn tone(mut self, tone: BadgeTone) -> Self {
        self.tone = tone;
        self
    }
    /// Small leading icon, for example `Icon::Check`.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
}

impl Widget for Badge<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let enabled = ui.is_enabled();
        let (fill, fg, border) = match self.tone {
            BadgeTone::Neutral => (p.control, p.text_muted, p.border_strong),
            BadgeTone::Accent => (p.accent_soft, p.accent_text, p.accent_soft),
            BadgeTone::Danger => (p.danger, p.on_danger, p.danger),
        };
        let (fill, fg) = if enabled {
            (fill, fg)
        } else {
            (mix(p.surface, p.control, 0.5), p.text_faint)
        };
        let font = fonts::medium(m.font_small - 0.5);
        let text = ui.painter().layout_no_wrap(self.label.to_owned(), font, fg);
        let height = (m.font_small + 8.0).round();
        let pad = (m.pad * 0.65).round();
        let icon_w = if self.icon.is_some() {
            m.font_small + 4.0
        } else {
            0.0
        };
        let width = text.size().x + icon_w + pad * 2.0;
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, enabled, self.label));
        if ui.is_rect_visible(rect) {
            ui.painter().rect(
                rect,
                (height / 2.0).min(255.0) as u8,
                fill,
                Stroke::new(1.0, border),
                StrokeKind::Inside,
            );
            let mut x = rect.left() + pad;
            if let Some(icon) = self.icon {
                icon.paint(
                    ui.painter(),
                    egui::pos2(x + m.font_small / 2.0, rect.center().y),
                    m.font_small,
                    fg,
                );
                x += icon_w;
            }
            ui.painter().galley(
                egui::pos2(x, rect.center().y - text.size().y / 2.0),
                text,
                fg,
            );
        }
        response
    }
}
