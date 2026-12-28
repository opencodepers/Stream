//! Small building blocks shared by all components: focus ring, state colours,
//! arrow-key ownership and the aligned property row.

use crate::theme::ThemeExt;
use crate::tokens::{Palette, TextRole, mix, motion};
use egui::{
    Align, Color32, EventFilter, Key, Layout, Modifiers, Rect, Response, Stroke, StrokeKind, Ui,
    Vec2,
};

/// Draw the keyboard focus ring just outside `rect`.
pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect) {
    ring(ui, response, rect, ui.theme().radius.saturating_add(2));
}

/// A focus ring that follows a shape with another corner radius.
pub fn ring(ui: &Ui, response: &Response, rect: Rect, corner: u8) {
    if response.has_focus() {
        let p = ui.theme().palette;
        ui.painter().rect_stroke(
            rect.expand(2.0),
            corner,
            Stroke::new(2.0, p.accent_text),
            StrokeKind::Outside,
        );
    }
}

/// Blend rest -> hover -> active with the standard hover motion.
pub fn state_fill(ui: &Ui, response: &Response, [rest, hover, active]: [Color32; 3]) -> Color32 {
    let theme = ui.theme();
    let t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered(),
        theme.anim(motion::FAST),
    );
    if response.is_pointer_button_down_on() {
        active
    } else if rest == Color32::TRANSPARENT {
        hover.gamma_multiply(t)
    } else {
        mix(rest, hover, t)
    }
}

/// Fill for chrome-less controls: transparent until hovered.
pub fn subtle_fills(p: &Palette) -> [Color32; 3] {
    [Color32::TRANSPARENT, p.control_hover, p.control_active]
}

/// While `response` is focused, keep arrow keys (and optionally Escape) for it
/// instead of letting egui move focus with them.
pub fn own_arrows(ui: &Ui, response: &Response, escape: bool) {
    if response.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape,
                    tab: false,
                },
            )
        });
    }
}

/// Consume a key press (repeats included) without modifiers.
pub fn key(ui: &Ui, key: Key) -> bool {
    ui.input_mut(|i| i.consume_key(Modifiers::NONE, key))
}

/// The next enabled index from `from`, stepping by `dir` and wrapping.
/// Returns `from` when no index is enabled.
pub fn step_enabled(len: usize, from: usize, dir: isize, enabled: impl Fn(usize) -> bool) -> usize {
    if len == 0 {
        return from;
    }
    let n = len as isize;
    (1..=n)
        .map(|k| (from as isize + dir * k).rem_euclid(n) as usize)
        .find(|&i| enabled(i))
        .unwrap_or(from)
}

/// Coarse (Ctrl/Cmd) or fine (Shift) multiplier for stepping and scrubbing.
pub fn step_scale(ui: &Ui) -> f64 {
    ui.input(|i| {
        if i.modifiers.shift {
            0.1
        } else if i.modifiers.command {
            10.0
        } else {
            1.0
        }
    })
}

fn row_key() -> egui::Id {
    egui::Id::unique("opencodepers-ui/row-label")
}

/// The accessible name for a control: its own label, else the enclosing
/// [`property_row`] label, else `fallback`.
pub fn accessible_name(ui: &Ui, own: Option<&str>, fallback: &str) -> String {
    own.map(str::to_owned)
        .or_else(|| ui.data(|d| d.get_temp::<String>(row_key())))
        .unwrap_or_else(|| fallback.to_owned())
}

/// A label in the shared label column followed by a control that fills the rest.
pub fn property_row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let theme = ui.theme();
    let m = theme.metrics;
    ui.horizontal(|ui| {
        let width = m.label_col.min(ui.available_width() * 0.45);
        ui.allocate_ui_with_layout(
            Vec2::new(width, m.control),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(width);
                ui.add(
                    egui::Label::new(egui::RichText::new(label).color(theme.palette.text_muted))
                        .truncate(),
                );
            },
        );
        ui.data_mut(|d| d.insert_temp(row_key(), label.to_owned()));
        let out = add(ui);
        ui.data_mut(|d| d.remove::<String>(row_key()));
        out
    })
    .inner
}

/// Help or validation text under a field. An error says what to do next and
/// carries an icon, so it does not rely on colour.
pub fn field_message(ui: &mut Ui, message: &str, error: bool) {
    let theme = ui.theme();
    let color = if error {
        theme.palette.danger_text()
    } else {
        theme.palette.text_muted
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if error {
            crate::Icon::Alert.show(ui, theme.metrics.icon - 1.0, color);
        }
        ui.add(
            egui::Label::new(
                egui::RichText::new(message)
                    .font(theme.font(TextRole::Detail))
                    .color(color),
            )
            .wrap(),
        );
    });
}

/// Where a field sits in a stack of joined fields (Blender's stacked values).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Join {
    #[default]
    Alone,
    Top,
    Middle,
    Bottom,
}

impl Join {
    pub fn corners(self, radius: u8) -> egui::CornerRadius {
        let r = radius;
        let (top, bottom) = match self {
            Join::Alone => (r, r),
            Join::Top => (r, 0),
            Join::Middle => (0, 0),
            Join::Bottom => (0, r),
        };
        egui::CornerRadius {
            nw: top,
            ne: top,
            sw: bottom,
            se: bottom,
        }
    }
}

/// Lay out joined fields with a hairline between them.
pub fn stack<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        add(ui)
    })
    .inner
}

fn hint_key() -> egui::Id {
    egui::Id::unique("opencodepers-ui/hint")
}

/// Offer mouse and keyboard help for a control while it is hovered or focused.
/// Show it in a status bar with [`current_hint`].
pub fn hint(ui: &Ui, response: &Response, text: &'static str) {
    if response.hovered() || response.has_focus() || response.dragged() {
        let pass = ui.ctx().cumulative_pass_nr();
        ui.data_mut(|d| d.insert_temp(hint_key(), (pass, text)));
    }
}

/// The hint for whatever the user is on now.
pub fn current_hint(ctx: &egui::Context) -> Option<&'static str> {
    let now = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<(u64, &'static str)>(hint_key()))
        .filter(|(pass, _)| now.saturating_sub(*pass) <= 1)
        .map(|(_, text)| text)
}
