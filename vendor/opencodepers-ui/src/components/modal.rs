//! A modal dialog: a centred panel over a dimmed backdrop, with a heading and
//! a close button. Escape, the backdrop and the close button ask the app to
//! close it.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, open: &mut bool, name: &mut String) {
//! use opencodepers_ui::{Button, Modal, TextInput};
//! let out = Modal::new("Rename layer").width(380.0).show(ui.ctx(), |ui| {
//!     ui.add(TextInput::new(name).label("Layer name"));
//! });
//! if out.should_close { *open = false; }
//! # }
//! ```

use crate::theme::ThemeExt;
use crate::{Icon, IconButton, fonts};
use egui::{Color32, Context, Frame, Id, Margin, Response, Shadow, Stroke, Ui};

/// What the dialog returned this frame.
pub struct ModalResponse<R> {
    /// The value returned by the content closure.
    pub inner: R,
    /// Response of the dialog body.
    pub response: Response,
    /// True when the user asked to close: Escape, a backdrop click, the close
    /// button, or `ui.close()`.
    pub should_close: bool,
}

#[must_use = "call `show`"]
pub struct Modal<'a> {
    id: Id,
    title: &'a str,
    width: f32,
    dismissible: bool,
}

impl<'a> Modal<'a> {
    pub fn new(title: &'a str) -> Self {
        Self {
            id: Id::unique(("ocp-modal", title)),
            title,
            width: 420.0,
            dismissible: true,
        }
    }
    /// Stable identity when two dialogs share a title.
    pub fn id(mut self, id: impl std::hash::Hash + std::fmt::Debug) -> Self {
        self.id = Id::unique(("ocp-modal", id));
        self
    }
    /// Content width in points. Clamped to the screen.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    /// Show the close button in the heading. On by default.
    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    pub fn show<R>(self, ctx: &Context, add: impl FnOnce(&mut Ui) -> R) -> ModalResponse<R> {
        let theme = ThemeExt::theme(ctx);
        let (p, m) = (theme.palette, theme.metrics);
        let dark = theme.mode == crate::Mode::Dark;
        let frame = Frame::new()
            .fill(p.overlay)
            .stroke(Stroke::new(1.0, p.border_strong))
            .corner_radius(theme.overlay_radius)
            .inner_margin(Margin::same(m.panel_pad as i8))
            .shadow(Shadow {
                offset: [0, 8],
                blur: 28,
                spread: 0,
                color: Color32::from_black_alpha(if dark { 150 } else { 50 }),
            });
        let width = self.width.min(ctx.content_rect().width() - 32.0);
        let mut closed = false;
        let modal = egui::Modal::new(self.id)
            .backdrop_color(Color32::from_black_alpha(if dark { 130 } else { 70 }))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = m.gap + 1.0;
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(self.title)
                            .font(fonts::semibold(m.font + 2.0))
                            .color(p.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.dismissible
                            && ui
                                .add(IconButton::new(Icon::Close, "Close dialog"))
                                .clicked()
                        {
                            closed = true;
                        }
                    });
                });
                let (line, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter()
                    .hline(line.x_range(), line.center().y, Stroke::new(1.0, p.border));
                ui.add_space(2.0);
                add(ui)
            });
        let should_close = closed || modal.should_close();
        ModalResponse {
            inner: modal.inner,
            response: modal.response,
            should_close,
        }
    }
}
