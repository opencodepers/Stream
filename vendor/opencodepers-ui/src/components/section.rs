//! Collapsible property groups and fixed panel headings.
//!
//! Enter/Space toggles; Right expands, Left collapses.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui) {
//! use opencodepers_ui::{Icon, IconButton, SectionHeader};
//! SectionHeader::new("Trunk")
//!     .actions(|ui| { ui.add(IconButton::new(Icon::Undo, "Reset")); })
//!     .show(ui, |ui| { ui.label("properties"); });
//! SectionHeader::new("Outliner").fixed().show(ui, |_| {});
//! # }
//! ```

use crate::primitives::{focus_ring, key, own_arrows, state_fill, subtle_fills};
use crate::theme::ThemeExt;
use crate::tokens::{Mode, mix};
use crate::{Icon, fonts};
use egui::{Align, Id, Key, Layout, Response, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};

type Actions<'a> = Box<dyn FnOnce(&mut Ui) + 'a>;

#[must_use = "call `show`"]
pub struct SectionHeader<'a> {
    title: &'a str,
    fixed: bool,
    default_open: bool,
    actions: Option<Actions<'a>>,
}

impl<'a> SectionHeader<'a> {
    pub fn new(title: &'a str) -> Self {
        Self {
            title,
            fixed: false,
            default_open: true,
            actions: None,
        }
    }
    /// A panel heading that cannot collapse.
    pub fn fixed(mut self) -> Self {
        self.fixed = true;
        self
    }
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
    /// Controls aligned to the right edge of the header.
    pub fn actions(mut self, add: impl FnOnce(&mut Ui) + 'a) -> Self {
        self.actions = Some(Box::new(add));
        self
    }

    /// Draw the header and, when open, the body. Returns the header response.
    pub fn show(self, ui: &mut Ui, body: impl FnOnce(&mut Ui)) -> Response {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let id: Id = ui.make_persistent_id(("ocp-section", self.title));
        let mut open: bool =
            self.fixed || ui.data_mut(|d| *d.get_temp_mut_or(id, self.default_open));
        // A rounded box, one step lighter than the panel behind it.
        let fill = match theme.mode {
            Mode::Dark => mix(p.surface, egui::Color32::WHITE, 0.045),
            Mode::Light => egui::Color32::WHITE,
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(theme.radius)
            .outer_margin(egui::Margin::symmetric(4, 1))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), m.section), Sense::hover());
                let sense = if self.fixed {
                    Sense::hover()
                } else {
                    Sense::click()
                };
                let mut response = ui.interact(rect, id.with("header"), sense);
                let was = open;
                if !self.fixed {
                    own_arrows(ui, &response, false);
                    if response.clicked() {
                        open = !open;
                    }
                    if response.has_focus() {
                        if key(ui, Key::ArrowRight) {
                            open = true;
                        }
                        if key(ui, Key::ArrowLeft) {
                            open = false;
                        }
                    }
                    ui.painter().rect_filled(
                        rect,
                        theme.radius,
                        state_fill(ui, &response, subtle_fills(&p)),
                    );
                }
                if open != was {
                    ui.data_mut(|d| d.insert_temp(id, open));
                    response.mark_changed();
                }
                response.widget_info(|| {
                    WidgetInfo::selected(
                        Role::DisclosureTriangle,
                        ui.is_enabled(),
                        open,
                        self.title,
                    )
                });
                let mut x = rect.left() + m.panel_pad;
                if !self.fixed {
                    let icon = if open {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    };
                    icon.paint(
                        ui.painter(),
                        pos2(x + m.icon / 2.0 - 2.0, rect.center().y),
                        m.icon - 2.0,
                        p.text_muted,
                    );
                    x += m.icon + 3.0;
                }
                ui.painter().text(
                    pos2(x, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    self.title,
                    fonts::semibold(m.font),
                    p.text,
                );
                focus_ring(ui, &response, rect.shrink(2.0));
                if let Some(actions) = self.actions {
                    let area = rect.shrink2(vec2(m.panel_pad.min(8.0), 0.0));
                    let mut child = ui.new_child(
                        UiBuilder::new()
                            .max_rect(area)
                            .layout(Layout::right_to_left(Align::Center)),
                    );
                    let compact = theme.with_density(crate::Density::Dense);
                    crate::theme::scope(&mut child, compact, actions);
                }
                if open {
                    egui::Frame::NONE
                        .inner_margin(egui::Margin {
                            left: m.panel_pad as i8,
                            right: m.panel_pad as i8,
                            top: m.gap as i8,
                            bottom: m.panel_pad as i8,
                        })
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            body(ui)
                        });
                }
                response
            })
            .inner
    }
}
