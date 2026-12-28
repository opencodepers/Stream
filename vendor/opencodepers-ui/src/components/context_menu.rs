//! Context menus: right-click a control or row and show a list of
//! [`MenuItem`]s. Choosing an item closes the menu.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, response: &egui::Response, renamed: &mut bool) {
//! use opencodepers_ui::{ContextMenu, MenuItem};
//! ContextMenu::new(response).show(|ui| {
//!     if ui.add(MenuItem::new("Rename").shortcut("F2")).clicked() { *renamed = true; }
//!     ui.add(MenuItem::new("Delete").danger());
//! });
//! # }
//! ```

use crate::primitives::{focus_ring, hint, state_fill, subtle_fills};
use crate::theme::ThemeExt;
use crate::{Icon, fonts};
use egui::{Popup, Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};

/// Attach a context menu to a response. Right-click opens it at the pointer.
#[derive(Clone, Copy)]
pub struct ContextMenu<'a> {
    response: &'a Response,
}

impl<'a> ContextMenu<'a> {
    pub fn new(response: &'a Response) -> Self {
        Self { response }
    }

    /// Show the menu when it is open. Returns the closure's value while open.
    pub fn show<R>(self, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        Popup::context_menu(self.response)
            .show(|ui| {
                ui.set_min_width(168.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                add(ui)
            })
            .map(|r| r.inner)
    }
}

#[must_use = "call `show`"]
pub struct MenuItem<'a> {
    label: &'a str,
    icon: Option<Icon>,
    shortcut: Option<&'a str>,
    danger: bool,
    enabled: bool,
    checked: Option<bool>,
}

impl<'a> MenuItem<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            icon: None,
            shortcut: None,
            danger: false,
            enabled: true,
            checked: None,
        }
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Shortcut hint on the right. Binding the key is the app's job.
    pub fn shortcut(mut self, shortcut: &'a str) -> Self {
        self.shortcut = Some(shortcut);
        self
    }
    /// Destructive action, in the danger text colour.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    /// A check mark before the label; for toggles in a menu.
    pub fn checked(mut self, on: bool) -> Self {
        self.checked = Some(on);
        self
    }

    /// Draw one menu row. A click on an enabled row closes the menu.
    pub fn show(self, ui: &mut Ui) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let enabled = self.enabled && ui.is_enabled();
        let fg = if !enabled {
            p.text_faint
        } else if self.danger {
            p.danger_text()
        } else {
            p.text
        };
        let height = m.control.max(22.0);
        let width = ui.available_width().max(m.control * 6.0);
        let text = ui
            .painter()
            .layout_no_wrap(self.label.to_owned(), fonts::regular(m.font), fg);
        let shortcut = self.shortcut.map(|s| {
            ui.painter().layout_no_wrap(
                s.to_owned(),
                fonts::mono(m.font_small - 1.0),
                if enabled { p.text_muted } else { p.text_faint },
            )
        });
        let (rect, mut response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(
                Role::MenuItem,
                enabled,
                self.checked.unwrap_or(false),
                self.label,
            )
        });
        if ui.is_rect_visible(rect) {
            let fill = if enabled {
                state_fill(ui, &response, subtle_fills(&p))
            } else {
                egui::Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, theme.radius, fill);
            let mut x = rect.left() + m.pad * 0.6;
            match (self.checked, self.icon) {
                (Some(on), _) => {
                    if on {
                        Icon::Check.paint(
                            ui.painter(),
                            pos2(x + m.icon / 2.0, rect.center().y),
                            m.icon - 2.0,
                            if enabled { p.accent_text } else { p.text_faint },
                        );
                    }
                    x += m.icon + m.gap;
                }
                (None, Some(icon)) => {
                    icon.paint(
                        ui.painter(),
                        pos2(x + m.icon / 2.0, rect.center().y),
                        m.icon - 1.0,
                        if enabled { p.text_muted } else { p.text_faint },
                    );
                    x += m.icon + m.gap;
                }
                (None, None) => {}
            }
            let right = shortcut.as_ref().map_or(rect.right() - m.pad, |g| {
                let gx = rect.right() - m.pad - g.size().x;
                ui.painter().galley(
                    pos2(gx, rect.center().y - g.size().y / 2.0),
                    g.clone(),
                    p.text_muted,
                );
                gx - m.gap
            });
            ui.painter().with_clip_rect(rect.with_max_x(right)).galley(
                pos2(x, rect.center().y - text.size().y / 2.0),
                text,
                fg,
            );
            focus_ring(ui, &response, rect.shrink(1.0));
        }
        hint(ui, &response, "Enter: run   Esc: close");
        if response.clicked() && enabled {
            ui.close();
        } else if !enabled {
            response.flags.remove(egui::response::Flags::CLICKED);
        }
        response
    }
}

impl egui::Widget for MenuItem<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        self.show(ui)
    }
}
