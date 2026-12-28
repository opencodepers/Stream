//! A styled scroll area: the palette's slim solid scroll bar, with a quiet
//! well when framed and an optional max height.
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui) {
//! use opencodepers_ui::Scroll;
//! Scroll::vertical().max_height(180.0).framed(true).show(ui, |ui| {
//!     for i in 0..40 { ui.label(format!("Row {i}")); }
//! });
//! # }
//! ```

use crate::theme::ThemeExt;
use egui::{Id, ScrollArea, Ui};

#[must_use = "call `show`"]
pub struct Scroll {
    vertical: bool,
    horizontal: bool,
    id_salt: Id,
    max_height: Option<f32>,
    max_width: Option<f32>,
    auto_shrink: [bool; 2],
    framed: bool,
    offset: Option<egui::Vec2>,
}

impl Scroll {
    /// Scroll up and down only.
    pub fn vertical() -> Self {
        Self {
            horizontal: false,
            ..Self::both()
        }
    }
    /// Scroll in both directions.
    pub fn both() -> Self {
        Self {
            vertical: true,
            horizontal: true,
            id_salt: Id::unique("ocp-scroll"),
            max_height: None,
            max_width: None,
            auto_shrink: [false, false],
            framed: false,
            offset: None,
        }
    }
    /// Scroll left and right only.
    pub fn horizontal() -> Self {
        Self::both().with_vertical(false)
    }
    /// Stable identity, for scroll position memory. Use a different salt per area.
    pub fn id_salt(mut self, salt: impl std::hash::Hash + std::fmt::Debug) -> Self {
        self.id_salt = Id::unique(salt);
        self
    }
    pub fn max_height(mut self, height: f32) -> Self {
        self.max_height = Some(height);
        self
    }
    pub fn max_width(mut self, width: f32) -> Self {
        self.max_width = Some(width);
        self
    }
    /// `[shrink_width, shrink_height]`. The default keeps both false, so the
    /// area fills the space it is given.
    pub fn auto_shrink(mut self, shrink: [bool; 2]) -> Self {
        self.auto_shrink = shrink;
        self
    }
    /// Draw a well behind the content with a 3:1 outline.
    pub fn framed(mut self, framed: bool) -> Self {
        self.framed = framed;
        self
    }
    /// Force the scroll position this frame. Leave unset to keep the user's
    /// position (the default); set it to jump to a row or to restore state.
    pub fn scroll_offset(mut self, offset: egui::Vec2) -> Self {
        self.offset = Some(offset);
        self
    }
    fn with_vertical(mut self, on: bool) -> Self {
        self.vertical = on;
        self
    }

    pub fn show<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> ScrollOut<R> {
        let theme = ui.theme();
        let (p, m) = (theme.palette, theme.metrics);
        let mut area = ScrollArea::new([self.horizontal, self.vertical])
            .id_salt(self.id_salt)
            .auto_shrink(self.auto_shrink);
        if let Some(h) = self.max_height {
            area = area.max_height(h);
        }
        if let Some(w) = self.max_width {
            area = area.max_width(w);
        }
        if let Some(o) = self.offset {
            area = area.scroll_offset(o);
        }
        let out = if self.framed {
            let frame = egui::Frame::new()
                .fill(p.well)
                .stroke(egui::Stroke::new(1.0, p.border_strong))
                .corner_radius(theme.radius)
                .inner_margin(egui::Margin::same((m.pad * 0.8) as i8));
            frame.show(ui, |ui| area.show(ui, add)).inner
        } else {
            area.show(ui, add)
        };
        ScrollOut {
            inner: out.inner,
            id: out.id,
            state: out.state,
            content_size: out.content_size,
            inner_rect: out.inner_rect,
        }
    }
}

/// The result of a [`Scroll`] area.
pub struct ScrollOut<R> {
    pub inner: R,
    pub id: Id,
    pub state: egui::scroll_area::State,
    pub content_size: egui::Vec2,
    pub inner_rect: egui::Rect,
}
