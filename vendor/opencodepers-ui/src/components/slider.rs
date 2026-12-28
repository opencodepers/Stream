//! A bounded value field with a fill bar, as in Blender. Drag, click to type,
//! and the same keys as [`NumberInput`](crate::NumberInput).
//!
//! ```no_run
//! # fn f(ui: &mut egui::Ui, density: &mut f64) {
//! ui.add(opencodepers_ui::Slider::new(density, 0.0..=1.0).inline("Density")
//!     .step(0.01).decimals(2).default_value(0.5));
//! # }
//! ```

use super::number_input::NumberInput;
use crate::primitives::Join;
use egui::{Response, Ui, Widget};
use std::ops::RangeInclusive;

#[must_use = "add it with `ui.add`"]
pub struct Slider<'a>(NumberInput<'a>);

impl<'a> Slider<'a> {
    pub fn new(value: &'a mut f64, range: RangeInclusive<f64>) -> Self {
        let mut field = NumberInput::new(value).range(range).steppers(false);
        field.fill = true;
        Self(field)
    }
    pub fn step(mut self, s: f64) -> Self {
        self.0 = self.0.step(s);
        self
    }
    pub fn decimals(mut self, d: usize) -> Self {
        self.0 = self.0.decimals(d);
        self
    }
    pub fn unit(mut self, u: &'a str) -> Self {
        self.0 = self.0.unit(u);
        self
    }
    pub fn label(mut self, label: &'a str) -> Self {
        self.0 = self.0.label(label);
        self
    }
    pub fn inline(mut self, label: &'a str) -> Self {
        self.0 = self.0.inline(label);
        self
    }
    pub fn default_value(mut self, v: f64) -> Self {
        self.0 = self.0.default_value(v);
        self
    }
    pub fn width(mut self, w: f32) -> Self {
        self.0 = self.0.width(w);
        self
    }
    pub fn join(mut self, join: Join) -> Self {
        self.0 = self.0.join(join);
        self
    }
}

impl Widget for Slider<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        self.0.ui(ui)
    }
}
