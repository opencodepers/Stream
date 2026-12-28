//! Contextual help with an optional description and keyboard shortcut.
//! Appears on hover and on keyboard focus, and explains disabled controls too.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui) {
//! use opencodepers_ui::{Button, Tooltip, TooltipExt};
//! ui.add(Button::new("Bake")).tooltip_keys("Bake textures", "Ctrl+B");
//! ui.add(Button::new("Cache"))
//!     .tooltip_with(Tooltip::new("Cache").description("Stores the simulation on disk."));
//! # }
//! ```

use crate::fonts;
use crate::theme::ThemeExt;
use egui::{Response, Stroke, StrokeKind, Ui};

#[derive(Clone, Copy)]
pub struct Tooltip<'a> {
    title: &'a str,
    description: Option<&'a str>,
    shortcut: Option<&'a str>,
}

impl<'a> Tooltip<'a> {
    pub fn new(title: &'a str) -> Self {
        Self {
            title,
            description: None,
            shortcut: None,
        }
    }
    pub fn description(mut self, d: &'a str) -> Self {
        self.description = Some(d);
        self
    }
    pub fn shortcut(mut self, s: &'a str) -> Self {
        self.shortcut = Some(s);
        self
    }

    fn body(self, ui: &mut Ui) {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        ui.set_max_width(240.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(self.title)
                    .font(fonts::medium(m.font_small))
                    .color(p.text),
            );
            if let Some(s) = self.shortcut {
                keycap(ui, s);
            }
        });
        if let Some(d) = self.description {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(d)
                        .size(m.font_small)
                        .color(p.text_muted),
                )
                .wrap(),
            );
        }
    }
}

/// A small framed key name such as `Ctrl+S`.
pub fn keycap(ui: &mut Ui, text: &str) {
    let theme = ui.theme();
    let (p, m) = (theme.palette, theme.metrics);
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        fonts::mono(m.font_small - 1.0),
        p.text_muted,
    );
    let (rect, _) =
        ui.allocate_exact_size(galley.size() + egui::vec2(8.0, 2.0), egui::Sense::hover());
    ui.painter().rect(
        rect,
        theme.radius,
        p.well,
        Stroke::new(1.0, p.border_strong),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, p.text_muted);
}

pub trait TooltipExt: Sized {
    fn tooltip_with(self, tooltip: Tooltip<'_>) -> Self;
    fn tooltip(self, title: &str) -> Self {
        self.tooltip_with(Tooltip::new(title))
    }
    fn tooltip_keys(self, title: &str, shortcut: &str) -> Self {
        self.tooltip_with(Tooltip::new(title).shortcut(shortcut))
    }
}

impl TooltipExt for Response {
    fn tooltip_with(self, tooltip: Tooltip<'_>) -> Self {
        let keyboard = self.has_focus() && !self.ctx.input(|i| i.pointer.has_pointer());
        let mut t = egui::Tooltip::for_widget(&self);
        let hover = egui::Tooltip::should_show_tooltip(&self, false);
        t.popup = t.popup.open(hover || keyboard);
        t.show(|ui| tooltip.body(ui));
        self
    }
}
