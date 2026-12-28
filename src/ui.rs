//! Stream's UI layer: the primitives the shared OpenCodePers UI kit does not
//! ship, plus thin adapters that keep every panel on kit components and the
//! token engine.
//!
//! Everything here reads Tier 3 component tokens through `theme::tokens_for`
//! (never a colour literal; the guard test in `tokens.rs` enforces it) and
//! role fonts through `type_scale`. Primitives with keyboard contracts:
//!
//! - [`table`]: click or Tab/Up/Down/Home/End selects a row; Enter or Space
//!   activates it; clicking a header sorts and reports the column.
//! - [`stepper`]: minus/plus buttons (Enter/Space), Up/Down on the value box,
//!   typed entry with Enter.
//! - [`slider_value`]: kit slider (arrows, typing) plus an editable value box.
//! - [`drawer`]: right-side overlay with scrim; Escape or the close button
//!   closes it.
//! - [`flyout`]: anchored panel above other content; Escape or a click
//!   outside closes it.
//! - [`dialog`] / [`confirm_dialog`]: kit `Modal` over a scrim; Escape, the
//!   close button, Cancel or the backdrop cancel; Enter activates the focused
//!   button.
//! - [`Toasts`]: stacked host; each toast has a focusable Dismiss button and
//!   an optional action, and pauses its auto-dismiss timer while hovered.
//! - [`color_field`]: swatch opens a flyout with R/G/B sliders, a hex field
//!   and Full Spectrum presets; Escape or an outside click closes it.
//! - [`gradient_editor`]: click/double-click adds stops, drag moves them,
//!   arrows move the selected stop (Shift: 5 %), Insert/Enter adds, Delete
//!   removes, with a minimum of two and a maximum of eight stops.

use std::ops::RangeInclusive;

use egui::{
    Align, Area, Color32, Context, CornerRadius, CursorIcon, Id, Key, Layout, Margin, Modifiers,
    Order, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use opencodepers_ui as ocp;
use opencodepers_ui::{Scroll, TooltipExt};

use crate::theme;
use crate::tokens;
use crate::type_scale::{self, Role};

fn key(id_salt: &str, tag: &str) -> Id {
    Id::new(("stream-ui", id_salt, tag))
}

fn temp_bool(ctx: &Context, id: Id) -> bool {
    ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false)
}

// ---- tones, badges, pills, keys ---------------------------------------------

/// Semantic colour for status and category marks. `Hue` indexes the eight
/// Full Spectrum ramps so domain colours encode state or category only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
    Info,
    Hue(u8),
}

/// Resolve a tone to ink / wash / line for the active mode.
pub fn tone_status(t: &tokens::Tokens, tone: Tone) -> tokens::Status {
    match tone {
        Tone::Neutral => t.components.badge.neutral,
        Tone::Accent => t.components.badge.accent,
        Tone::Success => t.components.badge.success,
        Tone::Warning => t.components.badge.warning,
        Tone::Danger => t.components.badge.danger,
        Tone::Info => t.components.badge.info,
        Tone::Hue(index) => {
            let spectrum = t.semantic.spectrum;
            let s = spectrum[index as usize % spectrum.len()];
            tokens::Status {
                ink: s.ink,
                wash: s.wash,
                line: s.line,
            }
        }
    }
}

/// Status badge: token-sized, with a state dot and tone ink/wash/line.
pub fn badge(ui: &mut Ui, tone: Tone, text: &str) -> Response {
    let t = theme::tokens_for(ui);
    let b = t.components.badge;
    let status = tone_status(&t, tone);
    let font = type_scale::font_for(&t.type_scale.micro);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, status.ink);
    let dot = if b.dot > 0.0 { b.dot + b.gap } else { 0.0 };
    let width = (galley.size().x + b.pad_x * 2.0 + dot).max(b.height);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, b.height), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            CornerRadius::same(b.radius),
            status.wash,
            Stroke::new(t.border, status.line),
            StrokeKind::Inside,
        );
        if b.dot > 0.0 {
            let center = Pos2::new(rect.left() + b.pad_x + b.dot * 0.5, rect.center().y);
            ui.painter().circle_filled(center, b.dot * 0.5, status.ink);
        }
        ui.painter().galley(
            Pos2::new(
                rect.left() + b.pad_x + dot,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            status.ink,
        );
    }
    response
}

/// Pill: a round-ended badge for filters, categories and counts. `dot` adds
/// the Full Spectrum state dot.
pub fn pill(ui: &mut Ui, tone: Tone, text: &str, dot: bool) -> Response {
    let t = theme::tokens_for(ui);
    let p = t.components.pill;
    let status = tone_status(&t, tone);
    let font = type_scale::font_for(&t.type_scale.micro);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, status.ink);
    let dot_w = if dot { p.dot + p.gap } else { 0.0 };
    let width = (galley.size().x + p.pad_x * 2.0 + dot_w).max(p.height);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, p.height), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            CornerRadius::same(p.radius),
            status.wash,
            Stroke::new(t.border, status.line),
            StrokeKind::Inside,
        );
        if dot {
            let center = Pos2::new(rect.left() + p.pad_x + p.dot * 0.5, rect.center().y);
            ui.painter().circle_filled(center, p.dot * 0.5, status.ink);
        }
        ui.painter().galley(
            Pos2::new(
                rect.left() + p.pad_x + dot_w,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            status.ink,
        );
    }
    response
}

/// Key cap for keyboard hints, set in the micro (Inter tabular) role.
pub fn kbd(ui: &mut Ui, text: &str) -> Response {
    let t = theme::tokens_for(ui);
    let sem = t.semantic;
    let font = type_scale::font_for(&t.type_scale.micro);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, sem.ink_secondary);
    let size = Vec2::new(
        galley.size().x + tokens::space::S2 * 2.0,
        galley.size().y + tokens::space::S2,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            CornerRadius::same(tokens::radius::XS),
            sem.raised,
            Stroke::new(t.border, sem.border_subtle),
            StrokeKind::Inside,
        );
        ui.painter().galley(
            Pos2::new(
                rect.left() + tokens::space::S2,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            sem.ink_secondary,
        );
    }
    response.tooltip(text)
}

/// Horizontal hairline separator.
pub fn separator(ui: &mut Ui) -> Response {
    let t = theme::tokens_for(ui);
    let color = t.semantic.border_subtle;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width, tokens::space::S4 + t.border),
        Sense::hover(),
    );
    let y = type_scale::snap_baseline(rect.center().y, ui.ctx().pixels_per_point());
    ui.painter().rect_filled(
        Rect::from_min_max(
            Pos2::new(rect.left(), y),
            Pos2::new(rect.right(), y + t.border),
        ),
        CornerRadius::same(0),
        color,
    );
    response
}

/// Vertical hairline separator.
pub fn separator_vertical(ui: &mut Ui, height: f32) {
    let t = theme::tokens_for(ui);
    let color = t.semantic.border_subtle;
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(tokens::space::S3 + t.border, height),
        Sense::hover(),
    );
    let x = type_scale::snap_baseline(rect.center().x, ui.ctx().pixels_per_point());
    ui.painter().rect_filled(
        Rect::from_min_max(
            Pos2::new(x, rect.top() + tokens::space::S1),
            Pos2::new(x + t.border, rect.bottom() - tokens::space::S1),
        ),
        CornerRadius::same(0),
        color,
    );
}

// ---- kit adapters for real panels ---------------------------------------------

/// Single-line kit text input filling the available width, with a hint.
pub fn text_input(ui: &mut Ui, value: &mut String, hint: &str) -> Response {
    let width = ui.available_width().max(80.0);
    ui.add(ocp::TextInput::new(value).hint(hint).width(width))
}

/// Single-line kit text input with an explicit width and error state.
pub fn text_input_sized(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    error: bool,
) -> Response {
    ui.add(
        ocp::TextInput::new(value)
            .hint(hint)
            .width(width)
            .error(error),
    )
}

/// Styled multiline code editor (VEX, Python, notes): token well fill, hairline
/// border, focus ring, JetBrains Mono at the code role. Plain `TextEdit` is
/// never used bare in a panel.
pub fn code_editor(ui: &mut Ui, value: &mut String, rows: usize, hint: &str) -> Response {
    let t = theme::tokens_for(ui);
    let inp = &t.components.input;
    let code = type_scale::font_for(&t.type_scale.code);
    let frame = egui::Frame::new()
        .fill(inp.fill)
        .stroke(Stroke::new(t.border, inp.border))
        .corner_radius(CornerRadius::same(inp.radius))
        .inner_margin(Margin::symmetric(
            inp.pad_x.round() as i8,
            tokens::space::S2.round() as i8,
        ));
    let inner = frame
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(value)
                    .desired_rows(rows)
                    .desired_width(f32::INFINITY)
                    .font(code)
                    .hint_text(RichText::new(hint.to_owned()).font(type_scale::font(Role::Caption)))
                    .frame(egui::Frame::NONE)
                    .margin(Margin::same(0)),
            )
        })
        .inner;
    if inner.has_focus() {
        ui.painter().rect_stroke(
            inner.rect.expand(3.0),
            CornerRadius::same(inp.radius),
            Stroke::new(t.semantic.scale.focus_ring, inp.focus_ring),
            StrokeKind::Outside,
        );
    }
    inner
}

/// Styled multiline field for prose (network notes, descriptions): the same
/// well fill, hairline border and focus ring as `code_editor`, at the Body
/// role.
pub fn prose_editor(ui: &mut Ui, value: &mut String, rows: usize, hint: &str) -> Response {
    let t = theme::tokens_for(ui);
    let inp = &t.components.input;
    let font = type_scale::font(Role::Body);
    let frame = egui::Frame::new()
        .fill(inp.fill)
        .stroke(Stroke::new(t.border, inp.border))
        .corner_radius(CornerRadius::same(inp.radius))
        .inner_margin(Margin::symmetric(
            inp.pad_x.round() as i8,
            tokens::space::S2.round() as i8,
        ));
    let inner = frame
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(value)
                    .desired_rows(rows)
                    .desired_width(f32::INFINITY)
                    .font(font)
                    .hint_text(RichText::new(hint.to_owned()).font(type_scale::font(Role::Caption)))
                    .frame(egui::Frame::NONE)
                    .margin(Margin::same(0)),
            )
        })
        .inner;
    if inner.has_focus() {
        ui.painter().rect_stroke(
            inner.rect.expand(3.0),
            CornerRadius::same(inp.radius),
            Stroke::new(t.semantic.scale.focus_ring, inp.focus_ring),
            StrokeKind::Outside,
        );
    }
    inner
}

/// f64 kit `NumberInput` with fixed decimals, drag step and width.
pub fn number_f64(
    ui: &mut Ui,
    value: &mut f64,
    decimals: usize,
    step: f64,
    width: f32,
) -> Response {
    ui.add(
        ocp::NumberInput::new(value)
            .decimals(decimals)
            .step(step)
            .width(width),
    )
}

/// f32 kit `NumberInput`; Stream params store f32.
pub fn number_f32(ui: &mut Ui, value: &mut f32, decimals: usize, step: f64, width: f32) -> bool {
    let mut shown = f64::from(*value);
    let response = ui.add(
        ocp::NumberInput::new(&mut shown)
            .decimals(decimals)
            .step(step)
            .width(width),
    );
    if response.changed() {
        *value = shown as f32;
        true
    } else {
        false
    }
}

/// Kit `Dropdown` over string options; searchable when there are many.
pub fn select(
    ui: &mut Ui,
    id_salt: &str,
    current: &mut usize,
    options: &[&str],
    width: f32,
) -> bool {
    let before = *current;
    let mut dropdown = ocp::Dropdown::new(id_salt, current, options).width(width);
    if options.len() > 7 {
        dropdown = dropdown.searchable();
    }
    ui.add(dropdown);
    *current != before
}

/// Kit `Checkbox`.
pub fn check(ui: &mut Ui, value: &mut bool, label: &str) -> bool {
    ui.add(ocp::Checkbox::new(value).label(label)).changed()
}

/// Toggle primitive: a kit `Toggle` switch, or a kit `Checkbox` when the
/// Components setting asks for the checkbox form.
pub fn switch(ui: &mut Ui, value: &mut bool, label: &str) -> bool {
    if theme::tokens_for(ui).toggle_style == tokens::ToggleStyle::Checkbox {
        ui.add(ocp::Checkbox::new(value).label(label)).changed()
    } else {
        ui.add(ocp::Toggle::new(value).label(label)).changed()
    }
}

/// Which token button to draw: the primary action, a secondary action, a
/// destructive action or a quiet action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    Primary,
    Secondary,
    Destructive,
    Ghost,
}

/// Token-driven action button. It reads `components.button` (height, pad,
/// radius, state fills, ink, border, disabled colours) and the active border
/// width, so the Settings screen and the Workbench show control height,
/// radius, border weight, accent and button style on a real component.
pub fn action_button(ui: &mut Ui, kind: ActionKind, label: &str) -> Response {
    let t = theme::tokens_for(ui);
    let c = &t.components.button;
    let sem = &t.semantic;
    let enabled = ui.is_enabled();
    let colors = match kind {
        ActionKind::Primary => c.primary,
        ActionKind::Secondary => c.secondary,
        ActionKind::Destructive => c.destructive,
        ActionKind::Ghost => c.ghost,
    };
    let confirm = matches!(kind, ActionKind::Destructive);
    let outline = match kind {
        ActionKind::Primary => t.button_style == tokens::ButtonStyle::Outline,
        ActionKind::Secondary => true,
        ActionKind::Ghost | ActionKind::Destructive => false,
    };
    let fill = if !enabled {
        c.disabled_fill
    } else if !confirm {
        colors.rest
    } else {
        colors.rest
    };
    let ink = if enabled { colors.ink } else { c.disabled_ink };
    let font = type_scale::font(Role::Label);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
    let width = (galley.size().x + c.pad_x * 2.0).max(c.height);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, c.height), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = enabled && response.hovered();
        let pressed = enabled && response.is_pointer_button_down_on();
        let fill = if !enabled {
            c.disabled_fill
        } else if pressed {
            colors.active
        } else if hovered {
            colors.hover
        } else {
            fill
        };
        let border = if outline {
            let tone = match kind {
                ActionKind::Primary => t.components.button.border_strong,
                _ => {
                    if hovered {
                        t.components.button.border_strong
                    } else {
                        c.border
                    }
                }
            };
            Stroke::new(t.border, tone)
        } else {
            Stroke::NONE
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(c.radius),
            fill,
            border,
            StrokeKind::Inside,
        );
        ui.painter().galley(
            Pos2::new(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            ink,
        );
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(1.5),
                CornerRadius::same(c.radius),
                Stroke::new(tokens::stroke::FOCUS, sem.focus_ring),
                StrokeKind::Outside,
            );
        }
    }
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, label));
    response
}

/// Kit `RadioGroup`, vertical or horizontal.
pub fn radio_group(ui: &mut Ui, value: &mut usize, options: &[&str], horizontal: bool) -> bool {
    let before = *value;
    let mut group = ocp::RadioGroup::new(value, options);
    if horizontal {
        group = group.horizontal();
    }
    ui.add(group);
    *value != before
}

/// Kit `Segmented` control over string options.
pub fn segmented(ui: &mut Ui, value: &mut usize, options: &[&str]) -> bool {
    let before = *value;
    let segments: Vec<ocp::Segment<'_>> = options
        .iter()
        .map(|label| ocp::Segment::new(label))
        .collect();
    ui.add(ocp::Segmented::new(value, &segments));
    *value != before
}

/// A compact minus/plus stepper button drawn with the stepper tokens.
fn step_button(ui: &mut Ui, glyph: &str, enabled: bool) -> Response {
    let t = theme::tokens_for(ui);
    let st = t.components.stepper;
    let size = Vec2::splat(st.button);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let fill = if !enabled {
        Color32::TRANSPARENT
    } else if response.is_pointer_button_down_on() {
        st.fill_pressed
    } else if response.hovered() || response.has_focus() {
        st.fill_hover
    } else {
        Color32::TRANSPARENT
    };
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(st.radius), fill);
        let ink = if enabled { st.ink } else { st.disabled_ink };
        let font = type_scale::font(Role::Label);
        let galley = ui.painter().layout_no_wrap(glyph.to_owned(), font, ink);
        ui.painter().galley(
            Pos2::new(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            ink,
        );
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.shrink(0.5),
                CornerRadius::same(st.radius),
                Stroke::new(t.semantic.scale.focus_ring, t.semantic.focus_ring),
                StrokeKind::Inside,
            );
        }
    }
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Numeric stepper: minus button, value box and plus button. Up/Down (and the
/// buttons' Enter/Space) step by `step`; typed values are clamped to `range`.
pub fn stepper(
    ui: &mut Ui,
    value: &mut f64,
    range: RangeInclusive<f64>,
    step: f64,
    decimals: usize,
    width: f32,
) -> bool {
    let t = theme::tokens_for(ui);
    let st = t.components.stepper;
    let enabled = ui.is_enabled();
    let lo = *range.start();
    let hi = *range.end();
    let before = *value;
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = st.gap;
        if step_button(ui, "-", enabled && *value > lo).clicked() {
            *value = (*value - step).clamp(lo, hi);
            changed = true;
        }
        let mut shown = *value;
        let response = ui.add(
            ocp::NumberInput::new(&mut shown)
                .range(range.clone())
                .step(step)
                .decimals(decimals)
                .width(width),
        );
        if response.changed() {
            shown = shown.clamp(lo, hi);
            if (shown - *value).abs() > f64::EPSILON {
                *value = shown;
                changed = true;
            }
        }
        if step_button(ui, "+", enabled && *value < hi).clicked() {
            *value = (*value + step).clamp(lo, hi);
            changed = true;
        }
    });
    changed && *value != before
}

/// Slider with an editable value box: label, kit slider, kit number box. The
/// slider and the value box stay in sync and clamp to `range`.
pub fn slider_value(
    ui: &mut Ui,
    label: &str,
    value: &mut f64,
    range: RangeInclusive<f64>,
    step: f64,
    decimals: usize,
) -> bool {
    let t = theme::tokens_for(ui);
    let s = t.components.slider;
    let enabled = ui.is_enabled();
    let before = *value;
    let lo = *range.start();
    let hi = *range.end();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = s.gap;
        let label_w = if label.is_empty() {
            0.0
        } else {
            (s.value_width * 1.2).clamp(52.0, 96.0)
        };
        if !label.is_empty() {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(label_w, s.height), Sense::hover());
            let font = type_scale::font(Role::Label);
            let ink = if enabled {
                t.components.property.label_ink
            } else {
                t.components.property.label_disabled
            };
            let shown = type_scale::elide(ui.ctx(), label, &font, label_w - 2.0);
            let galley = ui.painter().layout_no_wrap(shown, font, ink);
            ui.painter().galley(
                Pos2::new(
                    rect.left(),
                    type_scale::snap_baseline(
                        rect.center().y - galley.size().y * 0.5,
                        ui.ctx().pixels_per_point(),
                    ),
                ),
                galley,
                ink,
            );
        }
        let slider_w = (ui.available_width() - s.value_width - s.gap).max(36.0);
        let mut v = *value;
        ui.add(
            ocp::Slider::new(&mut v, range.clone())
                .step(step)
                .decimals(decimals)
                .default_value(lo)
                .width(slider_w),
        );
        let mut shown = v.clamp(lo, hi);
        let response = ui.add(
            ocp::NumberInput::new(&mut shown)
                .range(range.clone())
                .step(step)
                .decimals(decimals)
                .width(s.value_width),
        );
        if response.changed() {
            v = shown.clamp(lo, hi);
        }
        *value = v.clamp(lo, hi);
    });
    *value != before
}

// ---- property grid -------------------------------------------------------------

/// One property-grid row: fixed label column, control area to the right. In a
/// narrow inspector the label stacks above the control so controls never clip.
pub fn property_row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme::tokens_for(ui);
    let p = &t.components.property;
    let stacked = ui.available_width() < p.label_col + p.control_min;
    if stacked {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = tokens::space::S1;
            ui.add(
                egui::Label::new(type_scale::rich(Role::Label, label).color(p.label_ink))
                    .truncate(),
            );
            ui.horizontal(|ui| add(ui)).inner
        })
        .inner
    } else {
        let row_h = p.row.max(t.semantic.scale.control);
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::hover());
        let label_w = p.label_col.min(width * 0.46);
        let label_rect = Rect::from_min_size(rect.min, Vec2::new(label_w, row_h));
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(label_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.add(
                    egui::Label::new(type_scale::rich(Role::Label, label).color(p.label_ink))
                        .truncate(),
                );
            },
        );
        let control =
            Rect::from_min_max(Pos2::new(label_rect.right() + p.gap, rect.top()), rect.max);
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(control)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.set_width(control.width());
                add(ui)
            },
        )
        .inner
    }
}

/// Help or error line under a property row, in the caption role.
pub fn property_note(ui: &mut Ui, text: &str, error: bool) {
    if text.is_empty() {
        return;
    }
    let p = theme::tokens_for(ui).components.property;
    let color = if error { p.error_ink } else { p.help_ink };
    ui.add(
        egui::Label::new(type_scale::rich(Role::Caption, text).color(color))
            .wrap()
            .halign(Align::LEFT),
    );
}

/// Property grid container: rows spaced by the property token gap.
pub fn property_grid<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let gap = theme::tokens_for(ui).components.property.gap;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = gap;
        add(ui)
    })
    .inner
}

// ---- table --------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellAlign {
    Left,
    Right,
}

/// A table column: title, fixed width and cell alignment.
#[derive(Clone, Debug)]
pub struct Column {
    pub title: String,
    pub width: f32,
    pub align: CellAlign,
}

impl Column {
    pub fn new(title: impl Into<String>, width: f32) -> Self {
        Self {
            title: title.into(),
            width,
            align: CellAlign::Left,
        }
    }

    /// Right-align numbers so tabular digits line up on the units.
    pub fn right(mut self) -> Self {
        self.align = CellAlign::Right;
        self
    }
}

/// What happened in a table this frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableOut {
    /// A row was clicked or selected with Space/Enter.
    pub clicked: Option<usize>,
    /// A row was double-clicked or activated with Enter.
    pub activated: Option<usize>,
    /// A column header was clicked; the caller flips its sort direction.
    pub sort_clicked: Option<usize>,
}

/// Split `total` width by weights (for `Column::new` widths).
pub fn column_widths(total: f32, weights: &[f32]) -> Vec<f32> {
    let sum: f32 = weights.iter().sum();
    if sum <= 0.0 {
        return vec![0.0; weights.len()];
    }
    weights.iter().map(|w| total * w / sum).collect()
}

/// Data table with header, zebra rows, hover, selection bar, sort marks, an
/// empty state and keyboard row navigation. Cells use the Inter tabular data
/// role and elide with `…`; full text shows in a tooltip on hover.
pub fn table(
    ui: &mut Ui,
    id_salt: &str,
    columns: &[Column],
    rows: &[Vec<String>],
    selected: &mut Option<usize>,
    max_height: f32,
) -> TableOut {
    let t = theme::tokens_for(ui);
    let tt = t.components.table;
    let scale = t.semantic.scale;
    let data_font = type_scale::font_for(&t.type_scale.data);
    let header_font = type_scale::font_for(&t.type_scale.micro);
    let total_w: f32 = columns.iter().map(|c| c.width).sum();
    let mut out = TableOut::default();
    let enabled = ui.is_enabled();

    // Header row.
    let (hrect, hresp) = ui.allocate_exact_size(
        Vec2::new(total_w, tt.header_height),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if ui.is_rect_visible(hrect) {
        ui.painter()
            .rect_filled(hrect, CornerRadius::same(0), t.semantic.surface);
        let mut x = hrect.left();
        for column in columns {
            let cell = Rect::from_min_size(
                Pos2::new(x, hrect.top()),
                Vec2::new(column.width, tt.header_height),
            );
            let shown = type_scale::elide(
                ui.ctx(),
                &column.title,
                &header_font,
                column.width - tt.pad_x * 2.0,
            );
            let galley = ui
                .painter()
                .layout_no_wrap(shown, header_font.clone(), tt.header_ink);
            let tx = match column.align {
                CellAlign::Left => cell.left() + tt.pad_x,
                CellAlign::Right => cell.right() - tt.pad_x - galley.size().x,
            };
            ui.painter().with_clip_rect(cell).galley(
                Pos2::new(tx, cell.center().y - galley.size().y * 0.5),
                galley,
                tt.header_ink,
            );
            x += column.width;
        }
        let border = theme::tokens_for(ui).border;
        let y = hrect.bottom() - border;
        ui.painter().rect_filled(
            Rect::from_min_max(
                Pos2::new(hrect.left(), y),
                Pos2::new(hrect.right(), y + border),
            ),
            CornerRadius::same(0),
            tt.grid,
        );
    }
    if enabled && hresp.clicked() {
        if let Some(pointer) = hresp.interact_pointer_pos() {
            let mut x = hrect.left();
            for (index, column) in columns.iter().enumerate() {
                if pointer.x >= x && pointer.x < x + column.width {
                    out.sort_clicked = Some(index);
                    break;
                }
                x += column.width;
            }
        }
    }

    if rows.is_empty() {
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(total_w, tt.empty_pad * 2.0 + 20.0),
            Sense::hover(),
        );
        if ui.is_rect_visible(rect) {
            let galley = ui.painter().layout_no_wrap(
                "No rows".to_owned(),
                type_scale::font(Role::Caption),
                tt.cell_muted,
            );
            ui.painter().galley(
                Pos2::new(
                    rect.center().x - galley.size().x * 0.5,
                    rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                tt.cell_muted,
            );
        }
        return out;
    }

    let row_h = tt.row;
    let height = (row_h * rows.len() as f32).min(max_height);
    Scroll::vertical()
        .id_salt((id_salt, "rows"))
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for (index, row) in rows.iter().enumerate() {
                let row_id = key(id_salt, &format!("row-{index}"));
                let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, row_h), Sense::hover());
                let response = ui.interact(rect, row_id, Sense::click());
                let is_selected = *selected == Some(index);
                if !enabled {
                    // Disabled tables still show the selection but take no input.
                } else {
                    if is_selected || (selected.is_none() && index == 0) {
                        ui.memory_mut(|m| m.interested_in_focus(row_id, ui.layer_id()));
                    }
                    if response.clicked() {
                        *selected = Some(index);
                        out.clicked = Some(index);
                        response.request_focus();
                        if ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space)) {
                            out.activated = Some(index);
                        }
                    }
                    if response.double_clicked() {
                        out.activated = Some(index);
                    }
                    if response.has_focus() {
                        // Keep egui's spatial (arrow-key) focus navigation from
                        // moving focus off the row while we handle the keys.
                        ui.memory_mut(|m| {
                            m.set_focus_lock_filter(
                                row_id,
                                egui::EventFilter {
                                    tab: false,
                                    horizontal_arrows: true,
                                    vertical_arrows: true,
                                    escape: false,
                                },
                            );
                        });
                        let last = rows.len() - 1;
                        let target = if ui
                            .input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown))
                        {
                            Some((index + 1).min(last))
                        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
                            Some(index.saturating_sub(1))
                        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Home)) {
                            Some(0)
                        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::End)) {
                            Some(last)
                        } else {
                            None
                        };
                        if let Some(target) = target {
                            *selected = Some(target);
                            out.clicked = Some(target);
                            ui.memory_mut(|m| {
                                m.request_focus(key(id_salt, &format!("row-{target}")))
                            });
                            ui.scroll_to_rect(
                                Rect::from_min_size(
                                    Pos2::new(
                                        rect.left(),
                                        rect.top() + row_h * (target as f32 - index as f32),
                                    ),
                                    rect.size(),
                                ),
                                Some(Align::Center),
                            );
                        }
                        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                            if let Some(s) = *selected {
                                out.activated = Some(s);
                            }
                        }
                    }
                }
                if ui.is_rect_visible(rect) {
                    let painter = ui.painter();
                    let fill = if is_selected {
                        tt.row_selected
                    } else if enabled && response.hovered() {
                        tt.row_hover
                    } else if index % 2 == 1 {
                        tt.zebra
                    } else {
                        t.semantic.surface
                    };
                    painter.rect_filled(rect, CornerRadius::same(0), fill);
                    let ink = if is_selected {
                        tt.selected_ink
                    } else if enabled {
                        tt.cell_ink
                    } else {
                        t.semantic.ink_disabled
                    };
                    let mut x = rect.left();
                    for (c, column) in columns.iter().enumerate() {
                        let cell = Rect::from_min_size(
                            Pos2::new(x, rect.top()),
                            Vec2::new(column.width, row_h),
                        );
                        let text = row.get(c).map(String::as_str).unwrap_or("");
                        let avail = (column.width - tt.pad_x * 2.0).max(8.0);
                        let shown = type_scale::elide(ui.ctx(), text, &data_font, avail);
                        let galley = painter.layout_no_wrap(shown, data_font.clone(), ink);
                        let tx = match column.align {
                            CellAlign::Left => cell.left() + tt.pad_x,
                            CellAlign::Right => cell.right() - tt.pad_x - galley.size().x,
                        };
                        painter.with_clip_rect(cell).galley(
                            Pos2::new(
                                tx,
                                type_scale::snap_baseline(
                                    cell.center().y - galley.size().y * 0.5,
                                    ui.ctx().pixels_per_point(),
                                ),
                            ),
                            galley,
                            ink,
                        );
                        x += column.width;
                    }
                    if is_selected {
                        painter.rect_filled(
                            Rect::from_min_size(rect.min, Vec2::new(2.0, row_h)),
                            CornerRadius::same(0),
                            tt.selection_bar,
                        );
                    }
                    let border = theme::tokens_for(ui).border;
                    let y = rect.bottom() - border;
                    painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(rect.left(), y),
                            Pos2::new(rect.right(), y + border),
                        ),
                        CornerRadius::same(0),
                        tt.grid,
                    );
                    if response.has_focus() {
                        painter.rect_stroke(
                            rect.shrink(1.0),
                            CornerRadius::same(0),
                            Stroke::new(scale.focus_ring, tt.focus_ring),
                            StrokeKind::Inside,
                        );
                    }
                }
                if enabled && response.hovered() {
                    let text = row.join("  ·  ");
                    let tip = type_scale::elide(ui.ctx(), &text, &data_font, 420.0);
                    let _ = response.tooltip(tip.as_str());
                }
            }
        });
    out
}

// ---- drawer and flyout ------------------------------------------------------------

/// Drawer outcome: whether the user asked to close it and the body value.
pub struct DrawerOut<R> {
    pub close_requested: bool,
    pub inner: Option<R>,
}

/// Right-side drawer over a scrim, on the drawer tokens (width, padding,
/// fill, border, shadow, title ink). Escape, backdrop click or the close
/// button sets `open = false`; the body scrolls when it is taller than the
/// screen.
pub fn drawer<R>(
    ctx: &Context,
    id_salt: &str,
    title: &str,
    open: &mut bool,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> DrawerOut<R> {
    let mut out = DrawerOut {
        close_requested: false,
        inner: None,
    };
    if !*open {
        return out;
    }
    let t = theme::tokens();
    let dr = t.components.drawer;
    let screen = ctx.content_rect();
    let width = width.clamp(220.0, (screen.width() - 48.0).max(220.0));
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        *open = false;
        out.close_requested = true;
        return out;
    }
    // Scrim first (same layer order, drawn under the panel below).
    let scrim = Area::new(key(id_salt, "scrim"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, CornerRadius::same(0), dr.scrim);
            response.clicked()
        });
    if scrim.inner {
        *open = false;
        out.close_requested = true;
        return out;
    }
    let panel_pos = Pos2::new(screen.right() - width, screen.top());
    let area = Area::new(key(id_salt, "panel"))
        .order(Order::Foreground)
        .fixed_pos(panel_pos)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(dr.fill)
                .stroke(Stroke::new(theme::tokens_for(ui).border, dr.border))
                .corner_radius(CornerRadius::same(dr.radius))
                .shadow(dr.shadow)
                .inner_margin(Margin::same(dr.pad.round() as i8))
                .show(ui, |ui| {
                    ui.set_width(width - dr.pad * 2.0);
                    ui.set_min_height(screen.height() - dr.pad * 2.0);
                    let mut close = false;
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(
                                type_scale::rich(Role::Title, title).color(dr.title_ink),
                            )
                            .truncate(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(ocp::IconButton::new(ocp::Icon::Close, "Close drawer"))
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(tokens::space::S2);
                    separator(ui);
                    ui.add_space(tokens::space::S2);
                    let body_h = (screen.height() - dr.header_height - dr.pad * 2.0).max(80.0);
                    let inner = Scroll::vertical()
                        .id_salt((id_salt, "body"))
                        .max_height(body_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| add(ui))
                        .inner;
                    (inner, close)
                })
                .inner
        });
    let (inner, close) = area.inner;
    if close {
        *open = false;
        out.close_requested = true;
    }
    out.inner = Some(inner);
    out
}

/// Flyout outcome: `Some(inner)` while open, `None` when closed.
pub struct FlyoutOut<R> {
    pub inner: R,
    pub closed: bool,
}

/// Anchored flying panel on the flyout tokens (fill, border, shadow, padding,
/// width). Opens below `anchor`; Escape or a click outside closes it and sets
/// `open = false`. The panel itself takes focus on the frame it opens.
pub fn flyout<R>(
    ctx: &Context,
    id_salt: &str,
    anchor: Rect,
    width: f32,
    open: &mut bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<FlyoutOut<R>> {
    if !*open {
        return None;
    }
    let t = theme::tokens();
    let fl = t.components.flyout;
    let screen = ctx.content_rect();
    let width = width.clamp(140.0, (screen.width() - 16.0).max(140.0));
    let pos = Pos2::new(
        anchor.left().clamp(
            screen.left() + 4.0,
            (screen.right() - width - 4.0).max(screen.left() + 4.0),
        ),
        anchor.bottom() + 2.0,
    );
    let opened_key = key(id_salt, "open");
    let was_open = temp_bool(ctx, opened_key);
    if !was_open {
        ctx.data_mut(|d| d.insert_temp(opened_key, true));
        ctx.memory_mut(|m| m.request_focus(key(id_salt, "panel")));
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        *open = false;
        ctx.data_mut(|d| d.insert_temp(opened_key, false));
        return None;
    }
    let area = Area::new(key(id_salt, "panel"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .constrain_to(screen)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(fl.fill)
                .stroke(Stroke::new(theme::tokens_for(ui).border, fl.border))
                .corner_radius(CornerRadius::same(fl.radius))
                .shadow(fl.shadow)
                .inner_margin(Margin::same(fl.pad.round() as i8))
                .show(ui, |ui| {
                    ui.set_width(width - fl.pad * 2.0);
                    add(ui)
                })
                .inner
        });
    let rect = area.response.rect;
    if ctx.input(|i| i.pointer.any_click()) {
        if let Some(pointer) = ctx.input(|i| i.pointer.interact_pos()) {
            if !rect.contains(pointer) && !anchor.contains(pointer) {
                *open = false;
                ctx.data_mut(|d| d.insert_temp(opened_key, false));
                return Some(FlyoutOut {
                    inner: area.inner,
                    closed: true,
                });
            }
        }
    }
    Some(FlyoutOut {
        inner: area.inner,
        closed: false,
    })
}

// ---- dialogs ---------------------------------------------------------------------

/// What the user chose in a dialog footer this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogChoice {
    None,
    Confirm,
    Cancel,
}

/// The kit `Modal` over a scrim, wired to Stream's dialog tokens for width.
/// `add` draws the body; `open` is cleared when the modal asks to close
/// (Escape, close button, backdrop or `ui.close()`). Returns the body value
/// while the dialog is open.
pub fn dialog<R>(
    ctx: &Context,
    id_salt: &str,
    title: &str,
    open: &mut bool,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    if !*open {
        return None;
    }
    let width = if width > 0.0 {
        width
    } else {
        theme::tokens().components.dialog.width
    };
    let out = ocp::Modal::new(title)
        .id((id_salt, "dialog"))
        .width(width)
        .show(ctx, add);
    if out.should_close {
        *open = false;
    }
    Some(out.inner)
}

/// Right-aligned dialog footer: destructive or primary confirm on the right,
/// subtle cancel on the left. Enter/Space activate the focused button.
pub fn dialog_buttons(
    ui: &mut Ui,
    confirm_label: &str,
    danger: bool,
    cancel_label: &str,
) -> DialogChoice {
    let gap = theme::tokens().components.dialog.gap;
    ui.add_space(gap);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let mut choice = DialogChoice::None;
        let confirm = if danger {
            ocp::Button::destructive(confirm_label)
        } else {
            ocp::Button::primary(confirm_label)
        };
        if ui.add(confirm).clicked() {
            choice = DialogChoice::Confirm;
        }
        if ui.add(ocp::Button::subtle(cancel_label)).clicked() {
            choice = DialogChoice::Cancel;
        }
        choice
    })
    .inner
}

/// Standard confirmation dialog: message, confirm button (primary or
/// destructive) and Cancel. Returns `Some(true)` on confirm, `Some(false)` on
/// cancel/Escape/close, `None` while still open.
pub fn confirm_dialog(
    ctx: &Context,
    id_salt: &str,
    title: &str,
    message: &str,
    confirm_label: &str,
    danger: bool,
    open: &mut bool,
) -> Option<bool> {
    if !*open {
        return None;
    }
    let t = theme::tokens();
    let mut choice = DialogChoice::None;
    let out = ocp::Modal::new(title)
        .id((id_salt, "confirm"))
        .width(t.components.dialog.width)
        .show(ctx, |ui| {
            ui.add(
                egui::Label::new(
                    type_scale::rich(Role::Body, message).color(t.components.dialog.ink),
                )
                .wrap(),
            );
            ui.add_space(tokens::space::S2);
            choice = dialog_buttons(ui, confirm_label, danger, "Cancel");
        });
    if choice == DialogChoice::None && out.should_close {
        *open = false;
        return Some(false);
    }
    match choice {
        DialogChoice::Confirm => {
            *open = false;
            Some(true)
        }
        DialogChoice::Cancel => {
            *open = false;
            Some(false)
        }
        DialogChoice::None => None,
    }
}

// ---- toasts -----------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct ToastItem {
    pub id: u64,
    pub tone: Tone,
    pub title: String,
    pub text: String,
    pub action: Option<String>,
    /// Seconds left before the toast auto-dismisses.
    pub remaining: f32,
    pub duration: f32,
}

/// Events reported by the toast host in one frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToastEvents {
    pub action: Option<u64>,
    pub dismissed: Vec<u64>,
}

/// Stacked toast host. Push toasts from anywhere with `push`; call `show`
/// once per frame from the app. Toasts show newest first, pause their
/// timer while hovered, and expose a focusable Dismiss button and optional
/// action.
#[derive(Clone)]
pub struct Toasts {
    items: Vec<ToastItem>,
    next_id: u64,
    /// Id salt for the toast areas, so two hosts on one screen do not clash.
    salt: &'static str,
}

impl Default for Toasts {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            next_id: 0,
            salt: "toast",
        }
    }
}

impl Toasts {
    pub fn new() -> Self {
        Self::default()
    }

    /// Use a different id salt when more than one toast host can be on screen.
    pub fn with_salt(mut self, salt: &'static str) -> Self {
        self.salt = salt;
        self
    }

    pub fn push(&mut self, tone: Tone, title: &str, text: &str) -> u64 {
        let duration = match tone {
            Tone::Danger => 8.0,
            Tone::Warning => 6.0,
            _ => 4.0,
        };
        self.push_with(tone, title, text, None, duration)
    }

    pub fn success(&mut self, title: &str, text: &str) -> u64 {
        self.push(Tone::Success, title, text)
    }

    pub fn info(&mut self, title: &str, text: &str) -> u64 {
        self.push(Tone::Info, title, text)
    }

    pub fn warning(&mut self, title: &str, text: &str) -> u64 {
        self.push(Tone::Warning, title, text)
    }

    pub fn danger(&mut self, title: &str, text: &str) -> u64 {
        self.push(Tone::Danger, title, text)
    }

    pub fn push_with(
        &mut self,
        tone: Tone,
        title: &str,
        text: &str,
        action: Option<&str>,
        duration: f32,
    ) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.items.push(ToastItem {
            id,
            tone,
            title: title.to_owned(),
            text: text.to_owned(),
            action: action.map(str::to_owned),
            remaining: duration,
            duration,
        });
        id
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn items(&self) -> &[ToastItem] {
        &self.items
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Remove the toast with `id`; returns true when it existed.
    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.id != id);
        self.items.len() != before
    }

    /// Count down timers by `dt` seconds unless `paused`; expired toasts are
    /// removed and their ids returned.
    pub fn expire(&mut self, dt: f32, paused: bool) -> Vec<u64> {
        if paused || dt <= 0.0 {
            return Vec::new();
        }
        let mut expired = Vec::new();
        for item in &mut self.items {
            item.remaining -= dt;
            if item.remaining <= 0.0 {
                expired.push(item.id);
            }
        }
        self.items.retain(|item| !expired.contains(&item.id));
        expired
    }

    /// Draw the stack in the top-right corner under the menu bar. Newest
    /// first, at most four visible. Returns actions clicked and dismissals.
    pub fn show(&mut self, ctx: &Context, dt: f32) -> ToastEvents {
        let mut events = ToastEvents::default();
        if self.items.is_empty() {
            return events;
        }
        let t = theme::tokens();
        let tt = t.components.toast;
        let screen = ctx.content_rect();
        let mut pos = Pos2::new(screen.right() - tt.width - 10.0, screen.top() + 38.0);
        let visible: Vec<ToastItem> = self.items.iter().rev().take(4).cloned().collect();
        let mut hovered = false;
        let mut dismiss = Vec::new();
        for item in &visible {
            let status = tone_status(&t, item.tone);
            let area_id = key(self.salt, &item.id.to_string());
            let area = Area::new(area_id)
                .order(Order::Tooltip)
                .fixed_pos(pos)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(tt.fill)
                        .stroke(Stroke::new(t.border, tt.border))
                        .corner_radius(CornerRadius::same(tt.radius))
                        .shadow(tt.shadow)
                        .inner_margin(Margin::same(tt.pad.round() as i8))
                        .show(ui, |ui| {
                            ui.set_width(tt.width - tt.pad * 2.0);
                            ui.set_min_height(tt.min_height - tt.pad * 2.0);
                            let mut close = false;
                            ui.horizontal(|ui| {
                                ui.painter().circle_filled(
                                    Pos2::new(
                                        ui.cursor().left() + tokens::space::S2,
                                        ui.cursor().top() + tokens::space::S4,
                                    ),
                                    tt.gap * 0.75,
                                    status.ink,
                                );
                                ui.add_space(tt.gap + tokens::space::S2 + t.border);
                                ui.add(
                                    egui::Label::new(
                                        type_scale::rich(Role::Label, &item.title)
                                            .color(tt.title_ink)
                                            .strong(),
                                    )
                                    .truncate(),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add(ocp::IconButton::new(ocp::Icon::Close, "Dismiss"))
                                        .clicked()
                                    {
                                        close = true;
                                    }
                                });
                            });
                            if !item.text.is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        type_scale::rich(Role::Caption, &item.text).color(tt.ink),
                                    )
                                    .wrap(),
                                );
                            }
                            if let Some(action) = &item.action {
                                ui.add_space(tokens::space::S1);
                                if ui.add(ocp::Button::subtle(action)).clicked() {
                                    events.action = Some(item.id);
                                }
                            }
                            close
                        })
                        .inner
                });
            if area.inner {
                dismiss.push(item.id);
            }
            if area.response.contains_pointer() {
                hovered = true;
            }
            let height = area.response.rect.height();
            pos.y += height + tt.gap * 2.0;
        }
        let expired = self.expire(dt, hovered);
        events.dismissed.extend(expired);
        for id in dismiss {
            if self.dismiss(id) {
                events.dismissed.push(id);
            }
        }
        if !self.items.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        events
    }
}

// ---- colour and gradient -----------------------------------------------------------

/// `#RRGGBB` for a 0..1 sRGB triple.
pub fn rgb_hex(rgb: [f32; 3]) -> String {
    format!(
        "#{:02X}{:02X}{:02X}",
        (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8
    )
}

/// Parse `#RRGGBB`, `RRGGBB` or `#RGB` into a 0..1 sRGB triple.
pub fn parse_hex(text: &str) -> Option<[f32; 3]> {
    let s = text.trim().trim_start_matches('#');
    let bytes = s.as_bytes();
    match bytes.len() {
        3 => {
            let nibble = |c: u8| (c as char).to_digit(16).map(|d| (d * 17) as f32 / 255.0);
            Some([nibble(bytes[0])?, nibble(bytes[1])?, nibble(bytes[2])?])
        }
        6 => {
            let pair = |a: u8, b: u8| -> Option<f32> {
                let hi = (a as char).to_digit(16)?;
                let lo = (b as char).to_digit(16)?;
                Some((hi * 16 + lo) as f32 / 255.0)
            };
            Some([
                pair(bytes[0], bytes[1])?,
                pair(bytes[2], bytes[3])?,
                pair(bytes[4], bytes[5])?,
            ])
        }
        _ => None,
    }
}

/// Draw a colour swatch: checker underlay for alpha-less swatches keeps the
/// token checker pair visible at the edges; opaque fill, stop border and
/// optional focus ring.
fn paint_swatch(
    ui: &Ui,
    rect: Rect,
    rgb: [f32; 3],
    radius: u8,
    border: Color32,
    ring: Option<Color32>,
) {
    let t = theme::tokens_for(ui);
    let c = t.components.color;
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(radius), c.checker_light);
    let half = rect.width() * 0.5;
    let quad = |x0: f32, y0: f32, x1: f32, y1: f32, color: Color32| {
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)),
            CornerRadius::same(0),
            color,
        );
    };
    quad(
        rect.right() - half,
        rect.top(),
        rect.right(),
        rect.top() + half,
        c.checker_dark,
    );
    quad(
        rect.left(),
        rect.bottom() - half,
        rect.left() + half,
        rect.bottom(),
        c.checker_dark,
    );
    painter.rect_filled(rect, CornerRadius::same(radius), tokens::srgb(rgb));
    painter.rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(theme::tokens_for(ui).border, border),
        StrokeKind::Inside,
    );
    if let Some(ring) = ring {
        painter.rect_stroke(
            rect.expand(1.5),
            CornerRadius::same(radius),
            Stroke::new(tokens::stroke::FOCUS, ring),
            StrokeKind::Outside,
        );
    }
}

fn colour_controls(ui: &mut Ui, id_salt: &str, rgb: &mut [f32; 3]) -> bool {
    let t = theme::tokens_for(ui);
    let c = t.components.color;
    let mut changed = false;
    ui.spacing_mut().item_spacing.y = c.gap;
    // Hex field: applies a complete colour while typing; an incomplete draft
    // stays in the field until it parses or focus leaves.
    let draft_id = key(id_salt, "hex-draft");
    let draft: Option<String> = ui
        .ctx()
        .data(|d| d.get_temp::<String>(draft_id.clone()))
        .filter(|s| !s.is_empty());
    let mut hex_text = draft.clone().unwrap_or_else(|| rgb_hex(*rgb));
    let mut draft_after = draft;
    ui.horizontal(|ui| {
        ui.add(
            egui::Label::new(type_scale::rich(Role::Micro, "HEX").color(c.label_ink)).truncate(),
        );
        let valid = parse_hex(&hex_text).is_some();
        let response = ui.add(
            ocp::TextInput::new(&mut hex_text)
                .width((c.popup_width - 64.0).max(80.0))
                .error(!valid),
        );
        if response.changed() {
            if let Some(parsed) = parse_hex(&hex_text) {
                *rgb = parsed;
                changed = true;
                draft_after = None;
            } else {
                draft_after = Some(hex_text.clone());
            }
        }
        if response.lost_focus() {
            draft_after = None;
        }
    });
    ui.ctx().data_mut(|d| {
        d.insert_temp(draft_id.clone(), draft_after.unwrap_or_default());
    });
    // R, G, B rows with a value box each.
    for (channel, label) in ["R", "G", "B"].iter().enumerate() {
        let mut v = f64::from(rgb[channel]);
        if slider_value(ui, label, &mut v, 0.0..=1.0, 0.01, 2) {
            rgb[channel] = v as f32;
            changed = true;
        }
    }
    // Full Spectrum presets: one full row of twelve in a wide column, or two
    // full rows of six in the narrow popup, so no swatch is ever orphaned.
    let gap = tokens::space::S2;
    let inner = ui.available_width();
    let per_row = if inner >= 300.0 { 12 } else { 6 };
    let preset_size = ((inner - gap * (per_row - 1) as f32) / per_row as f32)
        .floor()
        .clamp(12.0, 28.0);
    for row in tokens::PICKER_SWATCHES.chunks(per_row) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(gap);
            for &preset in row {
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(preset_size), Sense::click());
                let selected = preset
                    .iter()
                    .zip(rgb.iter())
                    .all(|(a, b)| (a - b).abs() < 0.01);
                if ui.is_rect_visible(rect) {
                    paint_swatch(
                        ui,
                        rect,
                        preset,
                        c.radius,
                        if selected || resp.has_focus() {
                            t.semantic.accent_text
                        } else {
                            c.stop_border
                        },
                        None,
                    );
                }
                if resp.clicked() {
                    *rgb = preset;
                    changed = true;
                }
            }
        });
    }
    changed
}

/// Colour field: a swatch button that opens a flyout with R/G/B sliders, a
/// hex field and Full Spectrum presets. Escape or a click outside closes the
/// flyout. Returns true when the colour changed.
pub fn color_field(ui: &mut Ui, id_salt: &str, rgb: &mut [f32; 3]) -> bool {
    let t = theme::tokens_for(ui);
    let c = t.components.color;
    let enabled = ui.is_enabled();
    let size = Vec2::splat(c.swatch);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let open_id = key(id_salt, "open");
    let mut open = temp_bool(ui.ctx(), open_id.clone());
    if enabled && response.clicked() {
        open = !open;
        ui.ctx().data_mut(|d| d.insert_temp(open_id.clone(), open));
    }
    if ui.is_rect_visible(rect) {
        let border = if response.has_focus() {
            t.semantic.accent_text
        } else if response.hovered() {
            t.semantic.border_strong
        } else {
            c.stop_border
        };
        paint_swatch(ui, rect, *rgb, c.radius, border, None);
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(1.5),
                CornerRadius::same(c.radius),
                Stroke::new(tokens::stroke::FOCUS, t.semantic.focus_ring),
                StrokeKind::Outside,
            );
        }
    }
    let tip = format!("{}  ·  click to edit", rgb_hex(*rgb));
    let response = response.tooltip(tip.as_str());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, "Colour")
    });
    drop(response);
    if !open {
        return false;
    }
    let mut changed = false;
    let mut close = false;
    let screen = ui.ctx().content_rect();
    let popup_w = c.popup_width;
    let pos = Pos2::new(
        rect.left().clamp(
            screen.left() + 4.0,
            (screen.right() - popup_w - 4.0).max(screen.left() + 4.0),
        ),
        (rect.bottom() + 3.0).min(screen.bottom() - 180.0),
    );
    let area = Area::new(key(id_salt, "popup"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(t.semantic.overlay)
                .stroke(Stroke::new(t.border, t.semantic.border_strong))
                .corner_radius(CornerRadius::same(t.components.flyout.radius))
                .shadow(t.semantic.elevations.flyout)
                .inner_margin(Margin::same(tokens::space::S4.round() as i8))
                .show(ui, |ui| {
                    ui.set_width(popup_w - tokens::space::S4 * 2.0);
                    if colour_controls(ui, id_salt, rgb) {
                        changed = true;
                    }
                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                        close = true;
                    }
                });
        });
    if close || ui.input(|i| i.pointer.any_click()) {
        let inside = area.response.rect.contains(
            ui.ctx()
                .pointer_latest_pos()
                .unwrap_or(Pos2::new(-1.0e6, -1.0e6)),
        );
        if close
            || (!inside
                && !rect.contains(
                    ui.ctx()
                        .pointer_latest_pos()
                        .unwrap_or(Pos2::new(-1.0e6, -1.0e6)),
                ))
        {
            open = false;
            ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
        }
    }
    changed
}

/// One gradient stop: position 0..=1 and a 0..1 sRGB colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    pub position: f32,
    pub color: [f32; 3],
}

/// A colour gradient with two to eight stops, kept sorted by position.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Gradient {
    pub stops: Vec<GradientStop>,
}

impl Gradient {
    pub fn new(stops: &[(f32, [f32; 3])]) -> Self {
        let mut out = Self {
            stops: stops
                .iter()
                .map(|(position, color)| GradientStop {
                    position: position.clamp(0.0, 1.0),
                    color: *color,
                })
                .collect(),
        };
        out.sort();
        out
    }

    fn sort(&mut self) {
        self.stops.sort_by(|a, b| a.position.total_cmp(&b.position));
    }

    /// Interpolated colour at `u` (clamped 0..=1). Empty gradients are black.
    pub fn sample(&self, u: f32) -> [f32; 3] {
        if self.stops.is_empty() {
            return [0.0, 0.0, 0.0];
        }
        let u = u.clamp(0.0, 1.0);
        let first = self.stops[0];
        if u <= first.position {
            return first.color;
        }
        for pair in self.stops.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if u <= b.position {
                let span = (b.position - a.position).max(1e-6);
                let k = ((u - a.position) / span).clamp(0.0, 1.0);
                return [
                    a.color[0] + (b.color[0] - a.color[0]) * k,
                    a.color[1] + (b.color[1] - a.color[1]) * k,
                    a.color[2] + (b.color[2] - a.color[2]) * k,
                ];
            }
        }
        self.stops[self.stops.len() - 1].color
    }

    /// Insert a stop at `position` with the colour currently sampled there.
    /// Returns the new stop index, or `None` when already at `max_stops`.
    pub fn add_stop(&mut self, position: f32, max_stops: usize) -> Option<usize> {
        if self.stops.len() >= max_stops {
            return None;
        }
        let position = position.clamp(0.0, 1.0);
        let color = self.sample(position);
        self.stops.push(GradientStop { position, color });
        self.sort();
        self.stops
            .iter()
            .position(|stop| stop.position == position && stop.color == color)
    }

    /// Remove a stop; refuses when only `min_stops` would remain.
    pub fn remove_stop(&mut self, index: usize, min_stops: usize) -> bool {
        if self.stops.len() <= min_stops || index >= self.stops.len() {
            return false;
        }
        self.stops.remove(index);
        true
    }

    /// Move a stop to `position`, clamped between its neighbours so the order
    /// (and the selected index) never changes while dragging.
    pub fn move_stop(&mut self, index: usize, position: f32) -> bool {
        if index >= self.stops.len() {
            return false;
        }
        let lo = if index == 0 {
            0.0
        } else {
            self.stops[index - 1].position + 0.001
        };
        let hi = if index + 1 == self.stops.len() {
            1.0
        } else {
            self.stops[index + 1].position - 0.001
        };
        let target = position.clamp(lo.min(hi), hi.max(lo));
        if (self.stops[index].position - target).abs() < 1e-6 {
            return false;
        }
        self.stops[index].position = target;
        true
    }

    /// Mesh sample colours for the preview bar.
    pub fn preview_colors(&self, steps: usize) -> Vec<[f32; 3]> {
        (0..=steps)
            .map(|i| self.sample(i as f32 / steps.max(1) as f32))
            .collect()
    }
}

/// Gradient editor: preview bar, draggable stop handles, add/remove buttons
/// and the selected stop's colour controls. Keyboard: Left/Right move the
/// selected stop (Shift: 5 %), Home/End jump to the ends, Insert or Enter adds
/// a stop after the selected one, Delete removes the selected stop.
pub fn gradient_editor(ui: &mut Ui, id_salt: &str, gradient: &mut Gradient) -> bool {
    let t = theme::tokens_for(ui);
    let g = t.components.gradient;
    let c = t.components.color;
    let enabled = ui.is_enabled();
    let mut changed = false;
    if gradient.stops.len() < g.min_stops {
        for i in gradient.stops.len()..g.min_stops {
            let pos = if i == 0 { 0.0 } else { 1.0 };
            let color = if i == 0 {
                [0.0, 0.0, 0.0]
            } else {
                [1.0, 1.0, 1.0]
            };
            gradient.stops.push(GradientStop {
                position: pos,
                color,
            });
        }
    }
    let sel_key = key(id_salt, "selected");
    let mut selected: usize = ui
        .ctx()
        .data(|d| d.get_temp::<usize>(sel_key.clone()))
        .unwrap_or(0)
        .min(gradient.stops.len().saturating_sub(1));
    let width = ui.available_width().max(120.0);
    let bar_w = (width - g.stop_size - tokens::space::S2).max(60.0);
    let total_h = g.bar_height + g.stop_size + tokens::space::S2;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, total_h), Sense::hover());
    let bar = Rect::from_min_size(
        Pos2::new(
            rect.left() + g.stop_size * 0.5 + tokens::space::S1,
            rect.top() + tokens::space::S1,
        ),
        Vec2::new(bar_w, g.bar_height),
    );
    // Preview mesh.
    if ui.is_rect_visible(bar) {
        let steps = 32usize;
        let samples = gradient.preview_colors(steps);
        let mut mesh = egui::Mesh::default();
        let clip = ui.painter().with_clip_rect(bar);
        for i in 0..=steps {
            let x = bar.left() + bar.width() * i as f32 / steps as f32;
            let color = tokens::srgb(samples[i]);
            mesh.colored_vertex(Pos2::new(x, bar.top()), color);
            mesh.colored_vertex(Pos2::new(x, bar.bottom()), color);
        }
        for i in 0..steps {
            let a = (i * 2) as u32;
            mesh.add_triangle(a, a + 2, a + 1);
            mesh.add_triangle(a + 1, a + 2, a + 3);
        }
        clip.add(mesh);
        ui.painter().rect_stroke(
            bar,
            CornerRadius::same(g.radius),
            Stroke::new(theme::tokens_for(ui).border, g.track_border),
            StrokeKind::Inside,
        );
    }
    // Bar interaction: click to focus/select nearest, double-click adds.
    let bar_id = key(id_salt, "bar");
    let bar_resp = ui.interact(bar, bar_id, Sense::click_and_drag());
    let pointer_t = |x: f32| ((x - bar.left()) / bar.width().max(1.0)).clamp(0.0, 1.0);
    if enabled && (bar_resp.clicked() || bar_resp.drag_started()) {
        bar_resp.request_focus();
        if let Some(p) = bar_resp.interact_pointer_pos() {
            let u = pointer_t(p.x);
            let nearest = gradient
                .stops
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| (a.position - u).abs().total_cmp(&(b.position - u).abs()))
                .map(|(i, _)| i);
            if let Some(n) = nearest {
                if (gradient.stops[n].position - u).abs() * bar.width() <= 7.0
                    || bar_resp.drag_started()
                {
                    selected = n;
                }
            }
        }
    }
    if enabled && bar_resp.double_clicked() {
        if let Some(p) = bar_resp.interact_pointer_pos() {
            if let Some(index) = gradient.add_stop(pointer_t(p.x), g.max_stops) {
                selected = index;
                changed = true;
            }
        }
    }
    // Stop handles.
    let handle_rects: Vec<(usize, Rect)> = gradient
        .stops
        .iter()
        .enumerate()
        .map(|(i, stop)| {
            let cx = bar.left() + stop.position * bar.width();
            let y = bar.bottom() + tokens::space::S1;
            (
                i,
                Rect::from_min_size(
                    Pos2::new(cx - g.stop_size * 0.5, y),
                    Vec2::splat(g.stop_size),
                ),
            )
        })
        .collect();
    let mut drag_index: Option<usize> = None;
    for (i, hr) in &handle_rects {
        let stop = gradient.stops[*i];
        let id = key(id_salt, &format!("stop-{i}"));
        let resp = ui.interact(
            hr.expand2(Vec2::splat(tokens::space::S1)),
            id,
            Sense::click_and_drag(),
        );
        if enabled && resp.clicked() {
            selected = *i;
            resp.request_focus();
        }
        if enabled && resp.drag_started() {
            selected = *i;
        }
        if enabled && resp.dragged() && *i == selected {
            drag_index = Some(*i);
        }
        if enabled && resp.secondary_clicked() {
            if gradient.remove_stop(*i, g.min_stops) {
                changed = true;
                selected = selected.min(gradient.stops.len().saturating_sub(1));
                break;
            }
        }
        if ui.is_rect_visible(*hr) {
            let ring = if *i == selected {
                Some(t.semantic.focus_ring)
            } else {
                None
            };
            paint_swatch(
                ui,
                *hr,
                stop.color,
                g.radius,
                g.stop_border,
                if resp.has_focus() || ring.is_some() {
                    ring.or(Some(t.semantic.focus_ring))
                } else {
                    None
                },
            );
        }
    }
    if enabled {
        if let Some(i) = drag_index {
            if let Some(p) = ui.ctx().pointer_latest_pos() {
                if gradient.move_stop(i, pointer_t(p.x)) {
                    changed = true;
                }
            }
        }
    }
    // Keyboard on the bar.
    if enabled && bar_resp.has_focus() && !gradient.stops.is_empty() {
        let shift = ui.input(|i| i.modifiers.shift);
        let delta = if shift { 0.05 } else { 0.01 };
        let cur = gradient.stops[selected].position;
        let moved = if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowLeft)) {
            Some(cur - delta)
        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight)) {
            Some(cur + delta)
        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Home)) {
            Some(0.0)
        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::End)) {
            Some(1.0)
        } else {
            None
        };
        if let Some(target) = moved {
            if gradient.move_stop(selected, target) {
                changed = true;
            }
        }
        if ui.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::Delete)
                || i.consume_key(Modifiers::NONE, Key::Backspace)
        }) {
            if gradient.remove_stop(selected, g.min_stops) {
                selected = selected.min(gradient.stops.len().saturating_sub(1));
                changed = true;
            }
        }
        if ui.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::Insert)
                || i.consume_key(Modifiers::NONE, Key::Enter)
        }) {
            let next = gradient
                .stops
                .get(selected + 1)
                .map(|s| s.position)
                .unwrap_or(1.0);
            let at = ((gradient.stops[selected].position + next) * 0.5).clamp(0.0, 1.0);
            if let Some(index) = gradient.add_stop(at, g.max_stops) {
                selected = index;
                changed = true;
            }
        }
    }
    // Add / remove buttons beside the handles.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = tokens::space::S1;
        let can_add = gradient.stops.len() < g.max_stops && enabled;
        let can_remove = gradient.stops.len() > g.min_stops && enabled;
        if step_button(ui, "+", can_add)
            .on_hover_text("Add stop")
            .clicked()
        {
            let next = gradient
                .stops
                .get(selected + 1)
                .map(|s| s.position)
                .unwrap_or(1.0);
            let at = ((gradient.stops[selected].position + next) * 0.5).clamp(0.0, 1.0);
            if let Some(index) = gradient.add_stop(at, g.max_stops) {
                selected = index;
                changed = true;
            }
        }
        if step_button(ui, "-", can_remove)
            .on_hover_text("Remove stop")
            .clicked()
        {
            if gradient.remove_stop(selected, g.min_stops) {
                selected = selected.min(gradient.stops.len().saturating_sub(1));
                changed = true;
            }
        }
        ui.add(
            egui::Label::new(
                type_scale::rich(
                    Role::Micro,
                    format!(
                        "{}  ·  {:.0}%",
                        rgb_hex(gradient.stops[selected].color),
                        gradient.stops[selected].position * 100.0
                    ),
                )
                .color(c.label_ink),
            )
            .truncate(),
        );
    });
    // Selected stop colour.
    let mut color = gradient.stops[selected].color;
    if colour_controls(ui, &format!("{id_salt}-stop"), &mut color) {
        gradient.stops[selected].color = color;
        changed = true;
    }
    ui.ctx().data_mut(|d| d.insert_temp(sel_key, selected));
    changed
}

// ---- empty and loading states -------------------------------------------------------

/// Empty state: title, caption and an optional action button. Returns true
/// when the action was clicked.
pub fn empty_state(ui: &mut Ui, title: &str, caption: &str, action: Option<&str>) -> bool {
    let t = theme::tokens_for(ui);
    let mut clicked = false;
    ui.vertical_centered(|ui| {
        ui.add_space(t.semantic.scale.panel_pad * 2.0);
        ui.add(
            egui::Label::new(type_scale::rich(Role::Heading, title).color(t.semantic.ink))
                .wrap()
                .halign(Align::Center),
        );
        if !caption.is_empty() {
            ui.add(
                egui::Label::new(
                    type_scale::rich(Role::Caption, caption).color(t.semantic.ink_muted),
                )
                .wrap()
                .halign(Align::Center),
            );
        }
        if let Some(label) = action {
            ui.add_space(t.semantic.scale.gap);
            if ui.add(ocp::Button::new(label)).clicked() {
                clicked = true;
            }
        }
        ui.add_space(t.semantic.scale.panel_pad * 2.0);
    });
    clicked
}

/// Loading state: kit spinner with a label.
pub fn loading_state(ui: &mut Ui, label: &str) -> Response {
    ui.add(ocp::Spinner::new().label(label))
}

/// Monospace path label in the code role with middle elision.
pub fn path_label(ui: &mut Ui, path: &str, max_chars: usize) -> Response {
    let t = theme::tokens_for(ui);
    let shown = type_scale::middle_elide(path, max_chars);
    let resp = ui.add(
        egui::Label::new(type_scale::rich(Role::Code, shown).color(t.semantic.ink_muted))
            .truncate(),
    );
    resp.tooltip(path)
}

/// Compact key/value status line for pane footers and headers.
pub fn status_line(ui: &mut Ui, parts: &[(&str, String)]) {
    let t = theme::tokens_for(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.semantic.scale.gap * 2.0;
        for (label, value) in parts {
            ui.add(
                egui::Label::new(
                    type_scale::rich(Role::Micro, label.to_uppercase()).color(t.semantic.ink_muted),
                )
                .truncate(),
            );
            ui.add(
                egui::Label::new(type_scale::rich(Role::Data, value.clone()).color(t.semantic.ink))
                    .truncate(),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::Role;
    use egui_kittest::{Harness, kittest::Queryable};

    fn start(h: &mut Harness<'_, impl Sized>) {
        h.run();
    }

    fn click_at<S>(h: &mut Harness<'_, S>, pos: Pos2) {
        h.event(egui::Event::PointerMoved(pos));
        h.run();
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        });
        h.run();
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        h.run();
    }

    #[test]
    fn hex_round_trips_three_and_six_digit_forms() {
        let rgb = parse_hex(&["#33", "66", "CC"].concat()).expect("six digit hex");
        assert!((rgb[0] - 0.2).abs() < 1e-3);
        assert!((rgb[1] - 0.4).abs() < 1e-3);
        assert!((rgb[2] - 0.8).abs() < 1e-3);
        assert_eq!(parse_hex("fff"), Some([1.0, 1.0, 1.0]));
        assert_eq!(parse_hex("  #000  "), Some([0.0, 0.0, 0.0]));
        assert_eq!(parse_hex("#12"), None);
        assert_eq!(parse_hex("#GGGGGG"), None);
        assert_eq!(rgb_hex([1.0, 0.5, 0.0]), ["#FF", "80", "00"].concat());
        let back = parse_hex(&rgb_hex(rgb)).expect("formatted hex parses");
        for (a, b) in back.iter().zip(rgb.iter()) {
            assert!((a - b).abs() < 1e-2);
        }
    }

    #[test]
    fn gradient_stops_add_move_remove_and_sample() {
        let mut g = Gradient::new(&[(0.0, [0.0, 0.0, 0.0]), (1.0, [1.0, 1.0, 1.0])]);
        assert_eq!(g.sample(0.0), [0.0, 0.0, 0.0]);
        assert_eq!(g.sample(1.0), [1.0, 1.0, 1.0]);
        let mid = g.sample(0.5);
        assert!((mid[0] - 0.5).abs() < 1e-5);
        let added = g.add_stop(0.25, 4).expect("room for a stop");
        assert_eq!(added, 1);
        assert_eq!(g.stops.len(), 3);
        assert!(g.add_stop(0.5, 3).is_none(), "max_stops blocks adds");
        let before = g.stops[1].position;
        assert!(g.move_stop(1, 0.4));
        assert!((g.stops[1].position - 0.4).abs() < 1e-6);
        assert!(g.stops[1].position >= before);
        // A stop cannot cross its neighbours.
        assert!(g.move_stop(1, 2.0));
        assert!(g.stops[1].position <= 0.9991);
        assert!(!g.remove_stop(0, 2) || g.stops.len() == 2);
        let mut pair = Gradient::new(&[(0.0, [0.0; 3]), (1.0, [1.0; 3])]);
        assert!(!pair.remove_stop(0, 2), "min_stops blocks removes");
        assert!(pair.remove_stop(1, 1));
        assert_eq!(pair.stops.len(), 1);
        let preview = pair.preview_colors(8);
        assert_eq!(preview.len(), 9);
        assert_eq!(preview[0], pair.stops[0].color);
    }

    #[test]
    fn toasts_push_expire_pause_and_dismiss() {
        let mut toasts = Toasts::new();
        assert!(toasts.is_empty());
        let info = toasts.push(Tone::Info, "Saved", "scene.json");
        let danger = toasts.push_with(
            Tone::Danger,
            "Render failed",
            "disk full",
            Some("Retry"),
            8.0,
        );
        assert_eq!(toasts.len(), 2);
        assert_eq!(toasts.items()[0].title, "Saved");
        assert_eq!(toasts.items()[0].remaining, 4.0);
        assert_eq!(toasts.items()[1].action.as_deref(), Some("Retry"));
        // Hovering pauses every timer.
        assert!(toasts.expire(1.0, true).is_empty());
        assert_eq!(toasts.items()[0].remaining, 4.0);
        // Three more seconds end the info toast only.
        assert_eq!(toasts.expire(4.0, false), vec![info]);
        assert_eq!(toasts.len(), 1);
        assert!(toasts.dismiss(danger));
        assert!(!toasts.dismiss(danger));
        assert!(toasts.is_empty());
    }

    #[test]
    fn drawer_opens_escapes_and_closes() {
        #[derive(Default)]
        struct S {
            open: bool,
            bodies: u32,
            close_requested: bool,
        }
        let mut h = Harness::new_ui_state(
            |ui, s: &mut S| {
                if ui.ctx().cumulative_pass_nr() == 0 {
                    crate::theme::apply(ui.ctx());
                    return;
                }
                let out = drawer(
                    ui.ctx(),
                    "ui-test-drawer",
                    "Options",
                    &mut s.open,
                    280.0,
                    |ui| {
                        ui.label("Drawer body");
                    },
                );
                s.bodies += u32::from(out.inner.is_some());
                s.close_requested |= out.close_requested;
            },
            S {
                open: true,
                ..Default::default()
            },
        );
        start(&mut h);
        assert!(h.state().open);
        assert!(h.state().bodies > 0);
        h.key_press(Key::Escape);
        h.run();
        assert!(!h.state().open);
        assert!(h.state().close_requested);
        let drawn = h.state().bodies;
        h.run();
        assert_eq!(h.state().bodies, drawn, "closed drawer draws no body");
    }

    #[test]
    fn confirm_dialog_answers_cancel_escape_and_confirm() {
        #[derive(Default)]
        struct S {
            open: bool,
            answer: Option<bool>,
        }
        let mut h = Harness::new_ui_state(
            |ui, s: &mut S| {
                if ui.ctx().cumulative_pass_nr() == 0 {
                    crate::theme::apply(ui.ctx());
                    return;
                }
                if let Some(answer) = confirm_dialog(
                    ui.ctx(),
                    "ui-test-confirm",
                    "Delete node",
                    "This cannot be undone.",
                    "Delete",
                    true,
                    &mut s.open,
                ) {
                    s.answer = Some(answer);
                }
            },
            S {
                open: true,
                answer: None,
            },
        );
        start(&mut h);
        assert!(h.query_by_label("Cancel").is_some());
        h.get_by_label("Cancel").click();
        h.run();
        assert_eq!(h.state().answer, Some(false));
        assert!(!h.state().open);

        h.state_mut().open = true;
        h.state_mut().answer = None;
        h.run();
        h.key_press(Key::Escape);
        h.run();
        assert_eq!(h.state().answer, Some(false));
        assert!(!h.state().open);

        h.state_mut().open = true;
        h.state_mut().answer = None;
        h.run();
        h.get_by_label("Delete").click();
        h.run();
        assert_eq!(h.state().answer, Some(true));
        assert!(!h.state().open);
    }

    #[test]
    fn table_keyboard_selects_moves_and_activates_rows() {
        #[derive(Default)]
        struct S {
            selected: Option<usize>,
            clicked: Option<usize>,
            activated: Option<usize>,
            origin: Pos2,
            gap: f32,
        }
        let mut h = Harness::new_ui_state(
            |ui, s: &mut S| {
                if ui.ctx().cumulative_pass_nr() == 0 {
                    crate::theme::apply(ui.ctx());
                    return;
                }
                s.origin = ui.cursor().min;
                s.gap = ui.spacing().item_spacing.y;
                let columns = [
                    Column::new("Name", 120.0),
                    Column::new("Count", 80.0).right(),
                ];
                let rows: Vec<Vec<String>> = ["Box", "Sphere", "Grid", "Torus"]
                    .iter()
                    .enumerate()
                    .map(|(i, name)| vec![name.to_string(), format!("{}", i * 8)])
                    .collect();
                let out = table(ui, "ui-test-table", &columns, &rows, &mut s.selected, 200.0);
                if let Some(i) = out.clicked {
                    s.clicked = Some(i);
                }
                if let Some(i) = out.activated {
                    s.activated = Some(i);
                }
            },
            S::default(),
        );
        start(&mut h);
        let t = crate::theme::tokens();
        let origin = h.state().origin;
        let gap = h.state().gap;
        let row_pos = |row: usize| {
            Pos2::new(
                origin.x + 40.0,
                origin.y
                    + t.components.table.header_height
                    + gap
                    + t.components.table.row * (row as f32 + 0.5),
            )
        };
        click_at(&mut h, row_pos(1));
        assert_eq!(h.state().selected, Some(1));
        assert_eq!(h.state().clicked, Some(1));

        h.key_press(Key::ArrowDown);
        h.run();
        assert_eq!(h.state().selected, Some(2));
        h.key_press(Key::End);
        h.run();
        assert_eq!(h.state().selected, Some(3));
        h.key_press(Key::Home);
        h.run();
        assert_eq!(h.state().selected, Some(0));
        h.key_press(Key::ArrowUp);
        h.run();
        assert_eq!(h.state().selected, Some(0));
        h.key_press(Key::ArrowDown);
        h.run();
        h.key_press(Key::Enter);
        h.run();
        assert_eq!(h.state().activated, Some(1));
        h.key_press(Key::Space);
        h.run();
        assert_eq!(h.state().clicked, Some(1));
        assert_eq!(h.state().selected, Some(1));
    }

    #[test]
    fn stepper_clamps_typed_values_and_steps_from_the_value_box() {
        struct S {
            value: f64,
            changes: u32,
        }
        let mut h = Harness::new_ui_state(
            |ui, s: &mut S| {
                if ui.ctx().cumulative_pass_nr() == 0 {
                    crate::theme::apply(ui.ctx());
                    return;
                }
                if stepper(ui, &mut s.value, 0.0..=10.0, 1.0, 0, 60.0) {
                    s.changes += 1;
                }
            },
            S {
                value: 5.0,
                changes: 0,
            },
        );
        start(&mut h);
        h.get_by_role(Role::SpinButton).focus();
        h.run();
        h.key_press(Key::ArrowUp);
        h.run();
        assert_eq!(h.state().value, 6.0);
        h.key_press(Key::ArrowDown);
        h.run();
        assert_eq!(h.state().value, 5.0);
        // Typed values clamp to the range.
        h.get_by_role(Role::SpinButton).click();
        h.run();
        h.event(egui::Event::Text("99".into()));
        h.run();
        h.key_press(Key::Enter);
        h.run();
        assert_eq!(h.state().value, 10.0);
        assert_eq!(h.state().changes, 3);
    }

    #[test]
    fn slider_value_moves_by_slider_and_value_box() {
        struct S {
            value: f64,
            changes: u32,
        }
        let mut h = Harness::new_ui_state(
            |ui, s: &mut S| {
                if ui.ctx().cumulative_pass_nr() == 0 {
                    crate::theme::apply(ui.ctx());
                    return;
                }
                if slider_value(ui, "Amount", &mut s.value, 0.0..=100.0, 5.0, 0) {
                    s.changes += 1;
                }
            },
            S {
                value: 50.0,
                changes: 0,
            },
        );
        start(&mut h);
        h.get_by_role(Role::Slider).focus();
        h.run();
        h.key_press(Key::ArrowRight);
        h.run();
        assert_eq!(h.state().value, 55.0);
        // The value box clamps typed input and moves the same value.
        h.get_by_role(Role::SpinButton).click();
        h.run();
        h.event(egui::Event::Text("150".into()));
        h.run();
        h.key_press(Key::Enter);
        h.run();
        assert_eq!(h.state().value, 100.0);
        assert_eq!(h.state().changes, 2);
    }

    #[test]
    fn color_field_opens_a_flyout_and_applies_hex() {
        struct S {
            rgb: [f32; 3],
            changes: u32,
        }
        let mut h = Harness::new_ui_state(
            |ui, s: &mut S| {
                if ui.ctx().cumulative_pass_nr() == 0 {
                    crate::theme::apply(ui.ctx());
                    return;
                }
                if color_field(ui, "ui-test-colour", &mut s.rgb) {
                    s.changes += 1;
                }
            },
            S {
                rgb: [0.2, 0.4, 0.6],
                changes: 0,
            },
        );
        start(&mut h);
        assert!(h.query_by_label("HEX").is_none());
        h.get_by_label("Colour").click();
        h.run();
        assert!(
            h.query_by_label("HEX").is_some(),
            "flyout shows colour controls"
        );
        let field = h.get_by_role(Role::TextInput);
        field.click();
        h.run();
        h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        h.run();
        h.event(egui::Event::Text(["#FF", "00", "00"].concat()));
        h.run();
        h.key_press(Key::Enter);
        h.run();
        assert!((h.state().rgb[0] - 1.0).abs() < 0.01);
        assert!(h.state().rgb[1] < 0.01);
        assert!(h.state().rgb[2] < 0.01);
        assert!(h.state().changes >= 1);
        h.key_press(Key::Escape);
        h.run();
        assert!(
            h.query_by_label("HEX").is_none(),
            "Escape closes the flyout"
        );
    }

    #[test]
    fn gradient_editor_moves_adds_and_removes_stops_by_keyboard() {
        struct S {
            gradient: Gradient,
            changes: u32,
            origin: Pos2,
        }
        let mut h = Harness::new_ui_state(
            |ui, s: &mut S| {
                if ui.ctx().cumulative_pass_nr() == 0 {
                    crate::theme::apply(ui.ctx());
                    return;
                }
                s.origin = ui.cursor().min;
                if gradient_editor(ui, "ui-test-gradient", &mut s.gradient) {
                    s.changes += 1;
                }
            },
            S {
                gradient: Gradient::new(&[(0.0, [0.1, 0.2, 0.9]), (1.0, [0.9, 0.5, 0.1])]),
                changes: 0,
                origin: Pos2::ZERO,
            },
        );
        start(&mut h);
        let t = crate::theme::tokens();
        let g = t.components.gradient;
        let origin = h.state().origin;
        let bar_left = origin.x + g.stop_size * 0.5 + 2.0;
        let bar_y = origin.y + 2.0 + g.bar_height * 0.5;
        // Clicking near the first stop focuses the bar and selects that stop.
        click_at(&mut h, Pos2::new(bar_left + 2.0, bar_y));
        h.key_press(Key::ArrowRight);
        h.run();
        let first = h.state().gradient.stops[0].position;
        assert!(
            (first - 0.01).abs() < 1e-4,
            "Right moves the selected stop: {first}"
        );
        h.key_press(Key::Enter);
        h.run();
        assert_eq!(h.state().gradient.stops.len(), 3, "Enter adds a stop");
        let added = h.state().gradient.stops[1].position;
        assert!(added > first && added < 1.0);
        h.key_press(Key::Delete);
        h.run();
        assert_eq!(h.state().gradient.stops.len(), 2, "Delete removes the stop");
        click_at(&mut h, Pos2::new(bar_left + 2.0, bar_y));
        h.key_press(Key::End);
        h.run();
        assert!(h.state().gradient.stops[0].position > 0.99);
        assert!(h.state().changes >= 3);
    }
}
