//! Template-driven parameter UI for add-on operators.
//!
//! Every control comes from the operator's `AddonParam` templates, never from
//! Houdini code: sliders or number boxes for floats and ints with a range,
//! toggles, menus, text fields, vector fields and a ramp preview.

use eframe::egui;
use egui::RichText;
use opencodepers_ui::{Button, Segment, Segmented, TextInput, Toggle};

use crate::nodes::Value;
use crate::theme;
use crate::ui;

use super::operator::{AddonParam, AddonRow, AddonTab, ParamKind};

fn tab_id(id: &str) -> egui::Id {
    egui::Id::new(("addon-tab", id))
}

fn selected_tab(ui: &egui::Ui, id: &str, count: usize) -> usize {
    ui.data(|data| data.get_temp::<usize>(tab_id(id)).unwrap_or(0))
        .min(count.saturating_sub(1))
}

/// Draw the parameters of an add-on operator from its templates. Returns true
/// when any value changed. `values` is reset to the template defaults when its
/// length does not match the template list.
pub fn params_ui(
    ui: &mut egui::Ui,
    id: &str,
    tabs: &[AddonTab],
    params: &[AddonParam],
    values: &mut crate::nodes::Values,
) -> bool {
    let mut edited = Vec::new();
    params_ui_tracked(ui, id, tabs, params, values, &mut edited)
}

/// The same controls as `params_ui`, and also the index of every parameter
/// the user edited or clicked this frame, so the caller can run that
/// parameter's Python callback.
pub fn params_ui_tracked(
    ui: &mut egui::Ui,
    id: &str,
    tabs: &[AddonTab],
    params: &[AddonParam],
    values: &mut crate::nodes::Values,
    edited: &mut Vec<usize>,
) -> bool {
    if values.len() != params.len() {
        values.0 = params.iter().map(|param| param.default.clone()).collect();
    }
    if tabs.is_empty() {
        let mut changed = false;
        for (index, param) in params.iter().enumerate() {
            if let Some(value) = values.0.get_mut(index)
                && param_ui(ui, &format!("{id}-{index}"), param, value)
            {
                changed = true;
                edited.push(index);
            }
        }
        return changed;
    }
    let mut changed = false;
    let mut selected = if tabs.len() > 1 {
        selected_tab(ui, id, tabs.len())
    } else {
        0
    };
    if tabs.len() > 1 {
        let labels: Vec<&str> = tabs
            .iter()
            .map(|tab| {
                if tab.label.is_empty() {
                    "Main"
                } else {
                    tab.label.as_str()
                }
            })
            .collect();
        let segments: Vec<Segment> = labels.iter().map(|label| Segment::new(*label)).collect();
        let mut choice = selected;
        if ui.add(Segmented::new(&mut choice, &segments)).changed() {
            selected = choice.min(tabs.len() - 1);
            ui.data_mut(|data| data.insert_temp(tab_id(id), selected));
        }
    }
    if let Some(tab) = tabs.get(selected.min(tabs.len() - 1)) {
        if !tab.label.is_empty() {
            theme::overline(ui, &tab.label.to_uppercase());
        }
        changed |= rows_ui(ui, id, &tab.rows, params, values, edited);
    }
    changed
}

fn rows_ui(
    ui: &mut egui::Ui,
    id: &str,
    rows: &[AddonRow],
    params: &[AddonParam],
    values: &mut crate::nodes::Values,
    edited: &mut Vec<usize>,
) -> bool {
    let mut changed = false;
    for (row_index, row) in rows.iter().enumerate() {
        match row {
            AddonRow::Param(param_index) => {
                if let (Some(param), Some(value)) =
                    (params.get(*param_index), values.0.get_mut(*param_index))
                    && param_ui(ui, &format!("{id}-{param_index}"), param, value)
                {
                    changed = true;
                    edited.push(*param_index);
                }
            }
            AddonRow::Folder {
                name,
                label,
                collapsible,
                rows,
                notes,
                ..
            } => {
                ui.add_space(2.0);
                let salt = egui::Id::new(("addon-folder", id, name, row_index));
                if *collapsible {
                    egui::CollapsingHeader::new(
                        RichText::new(label)
                            .font(theme::label_medium())
                            .color(theme::text_muted()),
                    )
                    .id_salt(salt)
                    .default_open(false)
                    .show(ui, |ui| {
                        changed |= rows_ui(ui, id, rows, params, values, edited);
                    });
                } else {
                    theme::overline(ui, &label.to_uppercase());
                    ui.indent(salt, |ui| {
                        changed |= rows_ui(ui, id, rows, params, values, edited);
                    });
                }
                for note in notes {
                    ui.label(
                        RichText::new(note)
                            .font(theme::micro())
                            .color(theme::text_muted()),
                    );
                }
            }
        }
    }
    changed
}

fn row<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if ui.available_width() < theme::COMPACT_INSPECTOR_WIDTH {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(
                RichText::new(label.to_uppercase())
                    .font(theme::label_small())
                    .extra_letter_spacing(0.5)
                    .color(theme::text_muted()),
            );
            ui.horizontal(|ui| add(ui)).inner
        })
        .inner
    } else {
        ui.horizontal(|ui| {
            ui.set_min_height(theme::ROW_DENSE);
            ui.add_sized(
                [84.0, 20.0],
                egui::Label::new(
                    RichText::new(label)
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                )
                .truncate(),
            )
            .on_hover_text(format!("{label}  ({})", label));
            add(ui)
        })
        .inner
    }
}

fn range_of(param: &AddonParam, default_lo: f64, default_hi: f64) -> (f64, f64) {
    match (param.min, param.max) {
        (Some(lo), Some(hi)) if hi > lo => (lo, hi),
        (Some(lo), Some(hi)) => (lo.min(hi), lo.max(hi) + 0.0),
        (Some(lo), None) => (lo, lo + default_hi - default_lo),
        (None, Some(hi)) => (hi - (default_hi - default_lo), hi),
        (None, None) => (default_lo, default_hi),
    }
}

fn decimals_for(param: &AddonParam) -> usize {
    let fractional =
        |value: Option<f64>| value.is_some_and(|number| (number - number.round()).abs() > 1e-6);
    if fractional(param.min) || fractional(param.max) {
        3
    } else {
        2
    }
}

/// Parse a ramp default or value text into `(position, rgb)` stops. A float
/// ramp uses `(position, value)` pairs and a colour ramp `(position, r, g, b)`
/// groups; incomplete trailing tokens are ignored.
fn ramp_stops(param: &AddonParam, text: &str) -> Vec<(f32, [f32; 3])> {
    let numbers: Vec<f32> = text
        .split_whitespace()
        .filter_map(|token| token.parse::<f32>().ok())
        .collect();
    let is_rgb = param.houdini_type.to_ascii_lowercase().contains("rgb")
        || param.houdini_type.eq_ignore_ascii_case("colorramp");
    let stride = if is_rgb { 4 } else { 2 };
    let mut stops = Vec::new();
    for chunk in numbers.chunks_exact(stride) {
        let position = chunk[0].clamp(0.0, 1.0);
        let rgb = if is_rgb {
            [
                chunk[1].clamp(0.0, 1.0),
                chunk[2].clamp(0.0, 1.0),
                chunk[3].clamp(0.0, 1.0),
            ]
        } else {
            let value = chunk[1].clamp(0.0, 1.0);
            [value, value, value]
        };
        stops.push((position, rgb));
    }
    stops.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    stops
}

/// Draw a small horizontal preview bar of a ramp. Float ramps use the accent
/// colour, colour ramps blend the three theme text colours by the stop values.
fn ramp_preview(ui: &mut egui::Ui, param: &AddonParam, text: &str) {
    let stops = ramp_stops(param, text);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(64.0, 16.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, theme::bg_canvas());
    if stops.is_empty() {
        painter.rect_stroke(
            rect,
            3.0,
            egui::Stroke::new(1.0, theme::border_subtle()),
            egui::StrokeKind::Inside,
        );
        return;
    }
    let width = rect.width();
    let segments = 24;
    for step in 0..segments {
        let t = step as f32 / (segments - 1) as f32;
        let rgb = ramp_sample(&stops, t);
        // The preview uses theme colours only: a float ramp blends from the
        // canvas colour to the accent colour; a colour ramp uses the mean of
        // its three components on the same blend.
        let amount = if stops_rgb(&stops, param) {
            (rgb[0] + rgb[1] + rgb[2]) / 3.0
        } else {
            rgb[0]
        };
        let color = theme::bg_canvas().lerp_to_gamma(theme::accent(), amount.clamp(0.0, 1.0));
        let x0 = rect.left() + width * (step as f32 / segments as f32);
        let x1 = rect.left() + width * ((step + 1) as f32 / segments as f32) + 0.5;
        painter.rect_filled(
            egui::Rect::from_min_max(egui::pos2(x0, rect.top()), egui::pos2(x1, rect.bottom())),
            0.0,
            color,
        );
    }
    painter.rect_stroke(
        rect,
        3.0,
        egui::Stroke::new(1.0, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
}

fn stops_rgb(_stops: &[(f32, [f32; 3])], param: &AddonParam) -> bool {
    let kind = param.houdini_type.to_ascii_lowercase();
    kind.contains("rgb") || kind == "colorramp"
}

fn ramp_sample(stops: &[(f32, [f32; 3])], t: f32) -> [f32; 3] {
    let Some(first) = stops.first() else {
        return [0.0; 3];
    };
    if t <= first.0 {
        return first.1;
    }
    let last = stops[stops.len() - 1];
    if t >= last.0 {
        return last.1;
    }
    for pair in stops.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if t >= a.0 && t <= b.0 {
            let span = (b.0 - a.0).max(1e-6);
            let k = (t - a.0) / span;
            return [
                a.1[0] + (b.1[0] - a.1[0]) * k,
                a.1[1] + (b.1[1] - a.1[1]) * k,
                a.1[2] + (b.1[2] - a.1[2]) * k,
            ];
        }
    }
    last.1
}

fn badges(ui: &mut egui::Ui, param: &AddonParam) {
    if param.promoted {
        ui.label(
            RichText::new("promoted")
                .font(theme::micro())
                .color(theme::accent()),
        )
        .on_hover_text("A child node references this parameter");
    }
    if param.callback.is_some() {
        ui.label(
            RichText::new("python")
                .font(theme::micro())
                .color(theme::accent()),
        )
        .on_hover_text("Runs the parameter's Python script callback when it changes");
    }
}

fn param_ui(ui: &mut egui::Ui, id: &str, param: &AddonParam, value: &mut Value) -> bool {
    let edited = match param.kind {
        ParamKind::Float => {
            let mut shown = match value {
                Value::Float(v) => f64::from(*v),
                Value::Int(v) => f64::from(*v),
                _ => 0.0,
            };
            let changed = row(ui, &param.label, |ui| {
                badges(ui, param);
                if param.min.is_some() || param.max.is_some() {
                    let (lo, hi) = range_of(param, 0.0, 1.0);
                    let step = ((hi - lo) / 100.0).clamp(0.001, 1.0);
                    ui::slider_value(ui, "", &mut shown, lo..=hi, step, decimals_for(param))
                } else {
                    ui::number_f64(ui, &mut shown, 3, 0.05, 90.0).changed()
                }
            });
            if changed {
                *value = Value::Float(shown as f32);
            }
            changed
        }
        ParamKind::Int => {
            let mut shown = match value {
                Value::Int(v) => f64::from(*v),
                Value::Float(v) => f64::from(*v),
                Value::Enum(v) => *v as f64,
                _ => 0.0,
            };
            let changed = row(ui, &param.label, |ui| {
                badges(ui, param);
                if param.min.is_some() || param.max.is_some() {
                    let (lo, hi) = range_of(param, 0.0, 10.0);
                    ui::stepper(ui, &mut shown, lo..=hi, 1.0, 0, 78.0)
                } else {
                    ui::number_f64(ui, &mut shown, 0, 1.0, 78.0).changed()
                }
            });
            if changed {
                *value = Value::Int(shown.round() as i32);
            }
            changed
        }
        ParamKind::Toggle => {
            let mut on = match value {
                Value::Bool(on) => *on,
                Value::Int(v) => *v != 0,
                Value::Float(v) => *v != 0.0,
                _ => false,
            };
            let changed = ui
                .horizontal(|ui| {
                    ui.set_min_height(theme::ROW_DENSE);
                    let changed = ui.add(Toggle::new(&mut on).label(&param.label)).changed();
                    badges(ui, param);
                    changed
                })
                .inner;
            if changed {
                *value = Value::Bool(on);
            }
            changed
        }
        ParamKind::Menu => {
            let labels: Vec<&str> = param.menu.iter().map(|item| item.label.as_str()).collect();
            let mut chosen = match value {
                Value::Enum(index) => (*index).min(labels.len().saturating_sub(1)),
                Value::Int(index) => (*index).max(0) as usize,
                _ => 0,
            };
            if chosen >= labels.len() {
                chosen = 0;
            }
            let changed = if labels.is_empty() {
                row(ui, &param.label, |ui| {
                    ui.label(
                        RichText::new("menu items were not readable")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                    badges(ui, param);
                    false
                })
            } else if labels.len() <= 3 {
                row(ui, &param.label, |ui| {
                    badges(ui, param);
                    let segments: Vec<Segment> =
                        labels.iter().map(|label| Segment::new(*label)).collect();
                    let mut choice = chosen;
                    let changed = ui.add(Segmented::new(&mut choice, &segments)).changed();
                    chosen = choice.min(labels.len() - 1);
                    changed
                })
            } else {
                row(ui, &param.label, |ui| {
                    badges(ui, param);
                    ui::select(ui, id, &mut chosen, &labels, 140.0)
                })
            };
            if changed {
                *value = Value::Enum(chosen);
            }
            changed
        }
        ParamKind::String => {
            let mut text = match value {
                Value::Text(text) => text.clone(),
                _ => String::new(),
            };
            let changed = row(ui, &param.label, |ui| {
                badges(ui, param);
                ui.add(TextInput::new(&mut text)).changed()
            });
            if changed {
                *value = Value::Text(text);
            }
            changed
        }
        ParamKind::Vector => {
            let base = match value {
                Value::Vec3(vector) => [vector.x, vector.y, vector.z],
                _ => [0.0, 0.0, 0.0],
            };
            let mut shown = base;
            let speed = match (param.min, param.max) {
                (Some(lo), Some(hi)) if hi > lo => ((hi - lo) / 100.0) as f32,
                _ => 0.05,
            }
            .clamp(0.001, 1.0);
            let components = param.components.clamp(2, 3);
            let changed = row(ui, &param.label, |ui| {
                badges(ui, param);
                let mut changed = false;
                for (axis, component) in shown.iter_mut().enumerate().take(components) {
                    changed |= theme::number_field_sized(ui, component, speed, 54.0);
                    if axis + 1 < components {
                        ui.add_space(2.0);
                    }
                }
                changed
            });
            if changed {
                *value = Value::Vec3(glam::Vec3::new(shown[0], shown[1], shown[2]));
            }
            changed
        }
        ParamKind::Ramp => {
            let mut text = match value {
                Value::Text(text) => text.clone(),
                _ => String::new(),
            };
            let changed = row(ui, &param.label, |ui| {
                badges(ui, param);
                ramp_preview(ui, param, &text);
                ui.add_space(4.0);
                ui.add(TextInput::new(&mut text).width(104.0)).changed()
            });
            if changed {
                *value = Value::Text(text);
            }
            changed
        }
        ParamKind::Other => match param.houdini_type.as_str() {
            "button" => row(ui, &param.label, |ui| {
                badges(ui, param);
                ui.add(Button::subtle(&param.label)).clicked()
            }),
            "separator" => {
                theme::divider(ui);
                false
            }
            _ => {
                let mut text = match value {
                    Value::Text(text) => text.clone(),
                    _ => String::new(),
                };
                let changed = row(ui, &param.label, |ui| {
                    badges(ui, param);
                    ui.add(TextInput::new(&mut text)).changed()
                });
                if changed {
                    *value = Value::Text(text);
                }
                changed
            }
        },
    };
    edited
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::defaults;
    use crate::addons::fixture;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    fn fixture_operator() -> super::super::operator::AddonOperator {
        let dialog = fixture::sample_dialog().as_bytes();
        let contents = fixture::contents_gz(&[
            ("node_type", b"Sop\n"),
            ("Sop/fixture_op.hdalc", &fixture::contents_archive(&[])),
        ]);
        let hda = fixture::indx(&[("DialogScript", dialog), ("Contents.gz", &contents)]);
        let (container, operators) =
            crate::addons::read_operators(&hda, "fixture").expect("fixture reads");
        assert!(container.sections.len() >= 2);
        operators.into_iter().next().expect("one operator")
    }

    struct State {
        tabs: Vec<AddonTab>,
        params: Vec<AddonParam>,
        values: crate::nodes::Values,
        changed: bool,
        tab: usize,
    }

    #[test]
    fn template_ui_draws_tabs_groups_and_controls() {
        let operator = fixture_operator();
        assert_eq!(operator.label, "Fixture Operator");
        let state = State {
            tabs: operator.tabs.clone(),
            params: operator.params.clone(),
            values: defaults(&operator.params),
            changed: false,
            tab: 0,
        };
        let mut harness = Harness::new_ui_state(
            |ui, state: &mut State| {
                if ui.ctx().cumulative_pass_nr() == 0 {
                    crate::theme::apply(ui.ctx());
                    return;
                }
                let tab = state.tab;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.data_mut(|data| {
                        data.insert_temp(egui::Id::new(("addon-tab", "fixture-ui")), tab);
                    });
                    state.changed |= params_ui(
                        ui,
                        "fixture-ui",
                        &state.tabs,
                        &state.params,
                        &mut state.values,
                    );
                });
            },
            state,
        );
        harness.run();
        harness.run();
        assert!(!harness.state().changed);
        assert_eq!(harness.state().values.0, defaults(&operator.params).0);
        for label in [
            "Width",
            "Count",
            "Enabled",
            "Mode",
            "Prefix",
            "Offset",
            "Profile",
            "Notes",
            "Legacy Field",
        ] {
            assert!(
                harness.query_by_label(label).is_some()
                    || harness.query_by_label(&label.to_uppercase()).is_some(),
                "parameter label {label} was not drawn"
            );
        }
        // Switch to the Shape tab: direction is visible, the collapsible group starts closed.
        harness.state_mut().tab = 1;
        harness.run();
        harness.run();
        assert!(
            harness.query_by_label("Direction").is_some(),
            "shape tab parameter missing"
        );
        assert!(
            harness.query_by_label("Amount").is_none(),
            "collapsed group should start closed"
        );
        harness.get_by_label("Extra").click();
        harness.run();
        harness.run();
        assert!(
            harness.query_by_label("Amount").is_some(),
            "expanded group parameter missing"
        );
        assert!(
            harness.query_by_label("Gain").is_some(),
            "expanded group parameter missing"
        );
    }

    #[test]
    fn ramp_stops_parse_float_and_rgb_text() {
        let operator = fixture_operator();
        let profile = operator
            .params
            .iter()
            .find(|param| param.name == "profile")
            .unwrap();
        let stops = ramp_stops(profile, "0 0 0.5 1 1 0.25");
        assert_eq!(stops.len(), 3);
        assert!((stops[1].0 - 0.5).abs() < 1e-6);
        assert!((stops[1].1[0] - 1.0).abs() < 1e-6);
        let mut rgb = profile.clone();
        rgb.houdini_type = "ramp_rgb".to_string();
        let stops = ramp_stops(&rgb, "0 1 0 0 1 0 0 1 0.5");
        assert_eq!(stops.len(), 2);
        assert_eq!(stops[1].1, [0.0, 0.0, 1.0]);
        assert!(ramp_sample(&stops, 0.25)[2] > 0.2);
    }
}
