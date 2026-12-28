//! An inline banner for status, tips and errors, with an optional action and a
//! dismiss button. The banner carries an icon and text, never colour alone.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui) {
//! use opencodepers_ui::{Banner, BannerTone};
//! let out = Banner::new("Mesh exported to exports/oak_01")
//!     .tone(BannerTone::Accent)
//!     .action("Show in folder")
//!     .dismissible(true)
//!     .show(ui);
//! if out.action_clicked { /* open the folder */ }
//! if out.dismissed { /* hide the banner */ }
//! # }
//! ```

use crate::primitives::{focus_ring, hint, state_fill};
use crate::theme::ThemeExt;
use crate::tokens::{TextRole, mix};
use crate::{Icon, fonts};
use egui::{Color32, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};

/// Banner colour role. Every role meets AA contrast in both modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BannerTone {
    /// Plain information on the panel.
    #[default]
    Neutral,
    /// A tip, a success or a link to more detail, in the accent wash.
    Accent,
    /// An error that needs attention, on the danger fill.
    Danger,
}

#[must_use = "call `show`"]
pub struct Banner<'a> {
    text: &'a str,
    title: Option<&'a str>,
    tone: BannerTone,
    action: Option<&'a str>,
    dismissible: bool,
    icon: Option<Icon>,
}

/// What the user did with a banner this frame.
pub struct BannerOutcome {
    pub response: Response,
    pub action_clicked: bool,
    pub dismissed: bool,
}

impl<'a> Banner<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            title: None,
            tone: BannerTone::Neutral,
            action: None,
            dismissible: false,
            icon: None,
        }
    }
    /// Bold first line above the text.
    pub fn title(mut self, title: &'a str) -> Self {
        self.title = Some(title);
        self
    }
    pub fn tone(mut self, tone: BannerTone) -> Self {
        self.tone = tone;
        self
    }
    /// Label of a small button on the right.
    pub fn action(mut self, label: &'a str) -> Self {
        self.action = Some(label);
        self
    }
    /// Add a close button.
    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }
    /// Override the leading icon.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn show(self, ui: &mut Ui) -> BannerOutcome {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let enabled = ui.is_enabled();
        let (bg, fg, edge, default_icon) = match self.tone {
            BannerTone::Neutral => (p.control, p.text, p.border_strong, Icon::Alert),
            BannerTone::Accent => (p.accent_soft, p.text, p.accent_text, Icon::Check),
            BannerTone::Danger => (p.danger, p.on_danger, p.danger_active, Icon::Alert),
        };
        let icon = self.icon.unwrap_or(default_icon);
        let body_font = theme.font(TextRole::Detail);
        let title_font = fonts::semibold(m.font);
        let text_galley = ui.painter().layout(
            self.text.to_owned(),
            body_font.clone(),
            fg,
            ui.available_width() - m.control * 4.0,
        );
        let title_galley = self
            .title
            .map(|t| ui.painter().layout_no_wrap(t.to_owned(), title_font, fg));
        let action_galley = self.action.map(|a| {
            ui.painter()
                .layout_no_wrap(a.to_owned(), fonts::medium(m.font_small), fg)
        });
        let pad = m.panel_pad;
        let icon_w = m.icon + m.gap + 2.0;
        let action_w = action_galley
            .as_ref()
            .map_or(0.0, |g| g.size().x + m.pad * 2.0 + m.gap);
        let close_w = if self.dismissible {
            m.control + m.gap
        } else {
            0.0
        };
        let title_h = title_galley.as_ref().map_or(0.0, |g| g.size().y + 2.0);
        let content_h = title_h + text_galley.size().y;
        let height = (content_h.max(m.control) + pad * 2.0 - 2.0).max(m.control + 6.0);
        let width = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let name = self.title.unwrap_or(self.text);
        response.widget_info(|| WidgetInfo::labeled(Role::Alert, enabled, name));
        let mut action_clicked = false;
        let mut dismissed = false;
        if ui.is_rect_visible(rect) {
            ui.painter().rect(
                rect,
                theme.radius,
                if enabled { bg } else { mix(p.surface, bg, 0.5) },
                Stroke::new(1.0, edge),
                StrokeKind::Inside,
            );
            let icon_color = if self.tone == BannerTone::Accent {
                p.accent_text
            } else {
                fg
            };
            icon.paint(
                ui.painter(),
                pos2(
                    rect.left() + pad + m.icon / 2.0,
                    rect.top() + pad + m.icon / 2.0,
                ),
                m.icon,
                icon_color,
            );
            let mut y = rect.top() + pad;
            if let Some(g) = title_galley {
                let h = g.size().y;
                ui.painter()
                    .galley(pos2(rect.left() + pad + icon_w, y), g, fg);
                y += h + 2.0;
            }
            let max_text_w = (rect.width() - pad * 2.0 - icon_w - action_w - close_w).max(40.0);
            if text_galley.size().x <= max_text_w {
                ui.painter()
                    .galley(pos2(rect.left() + pad + icon_w, y), text_galley, fg);
            } else {
                let wrapped =
                    ui.painter()
                        .layout(self.text.to_owned(), body_font.clone(), fg, max_text_w);
                ui.painter()
                    .galley(pos2(rect.left() + pad + icon_w, y), wrapped, fg);
            }
            let mut right = rect.right() - pad;
            if self.dismissible {
                let close = egui::Rect::from_min_size(
                    pos2(right - m.control + 2.0, rect.top() + pad - 3.0),
                    Vec2::splat(m.control),
                );
                right -= m.control + m.gap - 2.0;
                let r = ui.interact(close, response.id.with("dismiss"), Sense::click());
                r.widget_info(|| {
                    WidgetInfo::labeled(Role::Button, enabled && ui.is_enabled(), "Dismiss")
                });
                if ui.is_rect_visible(close) {
                    ui.painter().rect_filled(
                        close,
                        theme.radius,
                        state_fill(
                            ui,
                            &r,
                            [Color32::TRANSPARENT, mix(bg, fg, 0.16), mix(bg, fg, 0.28)],
                        ),
                    );
                    Icon::Close.paint(ui.painter(), close.center(), m.icon - 2.0, fg);
                    focus_ring(ui, &r, close.shrink(2.0));
                }
                if r.clicked() {
                    dismissed = true;
                }
            }
            if let Some(g) = action_galley {
                let w = g.size().x + m.pad * 2.0;
                let a_rect = egui::Rect::from_min_size(
                    pos2(right - w, rect.center().y - m.control / 2.0 + 1.0),
                    vec2(w, m.control - 2.0),
                );
                let r = ui.interact(a_rect, response.id.with("action"), Sense::click());
                r.widget_info(|| {
                    WidgetInfo::labeled(Role::Button, enabled, self.action.unwrap_or("Action"))
                });
                if ui.is_rect_visible(a_rect) {
                    let fills = [mix(bg, fg, 0.06), mix(bg, fg, 0.2), mix(bg, fg, 0.34)];
                    ui.painter().rect(
                        a_rect,
                        theme.radius,
                        state_fill(ui, &r, fills),
                        Stroke::new(1.0, fg),
                        StrokeKind::Inside,
                    );
                    ui.painter().galley(
                        pos2(
                            a_rect.center().x - g.size().x / 2.0,
                            a_rect.center().y - g.size().y / 2.0,
                        ),
                        g,
                        fg,
                    );
                    focus_ring(ui, &r, a_rect);
                    hint(ui, &r, "Enter: run the suggested action");
                }
                if r.clicked() {
                    action_clicked = true;
                }
            }
        }
        BannerOutcome {
            response,
            action_clicked,
            dismissed,
        }
    }
}
